// SPDX-License-Identifier: GPL-2.0-or-later
//! NXDN reflector client for the CallSlot PCM bridge.
//!
//! Wire references: G4KLX NXDNClients (NXDNNetwork.cpp), MMDVMHost
//! (NXDNAudio.cpp, NXDNSACCH.cpp, NXDNFACCH1.cpp, NXDNCRC.cpp), and URFd
//! (NXDNProtocol.cpp). The reflector transports raw 49-bit AMBE words.

use crate::session::{public_peer, send_json, send_status};
use crate::vocoder::Vocoder;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const HOST: &str = "urf.hamvillage.org";
const PORT: u16 = 41400;
const TALKGROUP: u32 = 478;
const SAMPLES: usize = 160;
const BURST_SAMPLES: usize = SAMPLES * 4;
const BURST_PERIOD: Duration = Duration::from_millis(80);
const KEEPALIVE: Duration = Duration::from_secs(1);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(8);
const LINK_TIMEOUT: Duration = Duration::from_secs(20);
const RX_TIMEOUT: Duration = Duration::from_millis(650);

type Datagram = [u8; 43];
type AmbeWord = [u8; 49];
// Two 14-byte fields, each starting with two adjacent 49-bit words.
const AMBE_OFFSETS: [usize; 4] = [15 * 8, 15 * 8 + 49, 29 * 8, 29 * 8 + 49];
const GROUP: u8 = 0x01;
const DATA: u8 = 0x02;
const START: u8 = 0x04;
const END: u8 = 0x08;
const VCALL: u8 = 0x01;
const TX_REL: u8 = 0x08;

struct Station {
    poll: [u8; 17],
    source: u16,
    talkgroup: u16,
    ran: u8,
}

impl Station {
    fn new(callsign: &str, source: u32, talkgroup: u32, ran: u8) -> Result<Self, &'static str> {
        let source = u16::try_from(source)
            .ok()
            .filter(|id| *id != 0)
            .ok_or("rejected_id")?;
        let talkgroup = u16::try_from(talkgroup)
            .ok()
            .filter(|id| *id != 0)
            .ok_or("address")?;
        let callsign = callsign.trim();
        if callsign.len() > 10
            || !callsign
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !callsign
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'/')
            || ran > 63
        {
            return Err("address");
        }

        let mut poll = *b"NXDNP            ";
        for (field, ch) in poll[5..15].iter_mut().zip(callsign.bytes()) {
            *field = ch.to_ascii_uppercase();
        }
        poll[15..].copy_from_slice(&talkgroup.to_be_bytes());
        Ok(Self {
            poll,
            source,
            talkgroup,
            ran,
        })
    }

    fn unlink(&self) -> [u8; 17] {
        let mut packet = self.poll;
        packet[4] = b'U';
        packet
    }

    fn layer3(&self, message_type: u8) -> [u8; 10] {
        let mut layer3 = [0; 10];
        layer3[0] = message_type;
        layer3[2] = 0x20; // Group call
        layer3[3..5].copy_from_slice(&self.source.to_be_bytes());
        layer3[5..7].copy_from_slice(&self.talkgroup.to_be_bytes());
        layer3
    }

    fn datagram(&self, flags: u8, lich: u8, sacch: [u8; 4]) -> Datagram {
        let mut packet = [0; 43];
        packet[..5].copy_from_slice(b"NXDND");
        packet[5..7].copy_from_slice(&self.source.to_be_bytes());
        packet[7..9].copy_from_slice(&self.talkgroup.to_be_bytes());
        packet[9] = GROUP | flags;
        packet[10] = lich;
        packet[11..15].copy_from_slice(&sacch);
        packet
    }

    fn signal(&self, end: bool) -> Datagram {
        let (flag, kind) = if end { (END, TX_REL) } else { (START, VCALL) };
        let mut packet = self.datagram(flag, 0x81, sacch(self.ran, 0, &[0x10, 0, 0], 0));
        let mut facch = [0; 14];
        facch[..10].copy_from_slice(&self.layer3(kind));
        let crc = crc_msb(&facch, 80, 12, 0x80f);
        facch[10..12].copy_from_slice(&(crc << 4).to_be_bytes());
        packet[15..29].copy_from_slice(&facch);
        packet[29..43].copy_from_slice(&facch);
        packet
    }

    fn voice(&self, fragment: u8, words: &[AmbeWord; 4]) -> Datagram {
        let layer3 = self.layer3(VCALL);
        let sacch = sacch(self.ran, 3 - fragment, &layer3, usize::from(fragment) * 18);
        let mut packet = self.datagram(0, 0xac, sacch);
        for (offset, word) in AMBE_OFFSETS.into_iter().zip(words) {
            for (i, bit) in word.iter().enumerate() {
                set_bit(&mut packet, offset + i, *bit);
            }
        }
        packet
    }
}

