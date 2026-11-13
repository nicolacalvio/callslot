use crate::p25::{self, Packet, VoiceMetadata, VoiceRecord, VoiceStep};
use crate::session::{public_peer, send_json, send_status};
use crate::vocoder::ImbeVocoder;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::net::{TcpStream, UdpSocket};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const SAMPLES: usize = 160;
const FRAME_PERIOD: Duration = Duration::from_millis(20);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(8);
const KEEPALIVE: Duration = Duration::from_secs(5);
const LINK_TIMEOUT: Duration = Duration::from_secs(20);
const RX_TIMEOUT: Duration = Duration::from_millis(600);

pub struct Link {
    udp: UdpSocket,
    poll_packet: [u8; 11],
    unlink_packet: [u8; 11],
    last_poll: Instant,
    last_reply: Option<Instant>,
    started: Instant,
    source: u32,
    talkgroup: u32,
    encoder: ImbeVocoder,
    decoder: ImbeVocoder,
    tx: Option<Transmit>,
    rx: Option<Receive>,
}

struct Transmit {
    step: VoiceStep,
    frames: usize,
    due: Option<Instant>,
    ending: bool,
    pcm: VecDeque<i16>,
}

struct Receive {
    last: Instant,
    source: u32,
    talkgroup: u32,
    announced: bool,
    pending: Vec<[u8; 11]>,
}

