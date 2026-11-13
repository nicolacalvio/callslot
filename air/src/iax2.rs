// SPDX-License-Identifier: GPL-2.0-or-later
//! Outbound IAX2 client for a single operator-configured AllStarLink node.
//!
//! Wire behavior follows RFC 5456, Asterisk's IAX2 Security specification
//! (CALLTOKEN), and DroidStar's AllStar client (radio key/unkey and DTMF).
//! The implementation uses the wire formats, without importing upstream code.

use crate::session::{routable, send_json, send_status};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const SAMPLES: usize = 160;
const FRAME_PERIOD: Duration = Duration::from_millis(20);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10);
const KEEPALIVE: Duration = Duration::from_secs(5);
const LINK_TIMEOUT: Duration = Duration::from_secs(20);
const RX_TIMEOUT: Duration = Duration::from_millis(600);
const RETRY: Duration = Duration::from_millis(200);
const MAX_RETRIES: u8 = 4;
const WINDOW: usize = 32; // Below half the 8-bit sequence space.
const DTMF_PERIOD: Duration = Duration::from_millis(100);
const MAX_DIGITS: usize = 32;

const DTMF: u8 = 1;
const VOICE: u8 = 2;
const CONTROL: u8 = 4;
const IAX: u8 = 6;

const NEW: u32 = 1;
const PING: u32 = 2;
const PONG: u32 = 3;
const ACK: u32 = 4;
const HANGUP: u32 = 5;
const REJECT: u32 = 6;
const ACCEPT: u32 = 7;
const AUTHREQ: u32 = 8;
const AUTHREP: u32 = 9;
const INVAL: u32 = 10;
const LAGRQ: u32 = 11;
const LAGRP: u32 = 12;
const VNAK: u32 = 18;
const TXREQ: u32 = 22;
const TXCNT: u32 = 23;
const TXACC: u32 = 24;
const TXREJ: u32 = 27;
const CALLTOKEN: u32 = 40;

const CONTROL_HANGUP: u32 = 1;
const ANSWER: u32 = 4;
const RADIO_KEY: u32 = 12;
const RADIO_UNKEY: u32 = 13;
const ULAW: u32 = 4;

const IE_CALLED_NUMBER: u8 = 1;
const IE_CALLING_NUMBER: u8 = 2;
const IE_CALLING_NAME: u8 = 4;
const IE_CALLED_CONTEXT: u8 = 5;
const IE_USERNAME: u8 = 6;
const IE_CAPABILITY: u8 = 8;
const IE_FORMAT: u8 = 9;
const IE_VERSION: u8 = 11;
const IE_AUTHMETHODS: u8 = 14;
const IE_CHALLENGE: u8 = 15;
const IE_MD5_RESULT: u8 = 16;
const IE_CALLTOKEN: u8 = 54;
const AUTH_MD5: u16 = 2;

fn normalized_host(host: &str) -> Option<String> {
    let host = host.trim();
    let literal = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(ip) = literal.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    if !host.contains('.')
        || host.len() > 253
        || !host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

fn allowed_target(allow: &str, host: &str, port: u16, node: u32) -> bool {
    let Some((endpoint, called)) = allow.trim().split_once('/') else {
        return false;
    };
    let Some((configured_host, configured_port)) = endpoint.rsplit_once(':') else {
        return false;
    };
    let Some(host) = normalized_host(host) else {
        return false;
    };
    port != 0
        && node != 0
        && configured_port.parse() == Ok(port)
        && called.parse() == Ok(node)
        && normalized_host(configured_host).as_deref() == Some(host.as_str())
}

fn public_destination(host: &str, port: u16) -> Option<SocketAddr> {
    let host = normalized_host(host)?;
    let public_ip = |ip: IpAddr| match ip {
        IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            // Exclude local/translation space, 6to4 and special-use assignments.
            (first & 0xe000) == 0x2000
                && !matches!(first, 0x2002 | 0x3fff)
                && !(first == 0x2001 && (second < 0x0200 || second == 0x0db8))
        }
        IpAddr::V4(ipv4) => {
            let [a, b, c, _] = ipv4.octets();
            routable(ip) && !matches!([a, b, c], [192, 0, 0] | [192, 88, 99])
        }
    };
    if let Ok(ip) = host.parse::<IpAddr>() {
        let ip = ip.to_canonical();
        return public_ip(ip).then(|| SocketAddr::new(ip, port));
    }
    // Resolve the exact hostname and keep the chosen numeric address for the call.
    let fqdn = format!("{host}.");
    (fqdn.as_str(), port)
        .to_socket_addrs()
        .ok()?
        .map(|addr| SocketAddr::new(addr.ip().to_canonical(), addr.port()))
        .find(|addr| public_ip(addr.ip()))
}

#[derive(Clone, Copy)]
struct Header {
    src: u16,
    dst: u16,
    timestamp: u32,
    outgoing: u8,
    incoming: u8,
    kind: u8,
    subclass: u32,
}

