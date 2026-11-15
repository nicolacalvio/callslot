//! BrandMeister Open DMR Terminal (Rewind) on UDP.
//!
//! The packet layout follows the public BrandMeister wiki page
//! "Open DMR Terminal Protocol" and the field sizes in the published
//! Rewind transport description. The voice header is the 9-byte ETSI
//! link-control PDU this bridge already uses for Homebrew, plus a zero
//! CRC, which the wiki says may be omitted. Group subscription type is 7.

use crate::browser_ambe::BrowserAmbe;
use crate::session::{host_allowed, public_peer, routable};
use crate::vocoder::Vocoder;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const LOGIN_WAIT: Duration = Duration::from_secs(8);
const MASTER_WAIT: Duration = Duration::from_secs(30);
const PACE: Duration = Duration::from_millis(60);
const BURST_SAMPLES: usize = 480;
const TX_PREFILL: usize = BURST_SAMPLES * 2;
const KEEPALIVE: u16 = 0x0000;
const CLOSE: u16 = 0x0001;
const CHALLENGE: u16 = 0x0002;
const AUTH: u16 = 0x0003;
const REDIRECT: u16 = 0x0008;
const CONFIG: u16 = 0x0900;
const SUBSCRIBE: u16 = 0x0901;
const CANCEL: u16 = 0x0902;
const VOICE_HEADER: u16 = 0x0911;
const VOICE_END: u16 = 0x0912;
const AUDIO: u16 = 0x0920;
const SUPER: u16 = 0x0928;
const FAILURE: u16 = 0x0929;
const SERVICE: u8 = 0x21;
const REALTIME: u16 = 1;
const PRIVATE_VOICE: u32 = 5;
const GROUP_VOICE: u32 = 7;

#[derive(Clone, Copy)]
enum Phase {
    Hello,
    Auth,
    Subscribed,
    Online,
}

struct Playing {
    src: u32,
    last: Instant,
}

pub struct Link {
    udp: UdpSocket,
    phase: Phase,
    dmr_id: u32,
    callsign: String,
    password: String,
    dst: u32,
    private_call: bool,
    seq: u32,
    rt_seq: u32,
    keyed: bool,
    ending: bool,
    pcm: VecDeque<i16>,
    pending: Option<u8>,
    browser_ambe: Option<BrowserAmbe>,
    last_voice: Instant,
    last_ping: Instant,
    last_rx: Instant,
    deadline: Instant,
    playing: Option<Playing>,
    voice_open: bool,
    redirected: bool,
    subscribed: Option<(u32, u32)>,
    announced: bool,
}

pub struct Open {
    pub host: String,
    pub port: u16,
    pub dmr_id: u32,
    pub callsign: String,
    pub password: String,
    pub dst: u32,
    pub private_call: bool,
    pub browser_ambe: bool,
}