impl Link {
    pub fn connect(
        host: &str,
        port: u16,
        callsign: &str,
        source: u32,
        talkgroup: u32,
    ) -> Result<Self, &'static str> {
        let existing =
            host.eq_ignore_ascii_case("urf.hamvillage.org") && port == 41000 && talkgroup == 478;
        if !existing && !crate::radio_catalog::allows("p25", host, port, &talkgroup.to_string()) {
            return Err("master");
        }
        if !(1..=0x00ff_ffff).contains(&source) {
            return Err("rejected_id");
        }
        let callsign = callsign.trim().to_ascii_uppercase();
        let poll_packet = p25::encode_poll(&callsign).ok_or("address")?;
        let unlink_packet = p25::encode_unlink(&callsign).ok_or("address")?;
        let encoder = ImbeVocoder::load().map_err(|_| "vocoder")?;
        let decoder = ImbeVocoder::load().map_err(|_| "vocoder")?;
        let peer = public_peer(host, port).ok_or("network")?;
        let udp = UdpSocket::bind(if peer.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })
        .map_err(|_| "network")?;
        udp.connect(peer).map_err(|_| "network")?;
        udp.set_nonblocking(true).map_err(|_| "network")?;
        udp.send(&poll_packet).map_err(|_| "network")?;
        let now = Instant::now();
        Ok(Self {
            udp,
            poll_packet,
            unlink_packet,
            last_poll: now,
            last_reply: None,
            started: now,
            source,
            talkgroup,
            encoder,
            decoder,
            tx: None,
            rx: None,
        })
    }

    pub fn is_online(&self) -> bool {
        self.last_reply.is_some()
    }

    pub fn is_transmitting(&self) -> bool {
        self.tx.is_some()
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
                self.encoder.reset();
                self.tx = Some(Transmit {
                    step: VoiceStep::FIRST,
                    frames: 0,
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
            let remaining = (SAMPLES * 30).saturating_sub(tx.pcm.len());
            tx.pcm.extend(
                bytes
                    .chunks_exact(2)
                    .take(remaining)
                    .map(|pair| i16::from_le_bytes([pair[0], pair[1]])),
            );
        }
    }

    pub fn poll(&mut self, socket: &mut WebSocket<TcpStream>) -> Option<&'static str> {
        let now = Instant::now();
        let mut bytes = [0; 64];
        for _ in 0..32 {
            match self.udp.recv(&mut bytes) {
                Ok(size) => match p25::decode(&bytes[..size]) {
                    Some(Packet::Poll(call)) if call == self.poll_packet[1..] => {
                        if !self.is_online() {
                            send_status(socket, "online", "");
                        }
                        self.last_reply = Some(now);
                    }
                    Some(Packet::Voice(frame)) if self.is_online() && !self.is_transmitting() => {
                        self.receive(frame, now, socket);
                    }
                    Some(Packet::EndOfTransmission) => self.end_rx(socket),
                    _ => {}
                },
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Some("network"),
            }
        }
        match self.last_reply {
            None if now.duration_since(self.started) >= LOGIN_TIMEOUT => return Some("timeout"),
            Some(reply) if now.duration_since(reply) >= LINK_TIMEOUT => return Some("closed"),
            _ => {}
        }
        if now.duration_since(self.last_poll) >= KEEPALIVE {
            self.last_poll = now;
            if self.udp.send(&self.poll_packet).is_err() {
                return Some("network");
            }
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

    fn receive(&mut self, record: VoiceRecord, now: Instant, socket: &mut WebSocket<TcpStream>) {
        if self.rx.is_none() {
            self.decoder.reset();
        }
        let rx = self.rx.get_or_insert_with(|| Receive {
            last: now,
            source: 0,
            talkgroup: self.talkgroup,
            announced: false,
            pending: Vec::new(),
        });
        rx.last = now;
        match record.metadata {
            Some(VoiceMetadata::Source(source)) => rx.source = source,
            Some(VoiceMetadata::Destination(talkgroup)) => rx.talkgroup = talkgroup,
            _ => {}
        }
        rx.pending.push(record.imbe);
        if !rx.announced && (rx.source != 0 || rx.pending.len() >= 5) {
            rx.announced = true;
            send_json(
                socket,
                &json!({"op":"rx","active":true,"src":rx.source,"dst":rx.talkgroup}),
            );
        } else if rx.announced && matches!(record.metadata, Some(VoiceMetadata::Source(_))) {
            send_json(
                socket,
                &json!({"op":"rx","active":true,"src":rx.source,"dst":rx.talkgroup}),
            );
        }
        if rx.announced {
            for frame in rx.pending.drain(..) {
                if let Ok(pcm) = self.decoder.decode(&frame) {
                    let bytes = pcm.into_iter().flat_map(i16::to_le_bytes).collect();
                    let _ = socket.send(Message::Binary(bytes));
                }
            }
        }
    }

    fn end_rx(&mut self, socket: &mut WebSocket<TcpStream>) {
        if self.rx.take().is_some_and(|rx| rx.announced) {
            send_json(socket, &json!({"op":"rx","active":false}));
        }
    }

    fn send(&mut self, now: Instant) -> io::Result<()> {
        let Some(tx) = &mut self.tx else {
            return Ok(());
        };
        if tx.frames == 0 && tx.ending && tx.pcm.is_empty() {
            self.tx = None;
            return Ok(());
        }
        if tx.due.is_none() && !tx.ending && tx.pcm.len() < SAMPLES * 3 {
            return Ok(());
        }
        let due = tx.due.unwrap_or(now);
        if now < due {
            return Ok(());
        }
        if tx.ending && tx.pcm.is_empty() && tx.frames >= 5 {
            self.udp.send(&p25::encode_end())?;
            self.tx = None;
            return Ok(());
        }
        let samples = std::array::from_fn(|_| tx.pcm.pop_front().unwrap_or_default());
        let encoded = self
            .encoder
            .encode(&samples)
            .map_err(|_| io::Error::other("IMBE encoder"))?;
        let packet = p25::encode_voice(tx.step, encoded, self.source, self.talkgroup)
            .ok_or_else(|| io::Error::other("P25 station address"))?;
        self.udp.send(&packet)?;
        tx.step = tx.step.next();
        tx.frames += 1;
        tx.due = Some((due + FRAME_PERIOD).max(now + Duration::from_millis(5)));
        Ok(())
    }

    pub fn disconnect(&mut self) {
        let _ = self.udp.send(&self.unlink_packet);
    }
}
