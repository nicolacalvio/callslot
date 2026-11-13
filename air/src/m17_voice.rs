use crate::codec2::{Codec2, BYTES, SAMPLES};
use crate::m17::{M17Client, VoiceFrame};
use crate::session::{public_peer, send_json, send_status};
use serde_json::{json, Value};
use std::collections::{hash_map::RandomState, VecDeque};
use std::hash::BuildHasher;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const FRAME_SAMPLES: usize = SAMPLES * 2;
const FRAME_PERIOD: Duration = Duration::from_millis(40);
const RX_TIMEOUT: Duration = Duration::from_millis(600);
const MAX_QUEUE: usize = FRAME_SAMPLES * 15;

pub struct Link {
    client: M17Client,
    encoder: Codec2,
    decoder: Codec2,
    tx: Option<Transmit>,
    rx: Option<Receive>,
}

struct Transmit {
    stream: u16,
    number: u16,
    due: Option<Instant>,
    ending: bool,
    pcm: VecDeque<i16>,
}

struct Receive {
    source: String,
    stream: u16,
    number: u16,
    last: Instant,
}

impl Link {
    pub fn connect(
        host: &str,
        port: u16,
        callsign: &str,
        reflector: &str,
        module: u8,
    ) -> Result<Self, &'static str> {
        // The public bridge only links to a configured reflector.
        let existing = host.eq_ignore_ascii_case("m17.openquad.net")
            && port == 17000
            && reflector == "M17-M17";
        if !existing && !crate::radio_catalog::allows("m17", host, port, reflector) {
            return Err("master");
        }
        let peer = public_peer(host, port).ok_or("network")?;
        let encoder = Codec2::load().map_err(|_| "vocoder")?;
        let decoder = Codec2::load().map_err(|_| "vocoder")?;
        let client = M17Client::connect(peer, callsign, reflector, module, Instant::now())
            .map_err(|err| {
                if err.kind() == ErrorKind::InvalidInput {
                    "address"
                } else {
                    "network"
                }
            })?;
        Ok(Self {
            client,
            encoder,
            decoder,
            tx: None,
            rx: None,
        })
    }

    pub fn on_text(&mut self, text: &str) {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return;
        };
        if value["op"] != "ptt" || !self.is_online() {
            return;
        }
        match value["down"].as_bool() {
            Some(true) if self.tx.is_none() => {
                self.tx = Some(Transmit {
                    stream: (RandomState::new().hash_one(Instant::now()) as u16).max(1),
                    number: 0,
                    due: None,
                    ending: false,
                    pcm: VecDeque::new(),
                });
            }
            Some(true) => {
                if let Some(tx) = &mut self.tx {
                    tx.ending = false;
                }
            }
            Some(false) => {
                if let Some(tx) = &mut self.tx {
                    tx.ending = true;
                }
            }
            _ => {}
        }
    }

    pub fn push_pcm(&mut self, bytes: &[u8]) {
        if let Some(tx) = self.tx.as_mut().filter(|tx| !tx.ending) {
            let remaining = MAX_QUEUE.saturating_sub(tx.pcm.len());
            tx.pcm.extend(
                bytes
                    .chunks_exact(2)
                    .take(remaining)
                    .map(|pair| i16::from_le_bytes([pair[0], pair[1]])),
            );
        }
    }

    pub fn is_online(&self) -> bool {
        self.client.is_connected()
    }

    pub fn is_transmitting(&self) -> bool {
        self.tx.is_some()
    }

    pub fn poll(&mut self, socket: &mut WebSocket<TcpStream>) -> Option<&'static str> {
        let now = Instant::now();
        let online = self.is_online();
        for _ in 0..8 {
            match self.client.poll(now) {
                Ok(Some(frame)) => self.receive(frame, now, socket),
                Ok(None) => break,
                Err(err) => {
                    return Some(match err.kind() {
                        ErrorKind::ConnectionRefused => "rejected",
                        ErrorKind::TimedOut if !online => "timeout",
                        ErrorKind::TimedOut | ErrorKind::ConnectionAborted => "closed",
                        _ => "network",
                    })
                }
            }
        }
        if !online && self.is_online() {
            send_status(socket, "online", "");
        }
        if self
            .rx
            .as_ref()
            .is_some_and(|rx| now.duration_since(rx.last) >= RX_TIMEOUT)
        {
            self.end_rx(socket);
        }
        if self.send(now).is_err() {
            return Some("network");
        }
        None
    }

    fn receive(&mut self, frame: VoiceFrame, now: Instant, socket: &mut WebSocket<TcpStream>) {
        if self.is_transmitting() {
            return;
        }
        if let Some(rx) = &self.rx {
            if rx.stream != frame.stream_id || rx.source != frame.source {
                self.end_rx(socket);
            } else {
                let distance = frame.frame_number.wrapping_sub(rx.number) & 0x7fff;
                if !(1..0x4000).contains(&distance) {
                    return;
                }
            }
        }
        if self.rx.is_none() {
            send_json(
                socket,
                &json!({"op":"rx","active":true,"callsign":frame.source}),
            );
        }
        self.rx = Some(Receive {
            source: frame.source,
            stream: frame.stream_id,
            number: frame.frame_number,
            last: now,
        });
        let mut pcm = Vec::with_capacity(FRAME_SAMPLES * 2);
        for bytes in frame.payload.chunks_exact(BYTES) {
            let encoded: &[u8; BYTES] = bytes.try_into().expect("fixed Codec2 frame size");
            pcm.extend(
                self.decoder
                    .decode(encoded)
                    .into_iter()
                    .flat_map(i16::to_le_bytes),
            );
        }
        let _ = socket.send(Message::Binary(pcm));
        if frame.end {
            self.end_rx(socket);
        }
    }

    fn end_rx(&mut self, socket: &mut WebSocket<TcpStream>) {
        self.rx = None;
        send_json(socket, &json!({"op":"rx","active":false}));
    }

    fn send(&mut self, now: Instant) -> std::io::Result<()> {
        let Some(tx) = &mut self.tx else {
            return Ok(());
        };
        if tx.due.is_none() && tx.ending && tx.pcm.is_empty() {
            self.tx = None;
            return Ok(());
        }
        if tx.due.is_none() && !tx.ending && tx.pcm.len() < FRAME_SAMPLES * 2 {
            return Ok(());
        }
        let due = tx.due.unwrap_or(now);
        if now < due {
            return Ok(());
        }
        let mut payload = [0; BYTES * 2];
        for encoded in payload.chunks_exact_mut(BYTES) {
            let mut samples = [0; SAMPLES];
            for sample in &mut samples {
                *sample = tx.pcm.pop_front().unwrap_or_default();
            }
            encoded.copy_from_slice(&self.encoder.encode(samples));
        }
        let end = tx.ending && tx.pcm.is_empty();
        self.client.send_voice(tx.stream, tx.number, end, payload)?;
        tx.number = (tx.number + 1) & 0x7fff;
        tx.due = Some((due + FRAME_PERIOD).max(now + Duration::from_millis(5)));
        if end {
            self.tx = None;
        }
        Ok(())
    }

    pub fn disconnect(&mut self) {
        let _ = self.client.disconnect();
    }
}
