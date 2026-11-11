use crate::session::{public_peer, send_json, send_status};
use crate::vocoder::Vocoder;
use crate::ysf::{self, FcsPacket, YsfPacket};
use crate::ysf_air::{self, FrameKind};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::net::{TcpStream, UdpSocket};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const SAMPLES: usize = 160;
const FRAME_SAMPLES: usize = SAMPLES * 5;
const FRAME_PERIOD: Duration = Duration::from_millis(100);
const RX_TIMEOUT: Duration = Duration::from_millis(650);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(8);
const LINK_TIMEOUT: Duration = Duration::from_secs(20);
const FCS_ROOM: &[u8; 8] = b"FCS00299";

pub struct Link {
    udp: UdpSocket,
    transport: Transport,
    callsign: String,
    codec: Vocoder,
    started: Instant,
    last_poll: Instant,
    last_reply: Option<Instant>,
    tx: Option<Transmit>,
    rx: Option<Receive>,
}

enum Transport {
    Ysf { poll: [u8; 14], close: [u8; 14] },
    Fcs { poll: [u8; 25], info: [u8; 100] },
}

impl Transport {
    fn keepalive(&self) -> Duration {
        match self {
            Self::Ysf { .. } => Duration::from_secs(5),
            Self::Fcs { .. } => Duration::from_millis(800),
        }
    }

    fn poll(&self) -> &[u8] {
        match self {
            Self::Ysf { poll, .. } => poll,
            Self::Fcs { poll, .. } => poll,
        }
    }
}

struct Transmit {
    sequence: u8,
    frame_number: u8,
    due: Option<Instant>,
    ending: bool,
    pcm: VecDeque<i16>,
}

struct Receive {
    source: String,
    last: Instant,
}