impl Link {
    pub fn connect(open: &Open) -> Result<Self, &'static str> {
        if open.host.is_empty() || !host_allowed(&open.host) {
            return Err("master");
        }
        let peer = public_peer(&open.host, open.port).ok_or("network")?;
        Self::connect_peer(open, peer)
    }

    fn connect_peer(open: &Open, peer: SocketAddr) -> Result<Self, &'static str> {
        let udp = UdpSocket::bind("0.0.0.0:0").map_err(|_| "network")?;
        udp.connect(peer).map_err(|_| "network")?;
        udp.set_nonblocking(true).map_err(|_| "network")?;
        let now = Instant::now();
        let mut link = Self {
            udp,
            phase: Phase::Hello,
            dmr_id: open.dmr_id,
            callsign: open.callsign.to_ascii_uppercase(),
            password: open.password.clone(),
            dst: open.dst,
            private_call: open.private_call,
            seq: 1,
            rt_seq: 1,
            keyed: false,
            ending: false,
            pcm: VecDeque::new(),
            pending: None,
            browser_ambe: open.browser_ambe.then(BrowserAmbe::default),
            last_voice: now,
            last_ping: now,
            last_rx: now,
            deadline: now + LOGIN_WAIT,
            playing: None,
            voice_open: false,
            redirected: false,
            subscribed: None,
            announced: false,
        };
        if !link.send_hello() {
            return Err("network");
        }
        Ok(link)
    }

    pub fn is_online(&self) -> bool {
        matches!(self.phase, Phase::Online)
    }

    pub fn is_transmitting(&self) -> bool {
        self.keyed
    }

    pub fn on_text(&mut self, text: &str) -> Option<serde_json::Value> {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return None;
        };
        match value.get("op").and_then(|item| item.as_str()) {
            Some("ptt") => {
                let down = value
                    .get("down")
                    .and_then(|item| item.as_bool())
                    .unwrap_or(false);
                self.set_ptt(down);
                None
            }
            Some("tune") => {
                let dst = value.get("dst").and_then(|item| item.as_u64()).unwrap_or(0) as u32;
                let private_call = value
                    .get("private")
                    .and_then(|item| item.as_bool())
                    .unwrap_or(false);
                if self.keyed || !(1..=0xff_ffff).contains(&dst) {
                    return Some(serde_json::json!({"op":"tune","ok":false,"dst":dst}));
                }
                self.retune(dst, private_call);
                Some(serde_json::json!({"op":"tune","ok":true,"proto":"odtp","dst":dst}))
            }
            Some("burst") => Some(serde_json::json!({
                "op": "burst",
                "ok": false,
                "why": value.get("why").and_then(|item| item.as_str()).unwrap_or(""),
                "dst": value.get("dst").and_then(|item| item.as_u64()).unwrap_or(0),
            })),
            _ => None,
        }
    }

    pub fn push_pcm(&mut self, bytes: &[u8]) {
        if !self.keyed || self.ending {
            return;
        }
        if let Some(queue) = &mut self.browser_ambe {
            queue.push(bytes);
            return;
        }
        let mut rest = bytes;
        if let Some(high) = self.pending.take() {
            if let Some((low, tail)) = rest.split_first() {
                self.pcm.push_back(i16::from_le_bytes([high, *low]));
                rest = tail;
            } else {
                self.pending = Some(high);
                return;
            }
        }
        let mut pairs = rest.chunks_exact(2);
        for pair in pairs.by_ref() {
            self.pcm.push_back(i16::from_le_bytes([pair[0], pair[1]]));
        }
        self.pending = pairs.remainder().first().copied();
    }

    pub fn poll(
        &mut self,
        vocoder: &Vocoder,
        socket: &mut WebSocket<std::net::TcpStream>,
    ) -> Option<&'static str> {
        let mut buf = [0u8; 1500];
        loop {
            match self.udp.recv(&mut buf) {
                Ok(size) => {
                    self.last_rx = Instant::now();
                    self.deadline = Instant::now() + LOGIN_WAIT;
                    if let Some(detail) = self.on_udp(&buf[..size], vocoder, socket) {
                        return Some(detail);
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return Some("network"),
            }
        }
        if !self.is_online() && Instant::now() > self.deadline {
            return Some("timeout");
        }
        if self.is_online() && self.last_rx.elapsed() > MASTER_WAIT {
            return Some("timeout");
        }
        if matches!(self.phase, Phase::Hello | Phase::Online)
            && self.last_ping.elapsed() >= Duration::from_secs(5)
        {
            if !self.send_hello() {
                return Some("network");
            }
        }
        if self.is_online() {
            self.pace(vocoder);
            self.rx_gap(socket);
        }
        None
    }

    pub fn disconnect(&mut self) {
        if self.voice_open {
            let _ = self.send_rt(VOICE_END, &[]);
            self.keyed = false;
        }
        let _ = self.send_routine(CLOSE, &[]);
    }

    fn on_udp(
        &mut self,
        buf: &[u8],
        vocoder: &Vocoder,
        socket: &mut WebSocket<std::net::TcpStream>,
    ) -> Option<&'static str> {
        let frame = parse_frame(buf)?;
        match frame.kind {
            CHALLENGE => {
                let hash = sha256_concat(&frame.payload, self.password.as_bytes());
                if !self.send_routine(AUTH, &hash) {
                    return Some("network");
                }
                self.phase = Phase::Auth;
            }
            KEEPALIVE if matches!(self.phase, Phase::Auth) => {
                let options = 1u32.to_le_bytes();
                if !self.send_routine(CONFIG, &options) {
                    return Some("network");
                }
                let subscription = rx_subscription(self.dmr_id, self.dst, self.private_call);
                self.send_sub(SUBSCRIBE, subscription);
                self.phase = Phase::Subscribed;
                self.subscribed = Some(subscription);
            }
            SUBSCRIBE if matches!(self.phase, Phase::Subscribed) => {
                self.mark_online(socket);
            }
            SUPER if matches!(self.phase, Phase::Subscribed) => {
                self.mark_online(socket);
                self.on_super(&frame.payload, socket);
            }
            FAILURE => return Some("rejected"),
            REDIRECT => {
                if let Some(detail) = self.follow(&frame.payload) {
                    return Some(detail);
                }
            }
            SUPER if self.is_online() => self.on_super(&frame.payload, socket),
            VOICE_HEADER if self.is_online() => {
                if let Some((src, dst, private_call)) = read_voice_lc(&frame.payload) {
                    let expected = rx_subscription(self.dmr_id, self.dst, self.private_call);
                    if src == self.dmr_id || rx_subscription(dst, dst, private_call) == expected {
                        self.accept_rx(src, dst, "", socket);
                    }
                }
            }
            AUDIO if self.is_online() => self.on_audio(&frame.payload, vocoder, socket),
            VOICE_END if self.is_online() => self.end_rx(socket),
            CLOSE => return Some("closed"),
            _ => {}
        }
        None
    }

    fn mark_online(&mut self, socket: &mut WebSocket<std::net::TcpStream>) {
        if self.announced {
            self.phase = Phase::Online;
            return;
        }
        self.phase = Phase::Online;
        self.announced = true;
        self.last_rx = Instant::now();
        self.last_ping = Instant::now();
        crate::session::send_status(socket, "online", "");
    }

    fn follow(&mut self, payload: &[u8]) -> Option<&'static str> {
        if self.redirected || payload.len() < 8 {
            return None;
        }
        let family = u16::from_le_bytes([payload[0], payload[1]]);
        if family != 2 {
            return None;
        }
        let Some(peer) = redirect_target(payload) else {
            return Some("master");
        };
        self.redirected = true;
        if self.udp.connect(peer).is_err() {
            return Some("network");
        }
        self.phase = Phase::Hello;
        if !self.send_hello() {
            return Some("network");
        }
        None
    }

    fn on_super(&mut self, payload: &[u8], socket: &mut WebSocket<std::net::TcpStream>) {
        if payload.len() < 12 {
            return;
        }
        let src = u32::from_le_bytes(payload[4..8].try_into().unwrap());
        let dst = u32::from_le_bytes(payload[8..12].try_into().unwrap());
        let callsign = if payload.len() >= 22 {
            let raw = &payload[12..22];
            let text = String::from_utf8_lossy(raw)
                .trim_matches('\0')
                .trim()
                .chars()
                .filter(|ch| ch.is_ascii_graphic() || *ch == ' ')
                .collect::<String>();
            text
        } else {
            String::new()
        };
        self.accept_rx(src, dst, &callsign, socket);
    }

    fn accept_rx(
        &mut self,
        src: u32,
        dst: u32,
        callsign: &str,
        socket: &mut WebSocket<std::net::TcpStream>,
    ) {
        if src == self.dmr_id {
            self.end_rx(socket);
            self.playing = Some(Playing {
                src,
                last: Instant::now(),
            });
        } else if src != 0 && !self.keyed {
            self.begin_rx(src, dst, callsign, socket);
        }
    }

    fn begin_rx(
        &mut self,
        src: u32,
        dst: u32,
        callsign: &str,
        socket: &mut WebSocket<std::net::TcpStream>,
    ) {
        if !callsign.is_empty()
            || !self
                .playing
                .as_ref()
                .is_some_and(|playing| playing.src == src)
        {
            crate::session::send_json(
                socket,
                &serde_json::json!({
                    "op": "rx", "active": true, "src": src, "dst": dst, "callsign": callsign,
                }),
            );
        }
        self.playing = Some(Playing {
            src,
            last: Instant::now(),
        });
    }

    fn on_audio(
        &mut self,
        payload: &[u8],
        vocoder: &Vocoder,
        socket: &mut WebSocket<std::net::TcpStream>,
    ) {
        if payload.len() < 27 || self.keyed {
            return;
        }
        if let Some(playing) = self.playing.as_mut() {
            playing.last = Instant::now();
            if playing.src == self.dmr_id {
                return;
            }
        } else {
            let dst = if self.private_call {
                self.dmr_id
            } else {
                self.dst
            };
            self.begin_rx(0, dst, "", socket);
        }
        if self.browser_ambe.is_some() {
            let _ = socket.send(Message::Binary(payload[..27].to_vec()));
            return;
        }
        let mut pcm = Vec::with_capacity(960);
        for index in 0..3 {
            let mut word = [0u8; 9];
            word.copy_from_slice(&payload[index * 9..index * 9 + 9]);
            if let Ok(frame) = vocoder.decode(&word) {
                for sample in frame {
                    pcm.extend_from_slice(&sample.to_le_bytes());
                }
            }
        }
        if !pcm.is_empty() {
            let _ = socket.send(Message::Binary(pcm));
        }
    }

    fn end_rx(&mut self, socket: &mut WebSocket<std::net::TcpStream>) {
        if self
            .playing
            .take()
            .is_some_and(|playing| playing.src != self.dmr_id)
        {
            crate::session::send_json(socket, &serde_json::json!({"op":"rx","active":false}));
        }
    }

    fn rx_gap(&mut self, socket: &mut WebSocket<std::net::TcpStream>) {
        let stale = self
            .playing
            .as_ref()
            .is_some_and(|playing| playing.last.elapsed() > Duration::from_millis(400));
        if stale {
            self.end_rx(socket);
        }
    }

    fn retune(&mut self, dst: u32, private_call: bool) {
        if self.dst != dst || self.private_call != private_call {
            self.playing = None;
        }
        self.dst = dst;
        self.private_call = private_call;
        if !self.is_online() {
            return;
        }
        let subscription = rx_subscription(self.dmr_id, dst, private_call);
        if self.subscribed == Some(subscription) {
            return;
        }
        if let Some(previous) = self.subscribed {
            self.send_sub(CANCEL, previous);
        }
        self.send_sub(SUBSCRIBE, subscription);
        self.subscribed = Some(subscription);
    }

    fn set_ptt(&mut self, down: bool) {
        if !self.is_online() {
            return;
        }
        if down && self.keyed {
            self.ending = false;
            return;
        }
        if down {
            self.keyed = true;
            self.pcm.clear();
            self.pending = None;
            if let Some(queue) = &mut self.browser_ambe {
                queue.clear();
            }
            self.voice_open = false;
        } else if self.keyed {
            self.ending = true;
        }
    }

    fn pace(&mut self, vocoder: &Vocoder) {
        if !self.keyed {
            return;
        }
        let empty = self
            .browser_ambe
            .as_ref()
            .map_or(self.pcm.is_empty(), BrowserAmbe::is_empty);
        if !self.voice_open {
            if self.ending && empty {
                self.keyed = false;
                self.ending = false;
                return;
            }
            let ready = self
                .browser_ambe
                .as_ref()
                .map_or(self.pcm.len() >= TX_PREFILL, BrowserAmbe::ready);
            if !self.ending && !ready {
                return;
            }
            vocoder.reset();
            self.voice_open = true;
            let header = super_header(self.dmr_id, self.dst, &self.callsign, self.private_call);
            let _ = self.send_rt(SUPER, &header);
            let lc = voice_lc(self.dst, self.dmr_id, self.private_call);
            let seq = self.rt_seq;
            let _ = self.send(VOICE_HEADER, REALTIME, seq, &lc);
            let _ = self.send(VOICE_HEADER, REALTIME, seq, &lc);
            self.rt_seq = self.rt_seq.wrapping_add(1);
            self.last_voice = Instant::now();
            return;
        }
        if self.last_voice.elapsed() < PACE {
            return;
        }
        if self.ending && empty {
            let _ = self.send_rt(VOICE_END, &[]);
            self.keyed = false;
            self.ending = false;
            self.voice_open = false;
            self.pending = None;
            return;
        }
        let word = if let Some(queue) = &mut self.browser_ambe {
            queue.burst(self.ending)
        } else {
            // Retain a partial burst when the microphone is late. Pad only on release.
            let consume_pcm = self.ending || self.pcm.len() >= BURST_SAMPLES;
            let mut burst = [0; 27];
            for word in burst.chunks_exact_mut(9) {
                let frame = if consume_pcm {
                    self.take_pcm()
                } else {
                    [0; 160]
                };
                if let Ok(encoded) = vocoder.encode(&frame) {
                    word.copy_from_slice(&encoded);
                }
            }
            burst
        };
        let _ = self.send_rt(AUDIO, &word);
        // Correct minor drift without bunching multiple bursts after a late wake-up.
        self.last_voice = (self.last_voice + PACE).max(Instant::now() - Duration::from_millis(5));
    }

    fn take_pcm(&mut self) -> [i16; 160] {
        let mut frame = [0i16; 160];
        for sample in &mut frame {
            *sample = self.pcm.pop_front().unwrap_or(0);
        }
        frame
    }

    fn send_hello(&mut self) -> bool {
        let mut body = Vec::new();
        body.extend_from_slice(&self.dmr_id.to_le_bytes());
        body.push(SERVICE);
        body.extend_from_slice(b"Callslot");
        let ok = self.send_routine(KEEPALIVE, &body);
        self.last_ping = Instant::now();
        ok
    }

    fn send_sub(&mut self, kind: u16, (session_type, target): (u32, u32)) {
        let mut body = Vec::with_capacity(8);
        body.extend_from_slice(&session_type.to_le_bytes());
        body.extend_from_slice(&target.to_le_bytes());
        let _ = self.send_routine(kind, &body);
    }

    fn send_routine(&mut self, kind: u16, payload: &[u8]) -> bool {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        self.send(kind, 0, seq, payload)
    }

    fn send_rt(&mut self, kind: u16, payload: &[u8]) -> bool {
        let seq = self.rt_seq;
        self.rt_seq = self.rt_seq.wrapping_add(1);
        self.send(kind, REALTIME, seq, payload)
    }

    fn send(&mut self, kind: u16, flags: u16, seq: u32, payload: &[u8]) -> bool {
        self.udp.send(&frame(kind, flags, seq, payload)).is_ok()
    }
}