impl Header {
    fn encode(self, payload: &[u8]) -> Vec<u8> {
        let mut packet = Vec::with_capacity(12 + payload.len());
        packet.extend_from_slice(&(0x8000 | self.src).to_be_bytes());
        packet.extend_from_slice(&self.dst.to_be_bytes());
        packet.extend_from_slice(&self.timestamp.to_be_bytes());
        packet.extend([self.outgoing, self.incoming, self.kind]);
        packet.push(if self.subclass < 128 {
            self.subclass as u8
        } else {
            0x80 | self.subclass.trailing_zeros() as u8
        });
        packet.extend_from_slice(payload);
        packet
    }
}

enum Frame<'a> {
    Full(Header, &'a [u8]),
    Mini {
        src: u16,
        timestamp: u16,
        payload: &'a [u8],
    },
}

impl<'a> Frame<'a> {
    fn parse(packet: &'a [u8]) -> Option<Self> {
        let src = u16::from_be_bytes(packet.get(..2)?.try_into().ok()?);
        if src == 0 {
            // Meta/trunk frame.
            return None;
        }
        let dst_or_timestamp = u16::from_be_bytes(packet.get(2..4)?.try_into().ok()?);
        if src & 0x8000 == 0 {
            return Some(Self::Mini {
                src,
                timestamp: dst_or_timestamp,
                payload: &packet[4..],
            });
        }
        let header = packet.get(..12)?;
        let subclass = match header[11] {
            n @ 0..=127 => u32::from(n),
            n @ 128..=159 => 1 << (n & 0x7f),
            _ => return None,
        };
        Some(Self::Full(
            Header {
                src: src & 0x7fff,
                dst: dst_or_timestamp & 0x7fff,
                timestamp: u32::from_be_bytes(header[4..8].try_into().ok()?),
                outgoing: header[8],
                incoming: header[9],
                kind: header[10],
                subclass,
            },
            &packet[12..],
        ))
    }
}

struct Ies<'a>([Option<&'a [u8]>; 256]);

impl<'a> Ies<'a> {
    fn parse(mut payload: &'a [u8]) -> Option<Self> {
        let mut ies = Self([None; 256]);
        while let [kind, len, rest @ ..] = payload {
            let (value, next) = rest.split_at_checked(usize::from(*len))?;
            if ies.0[usize::from(*kind)].replace(value).is_some() {
                return None;
            }
            payload = next;
        }
        payload.is_empty().then_some(ies)
    }

    fn get(&self, kind: u8) -> Option<&'a [u8]> {
        self.0[usize::from(kind)]
    }
}

fn append_ie(payload: &mut Vec<u8>, kind: u8, value: &[u8]) {
    payload.extend([kind, u8::try_from(value.len()).expect("bounded IAX2 IE")]);
    payload.extend_from_slice(value);
}

fn encode_ulaw(pcm: i16) -> u8 {
    // G.711 takes a signed 14-bit input. Bias by 33 and compress by segment.
    let sample = i32::from(pcm) >> 2;
    let magnitude = (sample.abs() + 33).min(8191);
    let segment = (31 - magnitude.leading_zeros() - 5) as u8;
    let quantized = ((magnitude >> (segment + 1)) & 15) as u8;
    let sign = if sample < 0 { 0x80 } else { 0 };
    !(sign | (segment << 4) | quantized)
}

fn decode_ulaw(code: u8) -> i16 {
    let code = !code;
    let biased = ((i16::from(code & 15) << 3) + 132) << ((code >> 4) & 7);
    if code & 0x80 == 0 {
        biased - 132
    } else {
        132 - biased
    }
}