fn bit_at(bytes: &[u8], bit: usize) -> u8 {
    (bytes[bit / 8] >> (7 - bit % 8)) & 1
}

fn set_bit(bytes: &mut [u8], bit: usize, value: u8) {
    bytes[bit / 8] |= value << (7 - bit % 8);
}

fn unpack_word(packet: &Datagram, offset: usize) -> AmbeWord {
    std::array::from_fn(|i| bit_at(packet, offset + i))
}

fn crc_msb(bytes: &[u8], bits: usize, width: u32, polynomial: u16) -> u16 {
    let top = 1 << (width - 1);
    let mask = (1 << width) - 1;
    (0..bits).fold(mask, |crc, i| {
        let feedback = (crc & top != 0) ^ (bit_at(bytes, i) != 0);
        ((crc << 1) & mask) ^ if feedback { polynomial } else { 0 }
    })
}

fn sacch(ran: u8, structure: u8, data: &[u8], offset: usize) -> [u8; 4] {
    let mut field = [(structure << 6) | ran, 0, 0, 0];
    for i in 0..18 {
        set_bit(&mut field, 8 + i, bit_at(data, offset + i));
    }
    field[3] |= crc_msb(&field, 26, 6, 0x27) as u8;
    field
}

enum Media {
    Header,
    Voice { first: bool, second: bool },
    End,
}

fn parse_media(packet: &Datagram) -> Option<(u16, u16, Media)> {
    let flags = packet[9];
    if &packet[..5] != b"NXDND" || flags & (GROUP | DATA) != GROUP {
        return None;
    }
    let media = match packet[10] {
        0x81 | 0x83 => match packet[15] & 0x3f {
            VCALL if flags & END == 0 => Media::Header,
            TX_REL if flags & START == 0 => Media::End,
            _ => return None,
        },
        // Ignore the direction bit. LICH options 1 and 2 steal the first
        // and second 14-byte field respectively for FACCH1.
        lich if lich & 0xf1 == 0xa0 && flags & (START | END) == 0 => {
            let option = (lich >> 2) & 3;
            Media::Voice {
                first: option & 2 != 0,
                second: option & 1 != 0,
            }
        }
        _ => return None,
    };
    let source = u16::from_be_bytes([packet[5], packet[6]]);
    let destination = u16::from_be_bytes([packet[7], packet[8]]);
    Some((source, destination, media))
}

pub struct Link {
    udp: UdpSocket,
    station: Station,
    encoder: Vocoder,
    decoder: Vocoder,
    started: Instant,
    last_poll: Instant,
    last_reply: Option<Instant>,
    tx: Option<Transmit>,
    rx: Option<Receive>,
    disconnected: bool,
}

#[derive(Default)]
struct Transmit {
    due: Option<Instant>,
    fragment: u8,
    ending: bool,
    pcm: VecDeque<i16>,
}

struct Receive {
    source: u16,
    last: Instant,
}

