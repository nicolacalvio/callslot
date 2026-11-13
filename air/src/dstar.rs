// SPDX-License-Identifier: GPL-2.0-or-later

#[path = "dstar_codec.rs"]
mod codec;

use self::codec::Codec;
use crate::session::{public_peer, send_json, send_status};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const FRAME_PERIOD: Duration = Duration::from_millis(20);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(8);
const LOGIN_RETRY: Duration = Duration::from_secs(2);
const LINK_TIMEOUT: Duration = Duration::from_secs(60);
const RX_TIMEOUT: Duration = Duration::from_millis(650);
const SAMPLES: usize = 160;
const REF_OPEN: &[u8; 5] = b"\x05\0\x18\0\x01";
const REF_CLOSE: &[u8; 5] = b"\x05\0\x18\0\0";
const REF_POLL: &[u8; 3] = b"\x03\x60\0";
const SLOW_SYNC: [u8; 3] = [0x55, 0x2d, 0x16];
const SLOW_FILL: [u8; 3] = [0x16, 0x29, 0xf5];
const DSTAR_END: [u8; 9] = [0xdc, 0x8e, 0x0a, 0x40, 0xad, 0xed, 0xad, 0x39, 0x6e];

// Wire formats checked against DroidStar's ref.cpp, xrf.cpp and dcs.cpp,
// ircDDBGateway's ConnectData.cpp and PollData.cpp, and the URFd/XLX servers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flavor {
    Ref,
    Xrf,
    Dcs,
}

struct Wire {
    flavor: Flavor,
    callsign: [u8; 8],
    reflector: [u8; 8],
}

#[derive(PartialEq, Eq)]
enum Control {
    Challenge,
    Accepted { writable: bool },
    Rejected,
    Busy,
    Keepalive,
    Closed,
}

enum Media<'a> {
    Header {
        stream: [u8; 2],
        source: &'a [u8],
    },
    Voice {
        stream: [u8; 2],
        source: Option<&'a [u8]>,
        sequence: u32,
        ambe: &'a [u8; 9],
        end: bool,
    },
}