impl Link {
    pub fn connect(host: &str, port: u16, callsign: &str, fcs: bool) -> Result<Self, &'static str> {
        let callsign = callsign.trim().to_ascii_uppercase();
        if !callsign
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            || !callsign
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b"-/.".contains(&ch))
        {
            return Err("address");
        }
        let transport = if fcs {
            if !host.eq_ignore_ascii_case("fcs002.xreflector.net") || port != 62500 {
                return Err("master");
            }
            Transport::Fcs {
                poll: ysf::fcs_link(&callsign, FCS_ROOM).ok_or("address")?,
                info: ysf::fcs_info(0, 0, "AA00AA", "Callslot", 0).ok_or("address")?,
            }
        } else {
            if !host.eq_ignore_ascii_case("urf.hamvillage.org") || port != 42000 {
                return Err("master");
            }
            Transport::Ysf {
                poll: ysf::ysf_poll(&callsign).ok_or("address")?,
                close: ysf::ysf_unlink(&callsign).ok_or("address")?,
            }
        };
        let codec = Vocoder::load().map_err(|_| "vocoder")?;
        let peer = public_peer(host, port).ok_or("network")?;
        let udp = UdpSocket::bind(if peer.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })
        .map_err(|_| "network")?;
        udp.connect(peer).map_err(|_| "network")?;
        udp.set_nonblocking(true).map_err(|_| "network")?;
        udp.send(transport.poll()).map_err(|_| "network")?;
        let now = Instant::now();
        Ok(Self {
            udp,
            transport,
            callsign,
            codec,
            started: now,
            last_poll: now,
            last_reply: None,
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
            Some(true) => {
                let tx = self.tx.get_or_insert_with(|| {
                    self.codec.reset();
                    Transmit {
                        sequence: 0,
                        frame_number: 0,
                        due: None,
                        ending: false,
                        pcm: VecDeque::new(),
                    }
                });
                tx.ending = false;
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
            let remaining = (FRAME_SAMPLES * 7).saturating_sub(tx.pcm.len());
            tx.pcm.extend(
                bytes
                    .chunks_exact(2)
                    .take(remaining)
                    .map(|p| i16::from_le_bytes([p[0], p[1]])),
            );
        }
    }

    pub fn poll(&mut self, socket: &mut WebSocket<TcpStream>) -> Option<&'static str> {
        let now = Instant::now();
        let mut buffer = [0; 256];
        for _ in 0..32 {
            let size = match self.udp.recv(&mut buffer) {
                Ok(size) => size,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Some("network"),
            };
            let datagram = &buffer[..size];
            match &self.transport {
                Transport::Ysf { .. } => match ysf::parse_ysf(datagram) {
                    Some(YsfPacket::Poll(_)) => self.ack(now, socket),
                    Some(YsfPacket::Media(media)) => {
                        let source = std::str::from_utf8(&media.source).ok().map(str::trim);
                        self.receive(media.frame, source, media.end, now, socket);
                    }
                    _ => {}
                },
                Transport::Fcs { .. } => match ysf::parse_fcs(datagram) {
                    Some(FcsPacket::Online | FcsPacket::Reply7(_)) => self.ack(now, socket),
                    Some(FcsPacket::Media(media)) if &media.tag == FCS_ROOM => {
                        self.receive(media.frame, None, media.control & 1 != 0, now, socket);
                    }
                    _ => {}
                },
            }
        }
        match self.last_reply {
            None if now.duration_since(self.started) >= LOGIN_TIMEOUT => return Some("timeout"),
            Some(reply) if now.duration_since(reply) >= LINK_TIMEOUT => return Some("closed"),
            _ => {}
        }
        if now.duration_since(self.last_poll) >= self.transport.keepalive() {
            self.last_poll = now;
            if self.udp.send(self.transport.poll()).is_err() {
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

    fn ack(&mut self, now: Instant, socket: &mut WebSocket<TcpStream>) {
        if !self.is_online() {
            if let Transport::Fcs { info, .. } = &self.transport {
                let _ = self.udp.send(info);
            }
            send_status(socket, "online", "");
        }
        self.last_reply = Some(now);
    }

    fn receive(
        &mut self,
        frame: &[u8; 120],
        source: Option<&str>,
        end: bool,
        now: Instant,
        socket: &mut WebSocket<TcpStream>,
    ) {
        if !self.is_online() || self.is_transmitting() {
            return;
        }
        match ysf_air::decode(frame) {
            Some(FrameKind::Header {
                source: header_source,
            }) => {
                self.end_rx(socket);
                self.start_rx(source.unwrap_or(&header_source), now, socket);
            }
            Some(FrameKind::Voice { words }) => {
                if self.rx.is_none() {
                    let embedded = ysf_air::decode_voice_source(frame);
                    self.start_rx(
                        source.or(embedded.as_deref()).unwrap_or_default(),
                        now,
                        socket,
                    );
                }
                if let Some(rx) = &mut self.rx {
                    rx.last = now;
                    if rx.source.is_empty() {
                        if let Some(callsign) = ysf_air::decode_voice_source(frame) {
                            rx.source = callsign;
                            send_json(
                                socket,
                                &json!({"op":"rx","active":true,"callsign":rx.source}),
                            );
                        }
                    }
                }
                let mut pcm = Vec::with_capacity(FRAME_SAMPLES * 2);
                for word in words {
                    let packed = ysf::unpack_dn_vch(&word);
                    let bits = std::array::from_fn(|i| (packed[i / 8] >> (7 - i % 8)) & 1);
                    if let Ok(samples) = self.codec.decode_ambe2450(&bits) {
                        pcm.extend(samples.into_iter().flat_map(i16::to_le_bytes));
                    }
                }
                if !pcm.is_empty() {
                    let _ = socket.send(Message::Binary(pcm));
                }
            }
            Some(FrameKind::Terminator) => self.end_rx(socket),
            None => {}
        }
        if end {
            self.end_rx(socket);
        }
    }

    fn start_rx(&mut self, source: &str, now: Instant, socket: &mut WebSocket<TcpStream>) {
        self.codec.reset();
        self.rx = Some(Receive {
            source: source.to_owned(),
            last: now,
        });
        send_json(socket, &json!({"op":"rx","active":true,"callsign":source}));
    }

    fn end_rx(&mut self, socket: &mut WebSocket<TcpStream>) {
        if self.rx.take().is_some() {
            send_json(socket, &json!({"op":"rx","active":false}));
        }
    }

    fn send(&mut self, now: Instant) -> io::Result<()> {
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
        let end = tx.due.is_some() && tx.ending && tx.pcm.is_empty();
        let frame = if tx.due.is_none() || end {
            ysf_air::header(&self.callsign, end)
        } else {
            let mut words = [[0u8; 13]; 5];
            for word in &mut words {
                let samples = std::array::from_fn(|_| tx.pcm.pop_front().unwrap_or_default());
                let bits = self
                    .codec
                    .encode_ambe2450(&samples)
                    .map_err(|_| io::Error::other("AMBE encoder"))?;
                let mut packed = [0; 7];
                for (index, bit) in bits.into_iter().enumerate() {
                    packed[index / 8] |= (bit & 1) << (7 - index % 8);
                }
                *word = ysf::pack_dn_vch(&packed);
            }
            let frame = ysf_air::voice(&self.callsign, tx.frame_number, &words);
            tx.frame_number = (tx.frame_number + 1) % 7;
            frame
        }
        .ok_or_else(|| io::Error::other("YSF air frame"))?;
        match &self.transport {
            Transport::Ysf { .. } => {
                let packet = ysf::ysf_media(
                    &self.callsign,
                    &self.callsign,
                    "ALL",
                    tx.sequence,
                    end,
                    &frame,
                )
                .ok_or_else(|| io::Error::other("YSF datagram"))?;
                self.udp.send(&packet)?;
            }
            Transport::Fcs { .. } => {
                let packet = ysf::fcs_media(FCS_ROOM, (tx.sequence << 1) | u8::from(end), &frame)
                    .ok_or_else(|| io::Error::other("FCS datagram"))?;
                self.udp.send(&packet)?;
            }
        }
        tx.sequence = (tx.sequence + 1) & 0x7f;
        tx.due = Some((due + FRAME_PERIOD).max(now + Duration::from_millis(5)));
        if end {
            self.tx = None;
        }
        Ok(())
    }

    pub fn disconnect(&mut self) {
        match &self.transport {
            Transport::Ysf { close, .. } => {
                let _ = self.udp.send(close);
            }
            Transport::Fcs { .. } => {
                let _ = self.udp.send(&ysf::fcs_close());
            }
        }
    }
}