impl Link {
    pub fn connect(
        host: &str,
        port: u16,
        callsign: &str,
        source: u32,
        talkgroup: u32,
        ran: u8,
    ) -> Result<Self, &'static str> {
        let existing = host.eq_ignore_ascii_case(HOST) && port == PORT && talkgroup == TALKGROUP;
        if !existing && !crate::radio_catalog::allows("nxdn", host, port, &talkgroup.to_string()) {
            return Err("master");
        }
        let station = Station::new(callsign, source, talkgroup, ran)?;
        let peer = public_peer(host, port).ok_or("network")?;
        Self::connect_peer(peer, station)
    }

    fn connect_peer(peer: SocketAddr, station: Station) -> Result<Self, &'static str> {
        let encoder = Vocoder::load().map_err(|_| "vocoder")?;
        let decoder = Vocoder::load().map_err(|_| "vocoder")?;
        // Older native bridges load successfully even without the raw symbols.
        let silence = encoder
            .encode_ambe2450(&[0; SAMPLES])
            .map_err(|_| "vocoder")?;
        decoder.decode_ambe2450(&silence).map_err(|_| "vocoder")?;

        let bind = if peer.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let udp = UdpSocket::bind(bind).map_err(|_| "network")?;
        udp.connect(peer).map_err(|_| "network")?;
        udp.set_nonblocking(true).map_err(|_| "network")?;
        udp.send(&station.poll).map_err(|_| "network")?;
        let now = Instant::now();
        Ok(Self {
            udp,
            station,
            encoder,
            decoder,
            started: now,
            last_poll: now,
            last_reply: None,
            tx: None,
            rx: None,
            disconnected: false,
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
                    self.encoder.reset();
                    Transmit::default()
                });
                tx.ending = false;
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
            let remaining = (7 * BURST_SAMPLES).saturating_sub(tx.pcm.len());
            tx.pcm.extend(
                bytes
                    .chunks_exact(2)
                    .take(remaining)
                    .map(|pair| i16::from_le_bytes([pair[0], pair[1]])),
            );
        }
    }

    pub fn poll(&mut self, socket: &mut WebSocket<TcpStream>) -> Option<&'static str> {
        self.poll_at(socket, Instant::now())
    }

    fn poll_at(&mut self, socket: &mut WebSocket<TcpStream>, now: Instant) -> Option<&'static str> {
        if self.disconnected {
            return Some("closed");
        }
        // Fit any UDP datagram so oversized packets can be ignored by length,
        // including on Windows, where truncation surfaces as a socket error.
        let mut buffer = [0; 65536];
        for _ in 0..32 {
            let size = match self.udp.recv(&mut buffer) {
                Ok(size) => size,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Some("network"),
            };
            let packet = &buffer[..size];
            if packet == self.station.poll {
                if !self.is_online() {
                    send_status(socket, "online", "");
                }
                self.last_reply = Some(now);
            } else if self.is_online() && !self.is_transmitting() {
                if let Ok(packet) = packet.try_into() {
                    self.receive(packet, now, socket);
                }
            }
        }

        match self.last_reply {
            None if now.duration_since(self.started) >= LOGIN_TIMEOUT => return Some("timeout"),
            Some(reply) if now.duration_since(reply) >= LINK_TIMEOUT => {
                self.end_rx(socket);
                return Some("closed");
            }
            _ => {}
        }
        if now.duration_since(self.last_poll) >= KEEPALIVE {
            if self.udp.send(&self.station.poll).is_err() {
                return Some("network");
            }
            self.last_poll = now;
        }
        if self.is_transmitting()
            || self
                .rx
                .as_ref()
                .is_some_and(|rx| now.duration_since(rx.last) >= RX_TIMEOUT)
        {
            self.end_rx(socket);
        }
        self.send(now).err()
    }

    fn receive(&mut self, packet: &Datagram, now: Instant, socket: &mut WebSocket<TcpStream>) {
        let Some((source, destination, media)) = parse_media(packet) else {
            return;
        };
        if source == self.station.source || destination != self.station.talkgroup {
            return;
        }
        if matches!(media, Media::End) {
            if self.rx.as_ref().is_some_and(|rx| rx.source == source) {
                self.end_rx(socket);
            }
            return;
        }
        if self.rx.as_ref().is_none_or(|rx| rx.source != source) {
            self.end_rx(socket);
            self.decoder.reset();
            send_json(
                socket,
                &json!({"op":"rx","active":true,"src":source,"dst":destination}),
            );
        }
        self.rx = Some(Receive { source, last: now });

        if let Media::Voice { first, second } = media {
            let mut pcm = Vec::with_capacity(BURST_SAMPLES * 2);
            for (offset, present) in AMBE_OFFSETS.into_iter().zip([first, first, second, second]) {
                let samples = if present {
                    self.decoder
                        .decode_ambe2450(&unpack_word(packet, offset))
                        .unwrap_or([0; SAMPLES])
                } else {
                    [0; SAMPLES]
                };
                pcm.extend(samples.into_iter().flat_map(i16::to_le_bytes));
            }
            let _ = socket.send(Message::Binary(pcm));
        }
    }

    fn end_rx(&mut self, socket: &mut WebSocket<TcpStream>) {
        if self.rx.take().is_some() {
            send_json(socket, &json!({"op":"rx","active":false}));
        }
    }

    fn send(&mut self, now: Instant) -> Result<(), &'static str> {
        let Some(tx) = &mut self.tx else {
            return Ok(());
        };
        if tx.due.is_none() {
            if tx.ending && tx.pcm.is_empty() {
                self.tx = None;
                return Ok(());
            }
            if !tx.ending && tx.pcm.len() < BURST_SAMPLES {
                return Ok(());
            }
            self.udp
                .send(&self.station.signal(false))
                .map_err(|_| "network")?;
            tx.due = Some(now + BURST_PERIOD);
            return Ok(());
        }
        let due = tx.due.unwrap_or(now);
        if now < due {
            return Ok(());
        }
        if tx.ending && tx.pcm.is_empty() {
            self.udp
                .send(&self.station.signal(true))
                .map_err(|_| "network")?;
            self.tx = None;
            return Ok(());
        }

        let mut words = [[0; 49]; 4];
        for word in &mut words {
            let samples = std::array::from_fn(|_| tx.pcm.pop_front().unwrap_or_default());
            *word = self
                .encoder
                .encode_ambe2450(&samples)
                .map_err(|_| "vocoder")?;
        }
        self.udp
            .send(&self.station.voice(tx.fragment, &words))
            .map_err(|_| "network")?;
        tx.fragment = (tx.fragment + 1) % 4;
        tx.due = Some((due + BURST_PERIOD).max(now + BURST_PERIOD / 2));
        Ok(())
    }

    pub fn disconnect(&mut self) {
        if self.disconnected {
            return;
        }
        if self.tx.take().is_some_and(|tx| tx.due.is_some()) {
            let _ = self.udp.send(&self.station.signal(true));
        }
        let _ = self.udp.send(&self.station.unlink());
        self.last_reply = None;
        self.rx = None;
        self.disconnected = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tungstenite::protocol::Role;

    const POLL: &[u8; 17] = b"NXDNPN0CALL    \x01\xde";
    const HEADER: &[u8; 43] = b"NXDND\x12\x34\x01\xde\x05\x81\x01\x10\x00\x0f\x01\x00\x20\x12\x34\x01\xde\x00\x00\x00\xf3\xf0\x00\x00\x01\x00\x20\x12\x34\x01\xde\x00\x00\x00\xf3\xf0\x00\x00";
    const END: &[u8; 43] = b"NXDND\x12\x34\x01\xde\x09\x81\x01\x10\x00\x0f\x08\x00\x20\x12\x34\x01\xde\x00\x00\x00\x1e\x30\x00\x00\x08\x00\x20\x12\x34\x01\xde\x00\x00\x00\x1e\x30\x00\x00";
    const VOICE: &[u8; 43] = b"NXDND\x12\x34\x01\xde\x01\xac\xc1\x01\x00\x2e\xc9\x1a\x2b\x3c\x4d\x5e\x50\x48\xd1\x59\xe2\x6a\xc0\x00\x29\x1a\x2b\x3c\x4d\x5e\xdf\xfc\xd1\x59\xe2\x68\x00\x00";

    #[test]
    fn reflector_wire_fixtures() {
        let station = Station::new(" n0call ", 0x1234, 478, 1).unwrap();
        assert_eq!(&station.poll, POLL);
        assert_eq!(&station.signal(false), HEADER);
        assert_eq!(&station.signal(true), END);
        let words = [
            0x1923456789abcu64,
            0x14123456789ab,
            0x0523456789abd,
            0x17ff3456789a0,
        ]
        .map(|word| std::array::from_fn(|i| ((word >> (48 - i)) & 1) as u8));
        assert_eq!(&station.voice(0, &words), VOICE);
        assert_eq!(AMBE_OFFSETS.map(|offset| unpack_word(VOICE, offset)), words);
        for (index, sacch) in [
            [0xc1, 0x01, 0x00, 0x2e],
            [0x81, 0x80, 0x48, 0xc8],
            [0x41, 0x40, 0x1d, 0xfb],
            [0x01, 0x80, 0x00, 0x00],
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(station.voice(index as u8, &words)[11..15], sacch);
        }
    }

    #[test]
    fn allowlist_and_station_fields() {
        for (host, port, tg) in [
            ("127.0.0.1", PORT, TALKGROUP),
            ("urf.hamvillage.org.example.net", PORT, TALKGROUP),
            (HOST, 41000, TALKGROUP),
            (HOST, PORT, 479),
        ] {
            assert_eq!(
                Link::connect(host, port, "N0CALL", 1234, tg, 1).err(),
                Some("master")
            );
        }
        for source in [0, 65536, u32::MAX] {
            assert_eq!(
                Link::connect(HOST, PORT, "N0CALL", source, TALKGROUP, 1).err(),
                Some("rejected_id")
            );
        }
        for callsign in ["", "NØCALL", "N0 CALL", "ABCDEFGHIJK"] {
            assert_eq!(
                Link::connect(HOST, PORT, callsign, 1234, TALKGROUP, 1).err(),
                Some("address")
            );
        }
        assert_eq!(
            Link::connect(HOST, PORT, "N0CALL", 1234, TALKGROUP, 64).err(),
            Some("address")
        );
        let station = Station::new("N0CALL/P", 65535, 478, 63).unwrap();
        assert_eq!(&station.poll[5..15], b"N0CALL/P  ");
        assert_eq!(station.signal(false)[11], 63);
        assert_eq!(station.voice(0, &[[0; 49]; 4])[11], 0xff);
    }

    #[test]
    fn media_types_and_facch_stealing() {
        assert!(matches!(
            parse_media(HEADER),
            Some((0x1234, 478, Media::Header))
        ));
        assert!(matches!(parse_media(END), Some((0x1234, 478, Media::End))));
        for option in 0..4 {
            let mut packet = *VOICE;
            packet[10] = 0xa2 | (option << 2);
            let Some((0x1234, 478, Media::Voice { first, second })) = parse_media(&packet) else {
                panic!("expected outbound voice");
            };
            assert_eq!((first, second), (option & 2 != 0, option & 1 != 0));
        }
        for flags in [0, GROUP | DATA, GROUP | START, GROUP | super::END] {
            let mut packet = *VOICE;
            packet[9] = flags;
            assert!(parse_media(&packet).is_none());
        }
    }

    #[test]
    fn loopback_reflector_rx_tx_and_disconnect() {
        let mut test = Loopback::new();
        let peer = test.receive_poll();
        test.link.on_text(r#"{"op":"ptt","down":true}"#);
        assert!(!test.link.is_transmitting());
        let mut wrong_poll = *POLL;
        wrong_poll[16] ^= 1;
        test.reflector.send_to(&wrong_poll, peer).unwrap();
        test.tick(Duration::ZERO);
        assert!(!test.link.is_online());
        test.reflector.send_to(POLL, peer).unwrap();
        assert_eq!(test.link.poll(&mut test.server), None);
        assert!(test.link.is_online());
        assert_eq!(
            test.read_json(),
            json!({"op":"status","state":"online","detail":""})
        );

        // Begin on a voice packet to exercise late entry. The station's own
        // echo and other talkgroups must have no effect on the RX stream.
        let remote = Station::new("N0TEST", 2345, 478, 1).unwrap();
        let tone = [0, 5290, 8560, 8560, 5290, 0, -5290, -8560, -8560, -5290];
        let pcm = std::array::from_fn(|i| tone[i % tone.len()]);
        let codec = Vocoder::load().unwrap();
        for fragment in 0..3 {
            let words = std::array::from_fn(|_| codec.encode_ambe2450(&pcm).unwrap());
            let voice = remote.voice(fragment, &words);
            test.reflector.send_to(&voice, peer).unwrap();
        }
        test.reflector.send_to(VOICE, peer).unwrap();
        test.reflector.send_to(END, peer).unwrap();
        let other_group = Station::new("N0TEST", 2345, 479, 1).unwrap();
        test.reflector
            .send_to(&other_group.signal(true), peer)
            .unwrap();
        test.reflector.send_to(&remote.signal(true), peer).unwrap();
        test.tick(Duration::from_millis(10));
        assert_eq!(
            test.read_json(),
            json!({"op":"rx","active":true,"src":2345,"dst":478})
        );
        let mut peak = 0;
        for _ in 0..3 {
            let bytes = test.client.read().unwrap().into_data();
            assert_eq!(bytes.len(), BURST_SAMPLES * 2);
            peak = peak.max(
                bytes
                    .chunks_exact(2)
                    .map(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs())
                    .max()
                    .unwrap(),
            );
        }
        assert!(peak > 200);
        assert_eq!(test.read_json(), json!({"op":"rx","active":false}));

        test.link.on_text(r#"{"op":"ptt","down":true}"#);
        let pcm_bytes: Vec<_> = pcm.into_iter().flat_map(i16::to_le_bytes).collect();
        for _ in 0..5 {
            test.link.push_pcm(&pcm_bytes);
        }
        test.link.on_text(r#"{"op":"ptt","down":false}"#);
        assert!(test.link.is_transmitting());
        test.tick(Duration::from_millis(20));
        assert_eq!(&test.read_udp(), HEADER);
        codec.reset();
        for (fragment, ms) in [(0, 100), (1, 180)] {
            test.tick(Duration::from_millis(ms));
            let voice: Datagram = test.read_udp().try_into().unwrap();
            let words = AMBE_OFFSETS.map(|offset| unpack_word(&voice, offset));
            let expected = std::array::from_fn(|i| {
                let samples = if fragment == 0 || i == 0 {
                    pcm
                } else {
                    [0; SAMPLES]
                };
                codec.encode_ambe2450(&samples).unwrap()
            });
            assert_eq!(words, expected);
            assert_eq!(voice, test.link.station.voice(fragment, &expected));
        }
        test.tick(Duration::from_millis(260));
        assert_eq!(&test.read_udp(), END);
        assert!(!test.link.is_transmitting());

        test.tick(KEEPALIVE);
        assert_eq!(&test.read_udp(), POLL);
        test.link.disconnect();
        assert_eq!(test.read_udp(), b"NXDNUN0CALL    \x01\xde");
        assert!(!test.link.is_online());
        assert_eq!(test.link.poll(&mut test.server), Some("closed"));
    }

    #[test]
    fn loopback_login_and_receive_timeouts() {
        let mut test = Loopback::new();
        let peer = test.receive_poll();
        assert_eq!(
            test.link
                .poll_at(&mut test.server, test.start + LOGIN_TIMEOUT),
            Some("timeout")
        );

        test.reflector.send_to(POLL, peer).unwrap();
        let remote = Station::new("N0TEST", 2345, 478, 1).unwrap();
        test.reflector.send_to(&remote.signal(false), peer).unwrap();
        test.tick(LOGIN_TIMEOUT);
        assert_eq!(test.read_json()["state"], "online");
        assert_eq!(test.read_json()["active"], true);
        test.tick(LOGIN_TIMEOUT + RX_TIMEOUT);
        assert_eq!(test.read_json()["active"], false);
        assert_eq!(
            test.link
                .poll_at(&mut test.server, test.start + LOGIN_TIMEOUT + LINK_TIMEOUT),
            Some("closed")
        );
    }

    struct Loopback {
        reflector: UdpSocket,
        link: Link,
        client: WebSocket<TcpStream>,
        server: WebSocket<TcpStream>,
        start: Instant,
    }

    impl Loopback {
        fn new() -> Self {
            let reflector = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
            reflector
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let (server, _) = listener.accept().unwrap();
            server
                .set_write_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let station = Station::new("N0CALL", 0x1234, 478, 1).unwrap();
            let link = Link::connect_peer(reflector.local_addr().unwrap(), station).unwrap();
            let start = link.started;
            Self {
                reflector,
                link,
                start,
                client: WebSocket::from_raw_socket(client, Role::Client, None),
                server: WebSocket::from_raw_socket(server, Role::Server, None),
            }
        }

        fn tick(&mut self, elapsed: Duration) {
            assert_eq!(
                self.link.poll_at(&mut self.server, self.start + elapsed),
                None
            );
        }

        fn receive_poll(&self) -> SocketAddr {
            let mut bytes = [0; 64];
            let (size, peer) = self.reflector.recv_from(&mut bytes).unwrap();
            assert_eq!(&bytes[..size], POLL);
            peer
        }

        fn read_udp(&self) -> Vec<u8> {
            let mut bytes = [0; 64];
            let size = self.reflector.recv(&mut bytes).unwrap();
            bytes[..size].to_vec()
        }

        fn read_json(&mut self) -> Value {
            serde_json::from_str(self.client.read().unwrap().to_text().unwrap()).unwrap()
        }
    }
}