impl Wire {
    fn new(
        callsign: &str,
        reflector: &str,
        module: u8,
        flavor: &str,
    ) -> Result<Self, &'static str> {
        let (flavor, prefix) = match flavor.trim().to_ascii_lowercase().as_str() {
            "ref" | "dplus" => (Flavor::Ref, b"REF"),
            "xrf" | "dextra" => (Flavor::Xrf, b"XRF"),
            "dcs" => (Flavor::Dcs, b"DCS"),
            _ => return Err("address"),
        };
        let module = module.to_ascii_uppercase();
        let callsign = callsign.trim().as_bytes();
        let reflector = reflector.trim().to_ascii_uppercase();
        let reflector = reflector.as_bytes();
        if !module.is_ascii_uppercase()
            || !(3..=7).contains(&callsign.len())
            || !callsign.iter().all(u8::is_ascii_alphanumeric)
            || reflector.len() != 6
            || !matches!(&reflector[..3], b"REF" | b"XRF" | b"DCS" | b"URF" | b"XLX")
            || !reflector[3..].iter().all(u8::is_ascii_digit)
        {
            return Err("address");
        }
        let mut local = [b' '; 8];
        local[..callsign.len()].copy_from_slice(callsign);
        local.make_ascii_uppercase();
        let mut target = [b' '; 8];
        target[..3].copy_from_slice(prefix);
        target[3..6].copy_from_slice(&reflector[3..6]);
        target[7] = module;
        Ok(Self {
            flavor,
            callsign: local,
            reflector: target,
        })
    }

    fn module(&self) -> u8 {
        self.reflector[7]
    }

    fn local_module(&self) -> [u8; 8] {
        let mut local = self.callsign;
        local[7] = self.module();
        local
    }

    fn reflector_base(&self) -> [u8; 8] {
        let mut target = self.reflector;
        target[7] = b' ';
        target
    }

    fn open(&self) -> Vec<u8> {
        match self.flavor {
            Flavor::Ref => REF_OPEN.to_vec(),
            Flavor::Xrf => [&self.callsign[..], &[self.module(), self.module(), 11]].concat(),
            Flavor::Dcs => {
                let mut packet = vec![0; 519];
                packet[..8].copy_from_slice(&self.callsign);
                packet[8..10].fill(self.module());
                packet[11..19].copy_from_slice(&self.reflector_base());
                packet
            }
        }
    }

    fn login(&self) -> [u8; 28] {
        let mut packet = [0; 28];
        packet[..4].copy_from_slice(b"\x1c\xc0\x04\0");
        let len = self.callsign.iter().position(|&ch| ch == b' ').unwrap_or(8);
        packet[4..4 + len].copy_from_slice(&self.callsign[..len]);
        packet[20..].copy_from_slice(b"DV019999");
        packet
    }

    fn close(&self) -> Vec<u8> {
        if self.flavor == Flavor::Ref {
            return REF_CLOSE.to_vec();
        }
        let mut packet = [&self.callsign[..], &[self.module(), b' ', 0]].concat();
        if self.flavor == Flavor::Dcs {
            packet.extend_from_slice(&self.reflector_base());
        }
        packet
    }

    fn keepalive(&self) -> Vec<u8> {
        match self.flavor {
            Flavor::Ref => REF_POLL.to_vec(),
            Flavor::Xrf => [&self.callsign[..], b"\0"].concat(),
            Flavor::Dcs => [&self.local_module()[..], b"\0", &self.reflector].concat(),
        }
    }

    fn target_base_matches(&self, call: &[u8]) -> bool {
        // XLX/URF can announce the reflector under another protocol prefix.
        call.len() >= 7
            && matches!(&call[..3], b"REF" | b"XRF" | b"DCS" | b"URF" | b"XLX")
            && call[3..7] == self.reflector[3..7]
    }

    fn target_matches(&self, call: &[u8]) -> bool {
        self.target_base_matches(call) && call.get(7) == Some(&self.module())
    }

    fn control_terminator(&self, byte: u8) -> bool {
        byte == 0 || (self.flavor == Flavor::Dcs && byte == b'\n')
    }

    fn control(&self, packet: &[u8]) -> Option<Control> {
        if self.flavor == Flavor::Ref {
            return match packet {
                b"\x05\0\x18\0\x01" => Some(Control::Challenge),
                b"\x05\0\x18\0\0" => Some(Control::Closed),
                b"\x08\xc0\x04\0OKRW" => Some(Control::Accepted { writable: true }),
                b"\x08\xc0\x04\0OKRO" => Some(Control::Accepted { writable: false }),
                b"\x08\xc0\x04\0BUSY" => Some(Control::Busy),
                b"\x08\xc0\x04\0FAIL" => Some(Control::Rejected),
                b"\x03\x60\0" => Some(Control::Keepalive),
                _ => None,
            };
        }
        match packet {
            b"DISCONNECTED" | b"          \0" if self.flavor == Flavor::Xrf => {
                Some(Control::Closed)
            }
            [call @ .., local, remote, b'A', b'C', b'K', end]
                if call == self.callsign
                    && *local == self.module()
                    && *remote == self.module()
                    && self.control_terminator(*end) =>
            {
                Some(Control::Accepted { writable: true })
            }
            [call @ .., local, remote, b'N', b'A', b'K', end]
                if call == self.callsign
                    && *local == self.module()
                    && [self.module(), b' '].contains(remote)
                    && self.control_terminator(*end) =>
            {
                Some(Control::Rejected)
            }
            [call @ .., end]
                if call.len() == 8
                    && self.control_terminator(*end)
                    && (self.target_base_matches(call) || call == self.callsign) =>
            {
                Some(Control::Keepalive)
            }
            _ if self.flavor == Flavor::Dcs
                && packet.len() == 22
                && self.target_matches(&packet[..8])
                && packet[9..16] == self.callsign[..7]
                && packet[17] == self.module() =>
            {
                Some(Control::Keepalive)
            }
            _ if self.flavor == Flavor::Dcs
                && packet.len() == 19
                && packet[..8] == self.callsign
                && packet[8..10] == [self.module(), 0]
                && self.target_base_matches(&packet[10..18])
                && packet[18] == 0 =>
            {
                Some(Control::Closed)
            }
            _ => None,
        }
    }

    fn radio_header(&self) -> [u8; 39] {
        let mut bytes = [0; 39];
        bytes[3..11].copy_from_slice(&self.reflector);
        bytes[11..19].copy_from_slice(&self.local_module());
        bytes[19..27].copy_from_slice(b"CQCQCQ  ");
        bytes[27..35].copy_from_slice(&self.callsign);
        bytes[35..39].copy_from_slice(b"AMBE");
        bytes
    }

    fn dsvt(&self, length: usize, kind: u8, stream: [u8; 2], control: u8) -> Vec<u8> {
        let mut packet = Vec::with_capacity(length);
        let route = if self.flavor == Flavor::Ref {
            packet.extend_from_slice(&[length as u8, 0x80]);
            [2, 1]
        } else {
            [1, 2]
        };
        packet.extend_from_slice(b"DSVT");
        packet.extend_from_slice(&[kind, 0, 0, 0, 0x20, 0, route[0], route[1]]);
        packet.extend_from_slice(&stream);
        packet.push(control);
        packet
    }

    fn header(&self, stream: [u8; 2]) -> Option<Vec<u8>> {
        if self.flavor == Flavor::Dcs {
            return None;
        }
        let mut packet = self.dsvt(
            56 + 2 * usize::from(self.flavor == Flavor::Ref),
            0x10,
            stream,
            0x80,
        );
        let header = self.radio_header();
        packet.extend_from_slice(&header);
        packet.extend_from_slice(&crc(&header).to_le_bytes());
        Some(packet)
    }

    fn voice(&self, stream: [u8; 2], count: u32, ambe: &[u8; 9], end: bool) -> Vec<u8> {
        let seq = (count % 21) as u8;
        let control = seq | if end { 0x40 } else { 0 };
        let slow = if seq == 0 { SLOW_SYNC } else { SLOW_FILL };
        if self.flavor == Flavor::Dcs {
            let mut packet = vec![0; 100];
            packet[..4].copy_from_slice(b"0001");
            packet[4..43].copy_from_slice(&self.radio_header());
            packet[43..45].copy_from_slice(&stream);
            packet[45] = control;
            packet[46..55].copy_from_slice(if end { &DSTAR_END } else { ambe });
            packet[55..58].copy_from_slice(&slow);
            packet[58..61].copy_from_slice(&count.to_le_bytes()[..3]);
            packet[61] = 1;
            packet[63] = b'!';
            packet[64..84].fill(b' ');
            return packet;
        }
        let length = match (self.flavor, end) {
            (Flavor::Ref, true) => 32,
            (Flavor::Ref, false) => 29,
            _ => 27,
        };
        let mut packet = self.dsvt(length, 0x20, stream, control);
        match (self.flavor, end) {
            (Flavor::Ref, true) => {
                packet.extend_from_slice(&[0; 9]);
                packet.extend_from_slice(&[0x55, 0x55, 0x55, 0x55, 0xc8, 0x7a]);
            }
            (Flavor::Xrf, true) => {
                packet.extend_from_slice(&[0x55, 0xc8, 0x7a, 0, 0, 0, 0, 0, 0]);
                packet.extend_from_slice(&[0x25, 0x1a, 0xc6]);
            }
            _ => {
                packet.extend_from_slice(ambe);
                packet.extend_from_slice(&slow);
            }
        }
        packet
    }

    fn media<'a>(&self, mut packet: &'a [u8]) -> Option<Media<'a>> {
        if self.flavor == Flavor::Dcs {
            if packet.len() != 100
                || !packet.starts_with(b"0001")
                || !self.target_matches(&packet[7..15])
            {
                return None;
            }
            let sequence = u32::from_le_bytes([packet[58], packet[59], packet[60], 0]);
            return voice_media(&packet[43..], Some(&packet[31..39]), sequence);
        }
        let ref_end = self.flavor == Flavor::Ref && packet.len() == 32;
        if self.flavor == Flavor::Ref {
            if packet.len() < 2 || packet[0] as usize != packet.len() || packet[1] != 0x80 {
                return None;
            }
            packet = &packet[2..];
        }
        if packet.len() < 15 || !packet.starts_with(b"DSVT") || packet[8] != 0x20 {
            return None;
        }
        match (packet[4], packet.len()) {
            (0x10, 56)
                if packet[14] == 0x80
                    && (self.target_matches(&packet[18..26])
                        || (self.flavor == Flavor::Ref
                            && self.target_matches(&packet[26..34]))) =>
            {
                // Reflectors may rewrite routing fields and retain the original CRC.
                let stream = packet[12..14].try_into().ok()?;
                (stream != [0; 2]).then_some(Media::Header {
                    stream,
                    source: &packet[42..50],
                })
            }
            (0x20, 27) => voice_media(&packet[12..], None, u32::from(packet[14] & 0x1f)),
            (0x20, 30) if ref_end && packet[14] & 0x40 != 0 => {
                voice_media(&packet[12..], None, u32::from(packet[14] & 0x1f))
            }
            _ => None,
        }
    }
}