fn sha256_concat(salt: &[u8], password: &[u8]) -> [u8; 32] {
    let mut material = Vec::with_capacity(salt.len() + password.len());
    material.extend_from_slice(salt);
    material.extend_from_slice(password);
    Sha256::digest(material).into()
}

fn frame(kind: u16, flags: u16, seq: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(18 + payload.len());
    out.extend_from_slice(b"REWIND01");
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

struct Frame {
    kind: u16,
    payload: Vec<u8>,
}

fn parse_frame(buf: &[u8]) -> Option<Frame> {
    if buf.len() < 18 || &buf[..8] != b"REWIND01" {
        return None;
    }
    let kind = u16::from_le_bytes([buf[8], buf[9]]);
    let len = u16::from_le_bytes([buf[16], buf[17]]) as usize;
    if buf.len() < 18 + len {
        return None;
    }
    Some(Frame {
        kind,
        payload: buf[18..18 + len].to_vec(),
    })
}

pub fn redirect_target(payload: &[u8]) -> Option<SocketAddr> {
    if payload.len() < 8 {
        return None;
    }
    let family = u16::from_le_bytes([payload[0], payload[1]]);
    if family != 2 {
        return None;
    }
    let mut port = u16::from_le_bytes([payload[2], payload[3]]);
    if port == 0 {
        port = 54006;
    }
    let ip = Ipv4Addr::new(payload[4], payload[5], payload[6], payload[7]);
    if !routable(IpAddr::V4(ip)) {
        return None;
    }
    Some(SocketAddr::new(IpAddr::V4(ip), port))
}

fn rx_subscription(station: u32, dst: u32, private_call: bool) -> (u32, u32) {
    if private_call {
        (PRIVATE_VOICE, station)
    } else {
        (GROUP_VOICE, dst)
    }
}

fn super_header(src: u32, dst: u32, callsign: &str, private_call: bool) -> [u8; 32] {
    let mut header = [0; 32];
    let session_type = if private_call {
        PRIVATE_VOICE
    } else {
        GROUP_VOICE
    };
    header[..4].copy_from_slice(&session_type.to_le_bytes());
    header[4..8].copy_from_slice(&src.to_le_bytes());
    header[8..12].copy_from_slice(&dst.to_le_bytes());
    for (slot, byte) in header[12..22]
        .iter_mut()
        .zip(callsign.bytes().filter(u8::is_ascii_graphic))
    {
        *slot = byte;
    }
    header
}

fn read_voice_lc(payload: &[u8]) -> Option<(u32, u32, bool)> {
    let lc = payload.get(..9)?;
    let private_call = match lc[0] & 0x3f {
        0 => false,
        3 => true,
        _ => return None,
    };
    let dst = u32::from_be_bytes([0, lc[3], lc[4], lc[5]]);
    let src = u32::from_be_bytes([0, lc[6], lc[7], lc[8]]);
    (src != 0 && dst != 0).then_some((src, dst, private_call))
}

fn voice_lc(dst: u32, src: u32, private_call: bool) -> [u8; 12] {
    let mut lc = [0u8; 12];
    lc[0] = if private_call { 3 } else { 0 };
    put24(&mut lc[3..6], dst);
    put24(&mut lc[6..9], src);
    lc
}

fn put24(dest: &mut [u8], value: u32) {
    dest[0] = (value >> 16) as u8;
    dest[1] = (value >> 8) as u8;
    dest[2] = value as u8;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use tungstenite::protocol::Role;

    #[test]
    fn auth_packet_is_sha256_of_salt_then_password() {
        let salt = b"salt";
        let hash = sha256_concat(salt, b"secret");
        let packet = frame(AUTH, 0, 7, &hash);
        assert_eq!(&packet[..8], b"REWIND01");
        assert_eq!(u16::from_le_bytes([packet[8], packet[9]]), AUTH);
        assert_eq!(&packet[18..], &hash);
        let mut expect = Vec::new();
        expect.extend_from_slice(salt);
        expect.extend_from_slice(b"secret");
        assert_eq!(hash.as_slice(), Sha256::digest(expect).as_slice());
    }

    #[test]
    fn group_subscription_is_type_7() {
        let mut body = Vec::new();
        body.extend_from_slice(&GROUP_VOICE.to_le_bytes());
        body.extend_from_slice(&222u32.to_le_bytes());
        let packet = frame(SUBSCRIBE, 0, 3, &body);
        assert_eq!(u16::from_le_bytes([packet[8], packet[9]]), 0x0901);
        assert_eq!(u32::from_le_bytes(packet[18..22].try_into().unwrap()), 7);
        assert_eq!(u32::from_le_bytes(packet[22..26].try_into().unwrap()), 222);
    }

    #[test]
    fn voice_header_carries_the_talkgroup() {
        let lc = voice_lc(222, 2_221_234, false);
        assert_eq!(lc.len(), 12);
        assert_eq!(u32::from_be_bytes([0, lc[3], lc[4], lc[5]]), 222);
        assert_eq!(u32::from_be_bytes([0, lc[6], lc[7], lc[8]]), 2_221_234);
        let packet = frame(VOICE_HEADER, REALTIME, 1, &lc);
        assert_eq!(u16::from_le_bytes([packet[10], packet[11]]), REALTIME);
        assert_eq!(read_voice_lc(&lc), Some((2_221_234, 222, false)));
        assert_eq!(
            read_voice_lc(&voice_lc(2_221_234, 9990, true)),
            Some((9990, 2_221_234, true))
        );
    }

    #[test]
    fn super_header_identifies_the_group_call() {
        let header = super_header(2_220_001, 222, "IU1TEST", false);
        assert_eq!(&header[..4], &7u32.to_le_bytes());
        assert_eq!(&header[4..8], &2_220_001u32.to_le_bytes());
        assert_eq!(&header[8..12], &222u32.to_le_bytes());
        assert_eq!(&header[12..22], b"IU1TEST\0\0\0");
        assert_eq!(&header[22..], &[0; 10]);
    }

    #[test]
    fn parrot_transmits_to_9990_and_subscribes_to_own_private_address() {
        let station = 2_220_001;
        let subscription = rx_subscription(station, 9990, true);
        assert_eq!(subscription, (5, station));
        let header = super_header(station, 9990, "IU1TEST", true);
        assert_eq!(&header[..4], &5u32.to_le_bytes());
        assert_eq!(&header[8..12], &9990u32.to_le_bytes());
        assert_eq!(voice_lc(9990, station, true)[0], 3);
    }

    #[test]
    fn forwards_audio_that_arrives_without_a_caller_header() {
        check_rx(false);
        check_rx(true);
    }

    fn check_rx(browser_ambe: bool) {
        let master = UdpSocket::bind("127.0.0.1:0").unwrap();
        let open = Open {
            browser_ambe,
            host: "127.0.0.1".into(),
            port: master.local_addr().unwrap().port(),
            dmr_id: 2_220_001,
            callsign: "IU1TEST".into(),
            password: "test".into(),
            dst: 93,
            private_call: false,
        };
        let mut link = Link::connect_peer(&open, master.local_addr().unwrap()).unwrap();
        link.phase = Phase::Online;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut client = WebSocket::from_raw_socket(client, Role::Client, None);
        let mut server =
            WebSocket::from_raw_socket(listener.accept().unwrap().0, Role::Server, None);
        let vocoder = Vocoder::load().unwrap();
        let tone = std::array::from_fn(|i| {
            (9000.0 * (std::f64::consts::TAU * i as f64 / 10.0).sin()) as i16
        });
        let mut audio = Vec::new();
        for _ in 0..3 {
            audio.extend(vocoder.encode(&tone).unwrap());
        }
        vocoder.reset();

        link.on_audio(&audio, &vocoder, &mut server);
        let Message::Text(rx) = client.read().expect("RX indicator") else {
            panic!("expected RX indicator");
        };
        let rx: serde_json::Value = serde_json::from_str(&rx).unwrap();
        assert_eq!(rx["src"], 0);
        assert_eq!(rx["dst"], 93);
        let Message::Binary(payload) = client.read().expect("audio") else {
            panic!("expected audio");
        };
        if browser_ambe {
            assert_eq!(payload, audio);
        } else {
            assert_eq!(payload.len(), 960);
            assert!(payload.iter().any(|&byte| byte != 0));
        }
    }

    #[test]
    fn ptt_release_sends_queued_audio_before_the_terminator() {
        check_ptt_release(false);
        check_ptt_release(true);
    }

    fn check_ptt_release(browser_ambe: bool) {
        let master = UdpSocket::bind("127.0.0.1:0").unwrap();
        master
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let addr = master.local_addr().unwrap();
        let open = Open {
            browser_ambe,
            host: addr.ip().to_string(),
            port: addr.port(),
            dmr_id: 2_220_001,
            callsign: "IU1TEST".into(),
            password: "test".into(),
            dst: 93,
            private_call: false,
        };
        let mut link = Link::connect_peer(&open, addr).unwrap();
        link.phase = Phase::Online;
        link.set_ptt(true);
        let mut bytes = [0; 256];
        let n = master.recv(&mut bytes).unwrap();
        assert_eq!(parse_frame(&bytes[..n]).unwrap().kind, KEEPALIVE);
        let vocoder = Vocoder::load().unwrap();
        if browser_ambe {
            for value in 1..=4 {
                link.push_pcm(&[value; 9]);
            }
        } else {
            link.push_pcm(&[1; 1280]);
        }
        link.last_voice = Instant::now() - PACE;
        link.pace(&vocoder);
        master.set_nonblocking(true).unwrap();
        assert_eq!(
            master.recv(&mut bytes).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        master.set_nonblocking(false).unwrap();
        link.set_ptt(false);
        link.pace(&vocoder);
        for kind in [SUPER, VOICE_HEADER, VOICE_HEADER] {
            let n = master.recv(&mut bytes).unwrap();
            assert_eq!(parse_frame(&bytes[..n]).unwrap().kind, kind);
        }
        link.last_voice = Instant::now() - PACE * 3;
        link.pace(&vocoder);
        let n = master.recv(&mut bytes).unwrap();
        let frame = parse_frame(&bytes[..n]).unwrap();
        assert_eq!(frame.kind, AUDIO);
        if browser_ambe {
            assert_eq!(frame.payload, [[1; 9], [2; 9], [3; 9]].concat());
        }
        link.pace(&vocoder);
        master.set_nonblocking(true).unwrap();
        assert_eq!(
            master.recv(&mut bytes).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        master.set_nonblocking(false).unwrap();
        for kind in [AUDIO, VOICE_END] {
            link.last_voice = Instant::now() - PACE;
            link.pace(&vocoder);
            let n = master.recv(&mut bytes).unwrap();
            let frame = parse_frame(&bytes[..n]).unwrap();
            assert_eq!(frame.kind, kind);
            if browser_ambe && kind == AUDIO {
                assert_eq!(&frame.payload[..9], &[4; 9]);
            }
        }
        assert!(!link.keyed);
    }

    #[test]
    fn redirect_ignores_private_addresses() {
        let private_ip = [2, 0, 0, 0, 10, 1, 1, 1];
        assert!(redirect_target(&private_ip).is_none());
        let public_ip = [2, 0, 0, 0, 44, 135, 169, 1];
        let peer = redirect_target(&public_ip).unwrap();
        assert_eq!(peer, "44.135.169.1:54006".parse().unwrap());
    }
}