// RFC 1321, used exclusively for the IAX2 legacy challenge response.
fn md5_result(challenge: &[u8], secret: &[u8]) -> [u8; 32] {
    const SHIFTS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    // floor(2^32 * abs(sin(i + 1))) for rounds i = 0..64.
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let len = challenge.len() + secret.len();
    let mut data = Vec::with_capacity((len + 9).div_ceil(64) * 64);
    data.extend_from_slice(challenge);
    data.extend_from_slice(secret);
    data.push(0x80);
    data.resize((len + 9).div_ceil(64) * 64 - 8, 0);
    data.extend_from_slice(&(len as u64 * 8).to_le_bytes());

    let mut state = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    for block in data.chunks_exact(64) {
        let words: [u32; 16] = std::array::from_fn(|i| {
            u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().unwrap())
        });
        let [mut a, mut b, mut c, mut d] = state;
        for (i, constant) in K.into_iter().enumerate() {
            let round = i / 16;
            let (f, g) = match round {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a
                .wrapping_add(f)
                .wrapping_add(constant)
                .wrapping_add(words[g]);
            [a, b, c, d] = [
                d,
                b.wrapping_add(sum.rotate_left(SHIFTS[round][i % 4])),
                b,
                c,
            ];
        }
        for (word, add) in state.iter_mut().zip([a, b, c, d]) {
            *word = word.wrapping_add(add);
        }
    }
    let mut hex = [0; 32];
    let digits = b"0123456789abcdef";
    for (i, byte) in state.into_iter().flat_map(u32::to_le_bytes).enumerate() {
        hex[i * 2] = digits[usize::from(byte >> 4)];
        hex[i * 2 + 1] = digits[usize::from(byte & 15)];
    }
    hex
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Phase {
    Calling,
    Authenticating,
    Accepted,
    Online,
    Closed,
}

struct Pending {
    packet: Vec<u8>,
    due: Instant,
    retries: u8,
}

pub struct Link {
    udp: UdpSocket,
    phase: Phase,
    local: u16,
    remote: Option<u16>,
    outgoing: u8,
    incoming: u8,
    pending: VecDeque<Pending>,
    token_used: bool,
    secret: Option<String>,
    started: Instant,
    last_reply: Instant,
    last_ping: Instant,
    node: u32,
    want_key: bool,
    keyed: bool,
    tx_audio: VecDeque<i16>,
    tx_due: Instant,
    tx_voice_timestamp: Option<u32>,
    digits: VecDeque<u8>,
    dtmf_due: Instant,
    rx_codec: Option<u32>,
    rx_timestamp: Option<(u16, Instant)>,
    rx_buffer: VecDeque<i16>,
    last_audio: Option<Instant>,
    remote_key: Option<bool>,
}

impl Link {
    /// `CALLSLOT_IAX2_ALLOW` is one exact host:port/node (bracket IPv6 literals).
    /// The node's IAX account uses `CALLSLOT_IAX2_USERNAME`, `CALLSLOT_IAX2_SECRET`,
    /// and optionally `CALLSLOT_IAX2_CONTEXT`. These credentials are read
    /// directly from the bridge process environment.
    pub fn connect(host: &str, port: u16, callsign: &str, node: u32) -> Result<Self, &'static str> {
        let allow = std::env::var("CALLSLOT_IAX2_ALLOW").map_err(|_| "master")?;
        if !allowed_target(&allow, host, port, node) {
            return Err("master");
        }
        let callsign = callsign.trim().to_ascii_uppercase();
        if callsign.is_empty()
            || callsign.len() > 16
            || !callsign
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-/".contains(&b))
        {
            return Err("address");
        }
        let username = std::env::var("CALLSLOT_IAX2_USERNAME").map_err(|_| "rejected")?;
        let secret = std::env::var("CALLSLOT_IAX2_SECRET").map_err(|_| "rejected")?;
        let context = match std::env::var("CALLSLOT_IAX2_CONTEXT") {
            Ok(value) => value,
            Err(std::env::VarError::NotPresent) => String::new(),
            Err(_) => return Err("rejected"),
        };
        if username.is_empty()
            || username.len() > 255
            || secret.is_empty()
            || secret.len() > 1024
            || context.len() > 255
            || [&username, &secret, &context]
                .iter()
                .any(|s| s.contains('\0'))
        {
            return Err("rejected");
        }
        let peer = public_destination(host, port).ok_or("network")?;
        let udp = UdpSocket::bind(if peer.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })
        .map_err(|_| "network")?;
        udp.connect(peer).map_err(|_| "network")?;
        udp.set_nonblocking(true).map_err(|_| "network")?;
        // Each call uses a separate connected UDP socket and an ephemeral port.
        let local = udp.local_addr().map_err(|_| "network")?.port() % 32766 + 2;
        Self::start(
            udp,
            local,
            callsign.as_bytes(),
            node,
            username.as_bytes(),
            secret,
            context.as_bytes(),
        )
        .map_err(|_| "network")
    }

    fn start(
        udp: UdpSocket,
        local: u16,
        callsign: &[u8],
        node: u32,
        username: &[u8],
        secret: String,
        context: &[u8],
    ) -> io::Result<Self> {
        let now = Instant::now();
        let mut link = Self {
            udp,
            phase: Phase::Calling,
            local,
            remote: None,
            outgoing: 0,
            incoming: 0,
            pending: VecDeque::new(),
            token_used: false,
            secret: Some(secret),
            started: now,
            last_reply: now,
            last_ping: now,
            node,
            want_key: false,
            keyed: false,
            tx_audio: VecDeque::new(),
            tx_due: now,
            tx_voice_timestamp: None,
            digits: VecDeque::new(),
            dtmf_due: now,
            rx_codec: None,
            rx_timestamp: None,
            rx_buffer: VecDeque::new(),
            last_audio: None,
            remote_key: None,
        };
        let mut ies = Vec::new();
        append_ie(&mut ies, IE_VERSION, &2u16.to_be_bytes());
        append_ie(&mut ies, IE_CALLED_NUMBER, node.to_string().as_bytes());
        append_ie(&mut ies, IE_CALLING_NUMBER, callsign);
        append_ie(&mut ies, IE_CALLING_NAME, callsign);
        if !context.is_empty() {
            append_ie(&mut ies, IE_CALLED_CONTEXT, context);
        }
        append_ie(&mut ies, IE_USERNAME, username);
        append_ie(&mut ies, IE_FORMAT, &ULAW.to_be_bytes());
        append_ie(&mut ies, IE_CAPABILITY, &ULAW.to_be_bytes());
        append_ie(&mut ies, IE_CALLTOKEN, &[]);
        link.reliable(IAX, NEW, 0, &ies, now)?;
        Ok(link)
    }

    pub fn is_online(&self) -> bool {
        self.phase == Phase::Online
    }

    pub fn is_transmitting(&self) -> bool {
        self.want_key || self.keyed
    }

    pub fn on_text(&mut self, text: &str) {
        if !self.is_online() {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return;
        };
        match value["op"].as_str() {
            Some("ptt") => {
                if let Some(down) = value["down"].as_bool() {
                    self.want_key = down;
                    if !down {
                        self.tx_audio.clear();
                    }
                }
            }
            Some("dtmf") => {
                if let Some(digits) = value["digits"].as_str().filter(|s| {
                    !s.is_empty()
                        && s.len() <= MAX_DIGITS - self.digits.len()
                        && s.bytes().all(|b| b"0123456789*#ABCDabcd".contains(&b))
                }) {
                    self.digits
                        .extend(digits.bytes().map(|b| b.to_ascii_uppercase()));
                }
            }
            _ => {}
        }
    }

    pub fn push_pcm(&mut self, bytes: &[u8]) {
        if self.is_online() && self.want_key && bytes.len() == SAMPLES * 2 {
            if self.tx_audio.len() == SAMPLES * 5 {
                self.tx_audio.drain(..SAMPLES);
            }
            self.tx_audio.extend(
                bytes
                    .chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]])),
            );
        }
    }

    pub fn poll(&mut self, socket: &mut WebSocket<TcpStream>) -> Option<&'static str> {
        let result = self.poll_udp(socket);
        if let Err(reason) = result {
            self.end_rx(socket);
            self.phase = Phase::Closed;
            self.want_key = false;
            self.keyed = false;
            return Some(reason);
        }
        None
    }

    fn poll_udp(&mut self, socket: &mut WebSocket<TcpStream>) -> Result<(), &'static str> {
        let now = Instant::now();
        let mut packet = [0u8; 65_535];
        for _ in 0..32 {
            match self.udp.recv(&mut packet) {
                Ok(size) => self.receive(&packet[..size], now, socket)?,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Err("network"),
            }
        }
        if self.phase == Phase::Closed {
            return Err("closed");
        }
        let expired = if self.is_online() {
            "closed"
        } else {
            "timeout"
        };
        if (!self.is_online() && now.duration_since(self.started) >= LOGIN_TIMEOUT)
            || now.duration_since(self.last_reply) >= LINK_TIMEOUT
        {
            return Err(expired);
        }
        if self
            .pending
            .front()
            .is_some_and(|p| now >= p.due && p.retries >= MAX_RETRIES)
        {
            return Err(expired);
        }
        self.retransmit(now, false).map_err(|_| "network")?;
        if self.is_online() {
            if now.duration_since(self.last_ping) >= KEEPALIVE {
                self.send(IAX, PING, &[], now)?;
                self.last_ping = now;
            }
            if self
                .last_audio
                .is_some_and(|last| now.duration_since(last) >= RX_TIMEOUT)
            {
                self.end_rx(socket);
            }
            self.transmit(now, socket)?;
        }
        Ok(())
    }

    fn header(&self, kind: u8, subclass: u32, timestamp: u32) -> Header {
        Header {
            src: self.local,
            dst: self.remote.unwrap_or_default(),
            timestamp,
            outgoing: self.outgoing,
            incoming: self.incoming,
            kind,
            subclass,
        }
    }

    fn timestamp(&self, now: Instant) -> u32 {
        now.duration_since(self.started).as_millis() as u32
    }

    fn reliable(
        &mut self,
        kind: u8,
        subclass: u32,
        timestamp: u32,
        payload: &[u8],
        now: Instant,
    ) -> io::Result<()> {
        if self.pending.len() >= WINDOW {
            return Err(io::Error::other("IAX2 send window exhausted"));
        }
        let packet = self.header(kind, subclass, timestamp).encode(payload);
        self.udp.send(&packet)?;
        self.pending.push_back(Pending {
            packet,
            due: now + RETRY,
            retries: 0,
        });
        self.outgoing = self.outgoing.wrapping_add(1);
        Ok(())
    }

    fn send(
        &mut self,
        kind: u8,
        subclass: u32,
        payload: &[u8],
        now: Instant,
    ) -> Result<(), &'static str> {
        self.reliable(kind, subclass, self.timestamp(now), payload, now)
            .map_err(|_| "network")
    }

    fn reply(&self, subclass: u32, timestamp: u32, sequence: u8) -> Result<(), &'static str> {
        let mut header = self.header(IAX, subclass, timestamp);
        header.outgoing = sequence;
        self.udp
            .send(&header.encode(&[]))
            .map(|_| ())
            .map_err(|_| "network")
    }

    fn acknowledge(&mut self, incoming: u8) {
        if let Some(first) = self.pending.front() {
            let acknowledged = usize::from(incoming.wrapping_sub(first.packet[8]));
            if acknowledged <= self.pending.len() {
                self.pending.drain(..acknowledged);
            }
        }
    }

    fn retransmit(&mut self, now: Instant, immediate: bool) -> io::Result<()> {
        for pending in &mut self.pending {
            if (immediate || now >= pending.due) && pending.retries < MAX_RETRIES {
                pending.packet[2] |= 0x80;
                pending.packet[9] = self.incoming;
                self.udp.send(&pending.packet)?;
                pending.retries += 1;
                pending.due = now + RETRY * (1 << pending.retries);
            }
        }
        Ok(())
    }

    fn calltoken(
        &mut self,
        header: Header,
        payload: &[u8],
        now: Instant,
    ) -> Result<(), &'static str> {
        // The CALLTOKEN spec uses call number 0. Asterisk uses reserved call number 1.
        if self.phase != Phase::Calling
            || self.remote.is_some()
            || self.token_used
            || !matches!(header.src, 0 | 1)
            || header.dst != self.local
        {
            return Ok(());
        }
        let Some(token) = Ies::parse(payload)
            .and_then(|ies| ies.get(IE_CALLTOKEN))
            .filter(|t| !t.is_empty())
        else {
            return Ok(());
        };
        if let Some(new) = self.pending.front_mut() {
            new.packet.truncate(new.packet.len() - 2); // Replace the empty final CALLTOKEN IE.
            append_ie(&mut new.packet, IE_CALLTOKEN, token);
            new.packet[2] &= 0x7f;
            self.udp.send(&new.packet).map_err(|_| "network")?;
            new.due = now + RETRY;
            new.retries = 0;
            self.token_used = true;
        }
        Ok(())
    }

    fn receive(
        &mut self,
        packet: &[u8],
        now: Instant,
        socket: &mut WebSocket<TcpStream>,
    ) -> Result<(), &'static str> {
        let Some(frame) = Frame::parse(packet) else {
            return Ok(());
        };
        let (header, payload) = match frame {
            Frame::Full(header, payload) => (header, payload),
            Frame::Mini {
                src,
                timestamp,
                payload,
            } => {
                if self.is_online() && self.remote == Some(src) {
                    if self.rx_codec == Some(ULAW) {
                        self.audio(timestamp, payload, now, socket);
                    } else if self.rx_codec.is_none() {
                        self.reply(VNAK, self.timestamp(now), self.incoming)?;
                    }
                }
                return Ok(());
            }
        };
        let signal = (header.kind, header.subclass);
        if signal == (IAX, CALLTOKEN) {
            return self.calltoken(header, payload, now);
        }
        if header.dst != self.local
            || header.src == 0
            || self.remote.is_some_and(|remote| header.src != remote)
            || payload.len() > 2048
        {
            return Ok(());
        }
        if self.remote.is_none() {
            if header.outgoing != 0
                || !matches!(signal, (IAX, AUTHREQ | ACCEPT | REJECT | HANGUP | INVAL))
            {
                return Ok(());
            }
            self.remote = Some(header.src);
        }
        self.last_reply = now;
        self.acknowledge(header.incoming);
        match signal {
            (IAX, ACK | TXCNT | TXACC) => return Ok(()),
            (IAX, INVAL) => {
                return Err(if self.is_online() {
                    "closed"
                } else {
                    "rejected"
                })
            }
            (IAX, VNAK) => return self.retransmit(now, true).map_err(|_| "network"),
            _ => {}
        }
        match header.outgoing.wrapping_sub(self.incoming) {
            0 => self.incoming = self.incoming.wrapping_add(1),
            1..=127 => return self.reply(VNAK, self.timestamp(now), self.incoming),
            _ => return self.reply(ACK, header.timestamp, header.incoming),
        }
        self.reply(ACK, header.timestamp, header.incoming)?;
        match signal {
            (IAX, AUTHREQ) if self.phase == Phase::Calling => self.authenticate(payload, now)?,
            (IAX, ACCEPT) if matches!(self.phase, Phase::Calling | Phase::Authenticating) => {
                let format = Ies::parse(payload).and_then(|ies| ies.get(IE_FORMAT));
                if format != Some(ULAW.to_be_bytes().as_slice()) {
                    self.send(IAX, HANGUP, &[], now)?;
                    return Err("rejected");
                }
                self.secret = None;
                self.phase = Phase::Accepted;
            }
            (CONTROL, ANSWER) if self.phase == Phase::Accepted => {
                self.phase = Phase::Online;
                send_status(socket, "online", "");
            }
            (IAX, REJECT) => return Err("rejected"),
            (IAX, HANGUP) | (CONTROL, CONTROL_HANGUP) => return Err("closed"),
            (IAX, PING | LAGRQ) => {
                let response = if header.subclass == PING { PONG } else { LAGRP };
                self.reliable(IAX, response, header.timestamp, &[], now)
                    .map_err(|_| "network")?;
            }
            (IAX, TXREQ) => self.send(IAX, TXREJ, &[], now)?,
            (CONTROL, RADIO_KEY | RADIO_UNKEY) if self.is_online() => {
                let active = header.subclass == RADIO_KEY;
                self.remote_key = Some(active);
                if !active {
                    self.end_rx(socket);
                }
            }
            (VOICE, format) if self.is_online() => {
                self.rx_codec = Some(format);
                self.rx_timestamp = None; // Reliable full voice frame resynchronizes Mini timestamps.
                if format == ULAW {
                    self.audio(header.timestamp as u16, payload, now, socket);
                } else {
                    self.end_rx(socket);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn authenticate(&mut self, payload: &[u8], now: Instant) -> Result<(), &'static str> {
        let ies = Ies::parse(payload).ok_or("rejected")?;
        let methods = ies
            .get(IE_AUTHMETHODS)
            .and_then(|b| b.try_into().ok())
            .map(u16::from_be_bytes)
            .ok_or("rejected")?;
        let challenge = ies
            .get(IE_CHALLENGE)
            .filter(|c| !c.is_empty())
            .ok_or("rejected")?;
        if methods & AUTH_MD5 == 0 {
            self.send(IAX, HANGUP, &[], now)?;
            return Err("rejected");
        }
        let secret = self.secret.take().ok_or("rejected")?;
        let mut response = Vec::new();
        append_ie(
            &mut response,
            IE_MD5_RESULT,
            &md5_result(challenge, secret.as_bytes()),
        );
        self.send(IAX, AUTHREP, &response, now)?;
        self.phase = Phase::Authenticating;
        Ok(())
    }

    fn audio(
        &mut self,
        timestamp: u16,
        payload: &[u8],
        now: Instant,
        socket: &mut WebSocket<TcpStream>,
    ) {
        if payload.is_empty() || payload.len() > SAMPLES * 6 {
            return;
        }
        if self.rx_timestamp.is_some_and(|(last, arrived)| {
            now.duration_since(arrived) < Duration::from_secs(32)
                && matches!(timestamp.wrapping_sub(last), 0 | 32768..=65535)
        }) {
            return;
        }
        self.rx_timestamp = Some((timestamp, now));
        self.last_reply = now;
        if self.is_transmitting() || self.remote_key == Some(false) {
            return;
        }
        self.rx_buffer
            .extend(payload.iter().copied().map(decode_ulaw));
        if self.last_audio.replace(now).is_none() {
            send_json(
                socket,
                &json!({"op":"rx","active":true,"src":self.node,"dst":self.node}),
            );
        }
        while self.rx_buffer.len() >= SAMPLES {
            let pcm = self
                .rx_buffer
                .drain(..SAMPLES)
                .flat_map(i16::to_le_bytes)
                .collect();
            let _ = socket.send(Message::Binary(pcm));
        }
    }

    fn end_rx(&mut self, socket: &mut WebSocket<TcpStream>) {
        self.rx_buffer.clear();
        if self.last_audio.take().is_some() {
            send_json(socket, &json!({"op":"rx","active":false}));
        }
    }

    fn transmit(
        &mut self,
        now: Instant,
        socket: &mut WebSocket<TcpStream>,
    ) -> Result<(), &'static str> {
        if self.keyed != self.want_key {
            let signal = if self.want_key {
                RADIO_KEY
            } else {
                RADIO_UNKEY
            };
            self.send(CONTROL, signal, &[], now)?;
            self.keyed = self.want_key;
            self.tx_voice_timestamp = None;
            self.tx_due = now;
            if self.keyed {
                self.end_rx(socket);
            }
        }
        if now >= self.dtmf_due {
            if let Some(digit) = self.digits.pop_front() {
                self.send(DTMF, u32::from(digit), &[], now)?;
                self.dtmf_due = now + DTMF_PERIOD;
            }
        }
        if self.keyed && now >= self.tx_due && self.tx_audio.len() >= SAMPLES {
            let payload: Vec<_> = self.tx_audio.drain(..SAMPLES).map(encode_ulaw).collect();
            let timestamp = self.timestamp(now);
            if self
                .tx_voice_timestamp
                .is_none_or(|last| last >> 16 != timestamp >> 16)
            {
                self.send(VOICE, ULAW, &payload, now)?;
            } else {
                let mut mini = Vec::with_capacity(4 + SAMPLES);
                mini.extend(self.local.to_be_bytes());
                mini.extend((timestamp as u16).to_be_bytes());
                mini.extend(payload);
                self.udp.send(&mini).map_err(|_| "network")?;
            }
            self.tx_voice_timestamp = Some(timestamp);
            self.tx_due = now + FRAME_PERIOD;
        }
        Ok(())
    }

    pub fn disconnect(&mut self) {
        if self.phase == Phase::Closed {
            return;
        }
        let now = Instant::now();
        if self.keyed {
            let _ = self.send(CONTROL, RADIO_UNKEY, &[], now);
        }
        if self.remote.is_some() {
            let _ = self.send(IAX, HANGUP, &[], now);
        }
        self.phase = Phase::Closed;
        self.secret = None;
        self.pending.clear();
        self.tx_audio.clear();
        self.digits.clear();
        self.want_key = false;
        self.keyed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_and_g711_vectors() {
        assert_eq!(
            &md5_result(b"a", b"bc"),
            b"900150983cd24fb0d6963f7d28e17f72"
        );
        let long = b"1234567890".repeat(8);
        assert_eq!(
            &md5_result(&long[..16], &long[16..]),
            b"57edf4a22be3c955ac49da2e2107b67a"
        );
        for (pcm, code, decoded) in [
            (0, 0xff, 0),
            (-1, 0x7e, -8),
            (1000, 0xce, 988),
            (-1000, 0x4e, -988),
            (i16::MAX, 0x80, 32124),
            (i16::MIN, 0x00, -32124),
        ] {
            assert_eq!(encode_ulaw(pcm), code);
            assert_eq!(decode_ulaw(code), decoded);
        }
        assert_eq!(decode_ulaw(0x7f), 0);
    }

    #[test]
    fn allowlist_matches_only_exact_host_port_and_node() {
        let allowed = "node.example.org:4569/12345";
        assert!(allowed_target(allowed, "NODE.example.org.", 4569, 12345));
        assert!(!allowed_target(
            allowed,
            "evil.node.example.org",
            4569,
            12345
        ));
        assert!(!allowed_target(allowed, "node.example.org", 4570, 12345));
        assert!(!allowed_target(allowed, "node.example.org", 4569, 12346));
        assert!(!allowed_target("", "node.example.org", 4569, 12345));
        for host in [
            "127.0.0.1",
            "10.0.0.1",
            "100.64.1.2",
            "169.254.169.254",
            "::1",
            "::ffff:192.168.1.5",
            "fc00::1",
            "fec0::1",
            "2002:7f00:0001::1",
        ] {
            assert!(public_destination(host, 4569).is_none(), "{host}");
        }
    }

    #[test]
    fn malformed_and_duplicate_information_elements_are_rejected() {
        assert!(Ies::parse(&[IE_CALLTOKEN, 2, 1]).is_none());
        assert!(Ies::parse(&[IE_CALLTOKEN]).is_none());
        assert!(Ies::parse(&[IE_CALLTOKEN, 0, IE_CALLTOKEN, 1, 7]).is_none());
        assert!(Frame::parse(&[0x80, 0x02, 0x00, 0x00]).is_none());
    }

    fn datagram(peer: &UdpSocket) -> Vec<u8> {
        let mut bytes = [0; 1024];
        let n = peer.recv(&mut bytes).unwrap();
        bytes[..n].to_vec()
    }

    fn json_message(socket: &mut WebSocket<TcpStream>) -> Value {
        let frame = socket.read().unwrap();
        serde_json::from_str(frame.to_text().unwrap()).unwrap()
    }

    #[test]
    fn loopback_allstar_call() {
        use std::net::TcpListener;
        use tungstenite::protocol::Role;

        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.connect(udp.local_addr().unwrap()).unwrap();
        udp.connect(peer.local_addr().unwrap()).unwrap();
        udp.set_nonblocking(true).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let browser = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        browser
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut browser = WebSocket::from_raw_socket(browser, Role::Client, None);
        let mut bridge =
            WebSocket::from_raw_socket(listener.accept().unwrap().0, Role::Server, None);
        // Test-only socket injection. Public connect rejects loopback.
        let mut link =
            Link::start(udp, 0x123, b"N0CALL", 12345, b"radio", "bc".into(), b"").unwrap();
        let new = datagram(&peer);
        assert_eq!(&new[..12], &[0x81, 0x23, 0, 0, 0, 0, 0, 0, 0, 0, 6, 1]);
        assert_eq!(&new[12..21], b"\x0b\x02\x00\x02\x01\x05123");
        assert_eq!(&new[new.len() - 2..], &[54, 0]);
        link.pending[0].due = Instant::now();
        assert_eq!(link.poll(&mut bridge), None);
        let mut retry = new.clone();
        retry[2] = 0x80;
        assert_eq!(datagram(&peer), retry);

        // The Asterisk channel driver sends stateless replies from call number 1.
        peer.send(&[
            0x80, 1, 1, 0x23, 0, 0, 0, 0, 0, 1, 6, 40, 54, 3, 0, 0xff, 0x7f,
        ])
        .unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        let token_new = datagram(&peer);
        assert_eq!(&token_new[..new.len() - 2], &new[..new.len() - 2]);
        assert_eq!(&token_new[new.len() - 2..], &[54, 3, 0, 0xff, 0x7f]);

        // AUTHREQ has a deliberately reversed IE order. Challenge "a" + fixture secret "bc".
        let auth = [
            0x84, 0x56, 1, 0x23, 0, 0, 0, 1, 0, 1, 6, 8, 15, 1, b'a', 14, 2, 0, 2,
        ];
        peer.send(&auth).unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(
            datagram(&peer),
            [0x81, 0x23, 4, 0x56, 0, 0, 0, 1, 1, 1, 6, 4]
        );
        let authrep = datagram(&peer);
        assert_eq!(&authrep[8..14], &[1, 1, 6, 9, 16, 32]);
        assert_eq!(&authrep[14..], b"900150983cd24fb0d6963f7d28e17f72");
        peer.send(&auth).unwrap(); // Duplicate requests get ACKed and don't regenerate AUTHREP.
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[10..], &[6, 4]);

        // ANSWER arrives ahead of ACCEPT, forcing VNAK and a replay by the peer.
        let answer = [0x84, 0x56, 1, 0x23, 0, 0, 0, 3, 2, 2, 4, 4];
        peer.send(&answer).unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[8..], &[1, 1, 6, 18]);
        peer.send(&[
            0x84, 0x56, 1, 0x23, 0, 0, 0, 2, 1, 2, 6, 7, 9, 4, 0, 0, 0, 4,
        ])
        .unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[10..], &[6, 4]);
        assert!(!link.is_online());
        peer.send(&answer).unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[10..], &[6, 4]);
        assert_eq!(json_message(&mut browser)["state"], "online");

        link.push_pcm(&[0; 320]); // Gated until PTT.
        assert!(link.tx_audio.is_empty());
        link.on_text(r#"{"op":"ptt","down":true}"#);
        link.push_pcm(&[0; 320]);
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[8..], &[2, 3, 4, 12]);
        let full = datagram(&peer);
        assert_eq!(&full[8..12], &[3, 3, 2, 4]);
        assert_eq!(&full[12..], &[0xff; 160]);
        link.tx_due = Instant::now();
        link.push_pcm(&[0; 320]);
        assert_eq!(link.poll(&mut bridge), None);
        let mini = datagram(&peer);
        assert_eq!(&mini[..2], &[1, 0x23]);
        assert_eq!(&mini[4..], &[0xff; 160]);

        link.on_text(r#"{"op":"ptt","down":false}"#);
        link.on_text(r#"{"op":"dtmf","digits":"*0 invalid"}"#);
        assert!(link.digits.is_empty());
        link.on_text(r#"{"op":"dtmf","digits":"*a"}"#);
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[8..], &[4, 3, 4, 13]);
        assert_eq!(&datagram(&peer)[8..], &[5, 3, 1, b'*']);
        link.dtmf_due = Instant::now();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[8..], &[6, 3, 1, b'A']);
        // A VNAK acknowledges the earlier frames and requests the missing digit.
        peer.send(&[0x84, 0x56, 1, 0x23, 0, 0, 0, 3, 3, 6, 6, 18])
            .unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        let retry = datagram(&peer);
        assert_eq!(&retry[..4], &[0x81, 0x23, 0x84, 0x56]);
        assert_eq!(&retry[8..], &[6, 3, 1, b'A']);

        let mut voice = vec![0x84, 0x56, 1, 0x23, 0, 0, 0xff, 0xf0, 3, 7, 2, 4];
        voice.extend([0xce; 160]);
        peer.send(&voice).unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[8..], &[7, 4, 6, 4]);
        assert_eq!(
            json_message(&mut browser),
            json!({"op":"rx","active":true,"src":12345,"dst":12345})
        );
        assert_eq!(
            browser.read().unwrap().into_data(),
            [0xdc, 0x03].repeat(160)
        );
        let mut mini = vec![4, 0x56, 0, 4]; // Low 16-bit timestamp wrap.
        mini.extend([0x4e; 160]);
        peer.send(&mini).unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(
            browser.read().unwrap().into_data(),
            [0x24, 0xfc].repeat(160)
        );
        peer.send(&[0x84, 0x56, 1, 0x23, 0, 1, 0, 10, 4, 7, 4, 13])
            .unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[8..], &[7, 5, 6, 4]);
        assert_eq!(
            json_message(&mut browser),
            json!({"op":"rx","active":false})
        );
        assert!(link.pending.is_empty());
        peer.send(&[0x84, 0x56, 1, 0x23, 0, 1, 0, 20, 5, 7, 6, 2])
            .unwrap();
        assert_eq!(link.poll(&mut bridge), None);
        assert_eq!(&datagram(&peer)[8..], &[7, 6, 6, 4]);
        assert_eq!(&datagram(&peer)[4..], &[0, 1, 0, 20, 7, 6, 6, 3]);
        link.disconnect();
        assert_eq!(&datagram(&peer)[8..], &[8, 6, 6, 5]);
        assert!(!link.is_online());
    }
}