fn voice_media<'a>(bytes: &'a [u8], source: Option<&'a [u8]>, sequence: u32) -> Option<Media<'a>> {
    let stream = bytes[..2].try_into().ok()?;
    let control = bytes[2];
    if stream == [0; 2] || control & 0xa0 != 0 || control & 0x1f > 20 {
        return None;
    }
    Some(Media::Voice {
        stream,
        source,
        sequence,
        ambe: bytes[3..12].try_into().ok()?,
        end: control & 0x40 != 0,
    })
}

fn crc(bytes: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for byte in bytes {
        crc ^= u16::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0x8408 } else { 0 };
        }
    }
    !crc
}

pub struct Link {
    udp: UdpSocket,
    wire: Wire,
    codec: Codec,
    started: Instant,
    last_poll: Instant,
    last_reply: Option<Instant>,
    login_sent: bool,
    writable: bool,
    next_stream: u16,
    tx: Option<Transmit>,
    rx: Option<Receive>,
}

struct Transmit {
    stream: [u8; 2],
    count: u32,
    due: Option<Instant>,
    ending: bool,
    flushed: bool,
    pcm: VecDeque<i16>,
}

struct Receive {
    stream: [u8; 2],
    sequence: Option<u32>,
    last: Instant,
}

impl Link {
    pub fn connect(
        host: &str,
        port: u16,
        callsign: &str,
        reflector: &str,
        module: u8,
        flavor: &str,
    ) -> Result<Self, &'static str> {
        let wire = Wire::new(callsign, reflector, module, flavor)?;
        if port == 0 {
            return Err("address");
        }
        let peer = public_peer(host, port).ok_or("network")?;
        Self::connect_peer(peer, wire)
    }

    fn connect_peer(peer: SocketAddr, wire: Wire) -> Result<Self, &'static str> {
        let codec = Codec::load().map_err(|_| "vocoder")?;
        let bind = if peer.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let udp = UdpSocket::bind(bind).map_err(|_| "network")?;
        udp.connect(peer).map_err(|_| "network")?;
        udp.set_nonblocking(true).map_err(|_| "network")?;
        let next_stream = udp.local_addr().map_err(|_| "network")?.port();
        udp.send(&wire.open()).map_err(|_| "network")?;
        let now = Instant::now();
        Ok(Self {
            udp,
            wire,
            codec,
            started: now,
            last_poll: now,
            last_reply: None,
            login_sent: false,
            writable: false,
            next_stream,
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
        if value["op"] != "ptt" || !self.writable {
            return;
        }
        match value["down"].as_bool() {
            Some(true) => {
                if let Some(tx) = &mut self.tx {
                    tx.ending = false;
                    tx.flushed = false;
                } else {
                    self.codec.reset();
                    self.next_stream = self.next_stream.wrapping_add(1).max(1);
                    self.tx = Some(Transmit {
                        stream: self.next_stream.to_le_bytes(),
                        count: 0,
                        due: None,
                        ending: false,
                        flushed: false,
                        pcm: VecDeque::new(),
                    });
                }
            }
            Some(false) => {
                if let Some(tx) = &mut self.tx {
                    tx.ending = true;
                }
            }
            None => {}
        }
    }

    pub fn push_pcm(&mut self, bytes: &[u8]) {
        if let Some(tx) = self.tx.as_mut().filter(|tx| !tx.ending) {
            let room = (SAMPLES * 12).saturating_sub(tx.pcm.len());
            tx.pcm.extend(
                bytes
                    .chunks_exact(2)
                    .take(room)
                    .map(|sample| i16::from_le_bytes([sample[0], sample[1]])),
            );
        }
    }

    pub fn poll(&mut self, socket: &mut WebSocket<TcpStream>) -> Option<&'static str> {
        self.poll_at(socket, Instant::now())
    }

    fn poll_at(&mut self, socket: &mut WebSocket<TcpStream>, now: Instant) -> Option<&'static str> {
        if self.is_transmitting()
            || self
                .rx
                .as_ref()
                .is_some_and(|rx| now.duration_since(rx.last) >= RX_TIMEOUT)
        {
            self.end_rx(socket);
        }
        let mut buffer = [0; 2048];
        for _ in 0..32 {
            let size = match self.udp.recv(&mut buffer) {
                Ok(size) => size,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Some("network"),
            };
            let packet = &buffer[..size];
            match self.wire.control(packet) {
                Some(Control::Challenge) if !self.is_online() => {
                    if self.udp.send(&self.wire.login()).is_err() {
                        return Some("network");
                    }
                    self.login_sent = true;
                    self.last_poll = now;
                }
                Some(Control::Accepted { writable })
                    if self.wire.flavor != Flavor::Ref || self.login_sent =>
                {
                    if !self.is_online() {
                        self.writable = writable;
                        self.last_poll = now;
                        send_status(socket, "online", "");
                    }
                    self.last_reply = Some(now);
                }
                Some(Control::Keepalive) => {
                    if self.is_online() {
                        self.last_reply = Some(now);
                    }
                    // Some DCS reflectors require this reply before sending the link ACK.
                    if self.wire.flavor == Flavor::Dcs && size == 22 {
                        if self.udp.send(&self.wire.keepalive()).is_err() {
                            return Some("network");
                        }
                        self.last_poll = now;
                    }
                }
                Some(Control::Rejected) => {
                    return Some(if self.is_online() {
                        "closed"
                    } else {
                        "rejected"
                    });
                }
                Some(Control::Busy) => return Some("busy"),
                Some(Control::Closed) => return Some("closed"),
                _ if self.is_online() => self.receive(packet, now, socket),
                _ => {}
            }
        }

        match self.last_reply {
            None if now.duration_since(self.started) >= LOGIN_TIMEOUT => return Some("timeout"),
            Some(reply) if now.duration_since(reply) >= LINK_TIMEOUT => return Some("closed"),
            _ => {}
        }
        let interval = match (self.is_online(), self.wire.flavor) {
            (false, _) => LOGIN_RETRY,
            (true, Flavor::Ref) => Duration::from_secs(1),
            (true, Flavor::Xrf) => Duration::from_secs(3),
            (true, Flavor::Dcs) => Duration::from_secs(2),
        };
        if now.duration_since(self.last_poll) >= interval {
            let result = if self.is_online() {
                self.udp.send(&self.wire.keepalive())
            } else if self.login_sent {
                self.udp.send(&self.wire.login())
            } else {
                self.udp.send(&self.wire.open())
            };
            if result.is_err() {
                return Some("network");
            }
            self.last_poll = now;
        }
        self.send_voice(now).err()
    }

    fn receive(&mut self, packet: &[u8], now: Instant, socket: &mut WebSocket<TcpStream>) {
        if self.is_transmitting() {
            return;
        }
        match self.wire.media(packet) {
            Some(Media::Header { stream, source }) => {
                self.start_rx(stream, source, now, socket);
            }
            Some(Media::Voice {
                stream,
                source,
                sequence,
                ambe,
                end,
            }) => {
                if !end {
                    if let Some(source) = source {
                        self.start_rx(stream, source, now, socket);
                    }
                }
                let Some(rx) = self.rx.as_mut().filter(|rx| rx.stream == stream) else {
                    return;
                };
                if end {
                    self.end_rx(socket);
                    return;
                }
                let modulus = if self.wire.flavor == Flavor::Dcs {
                    1 << 24
                } else {
                    21
                };
                if rx.sequence.is_some_and(|last| {
                    let delta = (sequence + modulus - last) % modulus;
                    delta == 0 || delta > modulus / 2
                }) {
                    return;
                }
                rx.sequence = Some(sequence);
                rx.last = now;
                if let Ok(samples) = self.codec.decode(ambe) {
                    let pcm = samples.into_iter().flat_map(i16::to_le_bytes).collect();
                    let _ = socket.send(Message::Binary(pcm));
                }
            }
            None => {}
        }
    }

    fn start_rx(
        &mut self,
        stream: [u8; 2],
        source: &[u8],
        now: Instant,
        socket: &mut WebSocket<TcpStream>,
    ) {
        if self.rx.as_ref().is_some_and(|rx| rx.stream == stream) {
            return;
        }
        let Ok(source) = std::str::from_utf8(source) else {
            return;
        };
        let source = source.trim_matches([' ', '\0']);
        if source.is_empty()
            || !source
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == b' ' || ch == b'/')
            || self.wire.callsign.trim_ascii_end() == source.as_bytes()
        {
            return;
        }
        self.end_rx(socket);
        self.codec.reset();
        self.rx = Some(Receive {
            stream,
            sequence: None,
            last: now,
        });
        send_json(socket, &json!({"op":"rx","active":true,"callsign":source}));
    }

    fn end_rx(&mut self, socket: &mut WebSocket<TcpStream>) {
        if self.rx.take().is_some() {
            send_json(socket, &json!({"op":"rx","active":false}));
        }
    }

    fn send_voice(&mut self, now: Instant) -> Result<(), &'static str> {
        let Some(tx) = &mut self.tx else {
            return Ok(());
        };
        if tx.count == 0 {
            if tx.ending && tx.pcm.is_empty() {
                self.tx = None;
                return Ok(());
            }
            if !tx.ending && tx.pcm.len() < SAMPLES * 2 {
                return Ok(());
            }
        }
        if tx.due.is_some_and(|due| now < due) {
            return Ok(());
        }
        if tx.ending && tx.pcm.is_empty() && tx.flushed {
            let packet = self.wire.voice(tx.stream, tx.count, &DSTAR_END, true);
            self.udp.send(&packet).map_err(|_| "network")?;
            self.tx = None;
            return Ok(());
        }

        // mbelib's analysis spans frames. Send a final zero block to flush it.
        tx.flushed = tx.ending && tx.pcm.is_empty();
        let samples = std::array::from_fn(|_| tx.pcm.pop_front().unwrap_or_default());
        let ambe = self.codec.encode(&samples).map_err(|_| "vocoder")?;
        if tx.count == 0 || (self.wire.flavor == Flavor::Ref && tx.count % 21 == 0) {
            if let Some(header) = self.wire.header(tx.stream) {
                self.udp.send(&header).map_err(|_| "network")?;
            }
        }
        let packet = self.wire.voice(tx.stream, tx.count, &ambe, false);
        self.udp.send(&packet).map_err(|_| "network")?;
        tx.count = tx.count.wrapping_add(1);
        // Keep the 20 ms cadence without replaying a backlog in one poll.
        let due = tx.due.unwrap_or(now) + FRAME_PERIOD;
        tx.due = Some(if due <= now { now + FRAME_PERIOD } else { due });
        Ok(())
    }

    pub fn disconnect(&mut self) {
        if let Some(tx) = self.tx.take().filter(|tx| tx.count != 0) {
            let _ = self
                .udp
                .send(&self.wire.voice(tx.stream, tx.count, &DSTAR_END, true));
        }
        let _ = self.udp.send(&self.wire.close());
        self.last_reply = None;
        self.writable = false;
        self.rx = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tungstenite::protocol::Role;

    const REF_ACK: &[u8] = b"\x08\xc0\x04\0OKRW";
    const MODULE_ACK: &[u8] = b"N0CALL  AAACK\0";
    const XRF_HEADER: &[u8] = b"DSVT\x10\0\0\0\x20\0\x01\x02\x12\x34\x80\0\0\0XRF478 AW1TEST ACQCQCQ  W1TEST  AMBE\xda\xc6";
    const XRF_VOICE: &[u8] =
        b"DSVT\x20\0\0\0\x20\0\x01\x02\x12\x34\0\x9e\x8d\x32\x88\x26\x1a\x3f\x61\xe8\x55\x2d\x16";

    #[test]
    fn wire_fixtures() {
        let wire = Wire::new("W1TEST", "URF478", b'A', "xrf").unwrap();
        assert_eq!(wire.open(), b"W1TEST  AA\x0b");
        assert_eq!(wire.close(), b"W1TEST  A \0");
        assert_eq!(wire.keepalive(), b"W1TEST  \0");
        assert_eq!(wire.header([0x12, 0x34]).unwrap(), XRF_HEADER);
        let ambe = XRF_VOICE[15..24].try_into().unwrap();
        assert_eq!(wire.voice([0x12, 0x34], 0, ambe, false), XRF_VOICE);
        assert_eq!(
            wire.voice([0x12, 0x34], 1, ambe, true),
            b"DSVT\x20\0\0\0\x20\0\x01\x02\x12\x34\x41\x55\xc8\x7a\0\0\0\0\0\0\x25\x1a\xc6"
        );
        assert!(wire.control(b"DISCONNECTED") == Some(Control::Closed));
        assert!(wire.control(b"W1TEST  ABACK\0").is_none());
        assert_eq!(crc(b"123456789"), 0x906e);
        assert!(matches!(wire.media(XRF_HEADER), Some(Media::Header { .. })));
        let mut invalid = XRF_HEADER.to_vec();
        invalid[25] = b'B';
        assert!(wire.media(&invalid).is_none());
        assert!(wire.media(&XRF_HEADER[..55]).is_none());

        let wire = Wire::new("N0CALL", "URF478", b'A', "ref").unwrap();
        assert_eq!(wire.open(), b"\x05\0\x18\0\x01");
        assert_eq!(
            wire.login(),
            *b"\x1c\xc0\x04\0N0CALL\0\0\0\0\0\0\0\0\0\0DV019999"
        );
        let end = wire.voice([0x12, 0x34], 22, ambe, true);
        assert_eq!(
            &end[..17],
            b"\x20\x80DSVT\x20\0\0\0\x20\0\x02\x01\x12\x34\x41"
        );
        assert_eq!(&end[26..], b"\x55\x55\x55\x55\xc8\x7a");

        let wire = Wire::new("N0CALL", "URF478", b'A', "dcs").unwrap();
        let open = wire.open();
        assert_eq!(open.len(), 519);
        assert_eq!(&open[..19], b"N0CALL  AA\0DCS478  ");
        assert_eq!(wire.keepalive(), b"N0CALL A\0DCS478 A");
        assert!(wire.control(b"DCS478 A N0CALL AA\n\0  ") == Some(Control::Keepalive));
        assert!(wire.control(b"DCS478 B N0CALL AA\n\0  ").is_none());
        assert!(wire.control(b"N0CALL  A NAK\0") == Some(Control::Rejected));
        assert!(wire.control(b"N0CALL  A NAK\n") == Some(Control::Rejected));
        assert!(wire.control(b"DCS478  \n") == Some(Control::Keepalive));
        assert!(wire.control(b"N0CALL  ABACK\n").is_none());
        let voice = wire.voice([0x12, 0x34], 0x010203, ambe, false);
        assert_eq!(voice.len(), 100);
        assert_eq!(
            &voice[..46],
            b"0001\0\0\0DCS478 AN0CALL ACQCQCQ  N0CALL  AMBE\x12\x34\x06"
        );
        assert_eq!(&voice[46..55], ambe);
        assert_eq!(&voice[58..64], b"\x03\x02\x01\x01\0!");
        assert!(matches!(wire.media(&voice), Some(Media::Voice { .. })));
    }

    #[test]
    fn loopback_login_pcm_and_unlink_for_all_flavors() {
        for (flavor, dcs_challenge) in [
            ("ref", false),
            ("xrf", false),
            ("dcs", false),
            ("dcs", true),
        ] {
            let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            let wire = Wire::new("N0CALL", "URF478", b'A', flavor).unwrap();
            let remote = Wire::new("W1TEST", "URF478", b'A', flavor).unwrap();
            let mut link = Link::connect_peer(peer.local_addr().unwrap(), wire).unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut client = WebSocket::from_raw_socket(client, Role::Client, None);
            let mut server =
                WebSocket::from_raw_socket(listener.accept().unwrap().0, Role::Server, None);
            let mut packet = [0; 600];
            let (size, addr) = peer.recv_from(&mut packet).unwrap();
            assert_eq!(&packet[..size], link.wire.open());
            let start = Instant::now();
            if flavor == "ref" {
                peer.send_to(&packet[..size], addr).unwrap();
                assert_eq!(link.poll_at(&mut server, start), None);
                let size = peer.recv(&mut packet).unwrap();
                assert_eq!(&packet[..size], link.wire.login());
                assert!(!link.is_online());
            }
            if dcs_challenge {
                peer.send_to(b"DCS478 A N0CALL AA\n\0  ", addr).unwrap();
                assert_eq!(link.poll_at(&mut server, start), None);
                assert!(!link.is_online());
                let size = peer.recv(&mut packet).unwrap();
                assert_eq!(&packet[..size], link.wire.keepalive());
            }
            let ack = match (flavor, dcs_challenge) {
                ("ref", _) => REF_ACK,
                (_, true) => b"N0CALL  AAACK\n",
                _ => MODULE_ACK,
            };
            peer.send_to(ack, addr).unwrap();
            assert_eq!(link.poll_at(&mut server, start), None);
            assert!(link.is_online());
            assert_eq!(
                serde_json::from_str::<Value>(&client.read().unwrap().into_text().unwrap())
                    .unwrap()["state"],
                "online"
            );

            let ambe = XRF_VOICE[15..24].try_into().unwrap();
            if let Some(header) = remote.header([0x12, 0x34]) {
                peer.send_to(&header, addr).unwrap();
            }
            let voice = remote.voice([0x12, 0x34], 0, ambe, false);
            peer.send_to(&voice, addr).unwrap();
            peer.send_to(&voice, addr).unwrap();
            peer.send_to(&remote.voice([0x12, 0x34], 1, ambe, true), addr)
                .unwrap();
            assert_eq!(link.poll_at(&mut server, start), None);
            assert_eq!(
                serde_json::from_str::<Value>(&client.read().unwrap().into_text().unwrap())
                    .unwrap()["callsign"],
                "W1TEST"
            );
            assert_eq!(client.read().unwrap().into_data().len(), 320);
            assert_eq!(
                serde_json::from_str::<Value>(&client.read().unwrap().into_text().unwrap())
                    .unwrap()["active"],
                false
            );

            link.on_text(r#"{"op":"ptt","down":true}"#);
            link.push_pcm(&[0; 320]);
            link.on_text(r#"{"op":"ptt","down":false}"#);
            let mut frames = Vec::new();
            for tick in 0..3 {
                assert_eq!(link.poll_at(&mut server, start + FRAME_PERIOD * tick), None);
                if tick == 0 && flavor != "dcs" {
                    let size = peer.recv(&mut packet).unwrap();
                    assert!(matches!(
                        link.wire.media(&packet[..size]),
                        Some(Media::Header { .. })
                    ));
                }
                let size = peer.recv(&mut packet).unwrap();
                frames.push(matches!(
                    link.wire.media(&packet[..size]),
                    Some(Media::Voice { end: true, .. })
                ));
            }
            assert_eq!(frames, [false, false, true]);
            assert!(!link.is_transmitting());
            link.disconnect();
            let size = peer.recv(&mut packet).unwrap();
            assert_eq!(&packet[..size], link.wire.close());
            assert!(!link.is_online());
        }
    }
}
