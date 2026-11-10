//! One browser socket and one Homebrew master.

use crate::dmr::{self, Call, Inbound, Tx};
use crate::vocoder::Vocoder;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::{accept, Message, WebSocket};

const PACE: Duration = Duration::from_millis(60);
const LOGIN_WAIT: Duration = Duration::from_secs(8);
const MASTER_WAIT: Duration = Duration::from_secs(30);

struct Open {
    host: String,
    port: u16,
    dmr_id: u32,
    essid: u8,
    password: String,
    callsign: String,
    dst: u32,
    slot: u8,
    cc: u8,
    private_call: bool,
}

enum Phase {
    Salt,
    Auth,
    Config,
    Online,
}

struct Link {
    udp: UdpSocket,
    phase: Phase,
    call: Call,
    callsign: String,
    password: String,
    tx: Tx,
    keyed: bool,
    pcm: VecDeque<i16>,
    pending: Option<u8>,
    ambe: VecDeque<u8>,
    last_voice: Instant,
    last_ping: Instant,
    last_master: Instant,
    deadline: Instant,
    playing: Option<Playing>,
    needs_reset: bool,
}

struct Playing {
    stream: u32,
    src: u32,
    last: Instant,
}

pub fn serve(_vocoder: Option<Vocoder>) -> Result<(), String> {
    let bind = std::env::var("CALLSLOT_BIND").unwrap_or_else(|_| "127.0.0.1:8770".to_string());
    let listener = TcpListener::bind(&bind)
        .map_err(|err| format!("ws://{bind} is not available: {err}"))?;
    println!("Callslot bridge listening on ws://{bind}");
    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let active = Arc::clone(&active);
        thread::spawn(move || {
            let Ok(mut socket) = accept(stream) else { return };
            let _ = socket.get_ref().set_read_timeout(Some(Duration::from_millis(25)));
            let _ = socket.get_ref().set_nodelay(true);
            if !acquire_session(&active) {
                send_status(&mut socket, "fail", "busy");
                return;
            }
            let _release = SessionRelease(active);
            let Ok(vocoder) = Vocoder::load() else {
                send_status(&mut socket, "fail", "vocoder");
                return;
            };
            talk(&mut socket, &vocoder);
        });
    }
    Ok(())
}

const SESSION_LIMIT: usize = 8;

fn acquire_session(active: &AtomicUsize) -> bool {
    loop {
        let current = active.load(Ordering::Relaxed);
        if current >= SESSION_LIMIT {
            return false;
        }
        if active
            .compare_exchange(current, current + 1, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            return true;
        }
    }
}

struct SessionRelease(Arc<AtomicUsize>);

impl Drop for SessionRelease {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn talk(socket: &mut WebSocket<TcpStream>, vocoder: &Vocoder) {
    let mut link: Option<Link> = None;
    let started = Instant::now();
    let mut marked = Instant::now();
    loop {
        if marked.elapsed() >= Duration::from_secs(20) {
            if socket.send(Message::Ping(Vec::new())).is_err() {
                break;
            }
            marked = Instant::now();
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if let Some(link) = link.as_mut() {
                    on_text(link, &text);
                } else if let Some(open) = parse_open(&text) {
                    match Link::connect(&open) {
                        Ok(ready) => {
                            println!("session {} -> {}:{}", open.dmr_id, open.host, open.port);
                            send_status(socket, "connecting", "");
                            link = Some(ready);
                        }
                        Err(detail) => {
                            send_status(socket, "fail", detail);
                            return;
                        }
                    }
                }
            }
            Ok(Message::Binary(bytes)) => {
                if let Some(link) = link.as_mut() {
                    link.push_pcm(&bytes);
                }
            }
            Ok(Message::Ping(payload)) => {
                let _ = socket.send(Message::Pong(payload));
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(err))
                if err.kind() == ErrorKind::TimedOut || err.kind() == ErrorKind::WouldBlock => {}
            Err(_) => break,
        }

        let Some(link) = link.as_mut() else {
            if started.elapsed() > Duration::from_secs(10) {
                return;
            }
            continue;
        };
        if let Some(detail) = link.poll(vocoder, socket) {
            send_status(socket, "fail", detail);
            link.disconnect();
            return;
        }
    }
    if let Some(link) = link.as_mut() {
        link.disconnect();
    }
}

fn on_text(link: &mut Link, text: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    match value.get("op").and_then(|item| item.as_str()) {
        Some("ptt") => {
            let down = value.get("down").and_then(|item| item.as_bool()).unwrap_or(false);
            link.set_ptt(down);
        }
        Some("tune") => {
            if let Some(dst) = value.get("dst").and_then(|item| item.as_u64()) {
                link.call.dst = dst as u32;
            }
            if let Some(private_call) = value.get("private").and_then(|item| item.as_bool()) {
                link.call.private_call = private_call;
            }
        }
        _ => {}
    }
}

impl Link {
    fn connect(open: &Open) -> Result<Self, &'static str> {
        if open.host.is_empty() || open.host.chars().any(|ch| ch.is_whitespace()) {
            return Err("address");
        }
        if !host_allowed(&open.host) {
            return Err("master");
        }
        let peer = public_peer(&open.host, open.port).ok_or("network")?;
        let udp = UdpSocket::bind("0.0.0.0:0").map_err(|_| "network")?;
        udp.connect(peer).map_err(|_| "network")?;
        udp.set_nonblocking(true).map_err(|_| "network")?;
        let repeater = dmr::repeater_id(open.dmr_id, open.essid);
        let mut login = Vec::with_capacity(8);
        login.extend_from_slice(b"RPTL");
        login.extend_from_slice(&repeater.to_be_bytes());
        udp.send(&login).map_err(|_| "network")?;
        let now = Instant::now();
        Ok(Self {
            udp,
            phase: Phase::Salt,
            call: Call {
                src: open.dmr_id,
                dst: open.dst,
                repeater,
                slot: if open.slot == 1 { 1 } else { 2 },
                cc: open.cc & 0x0F,
                private_call: open.private_call,
            },
            callsign: open.callsign.clone(),
            password: open.password.clone(),
            tx: Tx::default(),
            keyed: false,
            pcm: VecDeque::new(),
            pending: None,
            ambe: VecDeque::new(),
            last_voice: now,
            last_ping: now,
            last_master: now,
            deadline: now + LOGIN_WAIT,
            playing: None,
            needs_reset: false,
        })
    }

    fn poll(
        &mut self,
        vocoder: &Vocoder,
        socket: &mut WebSocket<TcpStream>,
    ) -> Option<&'static str> {
        let mut buf = [0u8; 512];
        loop {
            match self.udp.recv(&mut buf) {
                Ok(size) => {
                    self.last_master = Instant::now();
                    if let Some(detail) = self.on_udp(&buf[..size], vocoder, socket) {
                        return Some(detail);
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return Some("network"),
            }
        }

        if !matches!(self.phase, Phase::Online) && Instant::now() > self.deadline {
            return Some("timeout");
        }
        if matches!(self.phase, Phase::Online) && self.last_master.elapsed() > MASTER_WAIT {
            return Some("timeout");
        }
        if matches!(self.phase, Phase::Online) && self.last_ping.elapsed() >= Duration::from_secs(5) {
            let mut ping = Vec::with_capacity(11);
            ping.extend_from_slice(b"RPTPING");
            ping.extend_from_slice(&self.call.repeater.to_be_bytes());
            let _ = self.udp.send(&ping);
            self.last_ping = Instant::now();
        }
        if matches!(self.phase, Phase::Online) {
            self.pace(vocoder);
            self.rx_gap(socket);
        }
        None
    }

    fn on_udp(
        &mut self,
        buf: &[u8],
        vocoder: &Vocoder,
        socket: &mut WebSocket<TcpStream>,
    ) -> Option<&'static str> {
        if starts(buf, b"MSTNAK") || starts(buf, b"MSTCL") {
            return Some("rejected");
        }
        if starts(buf, b"RPTACK") {
            return self.on_ack(buf, socket);
        }
        if matches!(self.phase, Phase::Online) {
            self.on_dmrd(buf, vocoder, socket);
        }
        None
    }

    fn on_ack(&mut self, buf: &[u8], socket: &mut WebSocket<TcpStream>) -> Option<&'static str> {
        match self.phase {
            Phase::Salt => {
                if buf.len() < 10 {
                    return Some("rejected");
                }
                let mut packet = [0u8; 40];
                packet[..4].copy_from_slice(b"RPTK");
                packet[4..8].copy_from_slice(&self.call.repeater.to_be_bytes());
                let mut material = Vec::with_capacity(4 + self.password.len());
                material.extend_from_slice(&buf[6..10]);
                material.extend_from_slice(self.password.as_bytes());
                packet[8..].copy_from_slice(&Sha256::digest(material));
                if self.udp.send(&packet).is_err() {
                    return Some("network");
                }
                self.phase = Phase::Auth;
            }
            Phase::Auth => {
                let packet = config_packet(self.call.repeater, &self.callsign);
                if self.udp.send(&packet).is_err() {
                    return Some("network");
                }
                self.phase = Phase::Config;
            }
            Phase::Config => {
                self.phase = Phase::Online;
                self.last_master = Instant::now();
                self.last_ping = Instant::now();
                send_status(socket, "online", "");
            }
            Phase::Online => {}
        }
        None
    }

    fn on_dmrd(&mut self, buf: &[u8], vocoder: &Vocoder, socket: &mut WebSocket<TcpStream>) {
        match dmr::parse_inbound(buf) {
            Inbound::Voice {
                src,
                dst,
                stream,
                ambe,
            } => {
                if src == self.call.src {
                    return;
                }
                let fresh = self
                    .playing
                    .as_ref()
                    .map(|playing| playing.stream != stream || playing.src != src)
                    .unwrap_or(true);
                if fresh {
                    send_json(
                        socket,
                        &serde_json::json!({
                            "op": "rx",
                            "active": true,
                            "src": src,
                            "dst": dst,
                            "slot": self.call.slot,
                        }),
                    );
                }
                self.playing = Some(Playing {
                    stream,
                    src,
                    last: Instant::now(),
                });
                let mut pcm = Vec::with_capacity(960);
                for index in 0..3 {
                    let mut word = [0u8; 9];
                    word.copy_from_slice(&ambe[index * 9..index * 9 + 9]);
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
            Inbound::End { src, stream } => {
                if src == self.call.src {
                    return;
                }
                if self
                    .playing
                    .as_ref()
                    .is_some_and(|playing| playing.stream == stream || playing.src == src)
                {
                    self.playing = None;
                    send_json(socket, &serde_json::json!({ "op": "rx", "active": false }));
                }
            }
            Inbound::Ignore => {}
        }
    }

    fn rx_gap(&mut self, socket: &mut WebSocket<TcpStream>) {
        let stale = self
            .playing
            .as_ref()
            .is_some_and(|playing| playing.last.elapsed() > Duration::from_millis(400));
        if stale {
            self.playing = None;
            send_json(socket, &serde_json::json!({ "op": "rx", "active": false }));
        }
    }

    fn set_ptt(&mut self, down: bool) {
        if !matches!(self.phase, Phase::Online) {
            return;
        }
        if down && !self.keyed {
            self.keyed = true;
            self.pcm.clear();
            self.pending = None;
            self.ambe.clear();
            self.tx = Tx::default();
            self.needs_reset = true;
            let header = self.tx.header(&self.call);
            let _ = self.udp.send(&header);
            self.last_voice = Instant::now();
        } else if !down && self.keyed {
            let end = self.tx.terminator(&self.call);
            let _ = self.udp.send(&end);
            self.keyed = false;
            self.ambe.clear();
            self.pcm.clear();
        }
    }

    fn push_pcm(&mut self, bytes: &[u8]) {
        if !self.keyed {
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

    fn pace(&mut self, vocoder: &Vocoder) {
        if !self.keyed || self.last_voice.elapsed() < PACE {
            return;
        }
        if self.needs_reset {
            vocoder.reset();
            self.needs_reset = false;
        }
        while self.ambe.len() < 27 {
            let frame = self.take_pcm();
            match vocoder.encode(&frame) {
                Ok(word) => self.ambe.extend(word),
                Err(_) => self.ambe.extend([0u8; 9]),
            }
        }
        let mut word = [0u8; 27];
        for slot in &mut word {
            *slot = self.ambe.pop_front().unwrap_or(0);
        }
        let packet = self.tx.voice(&self.call, &word);
        let _ = self.udp.send(&packet);
        self.last_voice = Instant::now();
    }

    fn take_pcm(&mut self) -> [i16; 160] {
        let mut frame = [0i16; 160];
        for sample in &mut frame {
            *sample = self.pcm.pop_front().unwrap_or(0);
        }
        frame
    }

    fn disconnect(&mut self) {
        if self.keyed {
            let end = self.tx.terminator(&self.call);
            let _ = self.udp.send(&end);
            self.keyed = false;
        }
        let mut close = Vec::with_capacity(9);
        close.extend_from_slice(b"RPTCL");
        close.extend_from_slice(&self.call.repeater.to_be_bytes());
        let _ = self.udp.send(&close);
    }
}

fn config_packet(repeater: u32, callsign: &str) -> Vec<u8> {
    let mut body = String::with_capacity(294);
    body.push_str(&fit(&callsign.to_ascii_uppercase(), 8));
    body.push_str(&format!(
        "{:09}{:09}{:02}{:02}",
        433_000_000, 433_000_000, 1, 1
    ));
    body.push_str("0.000000");
    body.push_str(" 0.000000");
    body.push_str("000");
    body.push_str(&fit("Callslot", 20));
    body.push_str(&fit("Homebrew", 19));
    body.push('4');
    body.push_str(&fit("", 124));
    body.push_str(&fit("Callslot", 40));
    body.push_str(&fit("20261110", 40));
    debug_assert_eq!(body.len(), 294);
    let mut packet = Vec::with_capacity(302);
    packet.extend_from_slice(b"RPTC");
    packet.extend_from_slice(&repeater.to_be_bytes());
    packet.extend_from_slice(body.as_bytes());
    packet
}

fn fit(text: &str, width: usize) -> String {
    let mut out: String = text
        .chars()
        .filter(|ch| ch.is_ascii() && !ch.is_control())
        .take(width)
        .collect();
    while out.len() < width {
        out.push(' ');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{config_packet, host_allowed, parse_open, public_peer, routable, split_endpoint};
    use std::net::{IpAddr, SocketAddr};

    #[test]
    fn repeater_config_is_302_bytes() {
        let packet = config_packet(2_220_001, "IU1TEST");
        assert_eq!(packet.len(), 302);
        assert_eq!(&packet[..4], b"RPTC");
        assert!(packet[8..].windows(7).any(|window| window == b"IU1TEST"));
    }

    #[test]
    fn only_known_master_names_are_accepted() {
        assert!(host_allowed("2221.master.brandmeister.network"));
        assert!(host_allowed("tgif.network"));
        assert!(host_allowed("44.135.169.1"));
        assert!(!host_allowed("127.0.0.1"));
        assert!(!host_allowed("10.1.1.1"));
        assert!(!host_allowed("100.64.0.1"));
        assert!(!host_allowed("192.168.0.1"));
        assert!(!host_allowed("evil.com"));
        assert!(!host_allowed("brandmeister.network.evil.com"));
        assert!(!host_allowed("notbrandmeister.network"));
    }

    #[test]
    fn master_address_splits_host_and_port() {
        let (host, port) = split_endpoint("2221.master.brandmeister.network", 62030);
        assert_eq!(host, "2221.master.brandmeister.network");
        assert_eq!(port, 62030);
        assert!(host_allowed(&host));

        let (host, port) = split_endpoint("2221.master.brandmeister.network:62030", 1);
        assert_eq!(host, "2221.master.brandmeister.network");
        assert_eq!(port, 62030);
        assert!(host_allowed(&host));

        let open = parse_open(
            r#"{"op":"open","host":"2221.master.brandmeister.network:62030","dmr_id":0}"#,
        )
        .unwrap();
        assert_eq!(open.host, "2221.master.brandmeister.network");
        assert_eq!(open.port, 62030);
        assert!(!open.host.contains(':'));

        let open = parse_open(
            r#"{"op":"open","host":"44.135.169.1:62030","dmr_id":0}"#,
        )
        .unwrap();
        assert_eq!(open.host, "44.135.169.1");
        assert_eq!(open.port, 62030);
        assert!(host_allowed(&open.host));

        let peer = public_peer("44.135.169.1", 62030).unwrap();
        assert_eq!(peer, "44.135.169.1:62030".parse::<SocketAddr>().unwrap());
        assert!(public_peer("127.0.0.1", 62030).is_none());
        assert!(public_peer("10.1.1.1", 62030).is_none());
    }

    #[test]
    fn private_addresses_are_not_routable() {
        assert!(!routable("10.1.1.1".parse::<IpAddr>().unwrap()));
        assert!(!routable("127.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(!routable("172.18.0.3".parse::<IpAddr>().unwrap()));
        assert!(!routable("169.254.1.1".parse::<IpAddr>().unwrap()));
        assert!(routable("44.135.169.1".parse::<IpAddr>().unwrap()));
    }
}

fn split_endpoint(host: &str, port: u16) -> (String, u16) {
    let host = host.trim();
    if let Some((name, raw_port)) = host.rsplit_once(':') {
        if let Ok(parsed) = raw_port.parse::<u16>() {
            if !name.is_empty() && !name.contains(':') && parsed > 0 {
                return (name.to_string(), parsed);
            }
        }
    }
    (host.to_string(), port)
}

fn host_allowed(host: &str) -> bool {
    let Some(host) = normalize_host(host) else {
        return false;
    };
    if host.parse::<IpAddr>().is_ok() {
        return literal_ip(&host).is_some();
    }
    master_suffixes().iter().any(|suffix| {
        host == suffix.as_str() || host.ends_with(&format!(".{suffix}"))
    })
}

fn normalize_host(host: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 || host.starts_with('.') || host.contains("..") {
        return None;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    if !host.contains('.')
        || !host
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '-')
    {
        return None;
    }
    Some(host)
}

fn master_suffixes() -> Vec<String> {
    std::env::var("CALLSLOT_MASTERS")
        .unwrap_or_else(|_| "brandmeister.network,tgif.network,ipsc2.net,opendmr.net".to_string())
        .split(',')
        .map(|item| item.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|item| !item.is_empty())
        .collect()
}

fn literal_ip(host: &str) -> Option<IpAddr> {
    let ip: IpAddr = host.parse().ok()?;
    let ip = match ip {
        IpAddr::V4(ip) => IpAddr::V4(ip),
        IpAddr::V6(ip) => IpAddr::V4(ip.to_ipv4_mapped()?),
    };
    routable(ip).then_some(ip)
}

fn public_peer(host: &str, port: u16) -> Option<SocketAddr> {
    let host = normalize_host(host)?;
    if host.parse::<IpAddr>().is_ok() {
        return literal_ip(&host).map(|ip| SocketAddr::new(ip, port));
    }
    format!("{host}:{port}")
        .to_socket_addrs()
        .ok()?
        .find(|addr| routable(addr.ip()))
}

fn routable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || (a == 100 && (b & 0xc0) == 64)
                || (a == 169 && b == 254)
                || (a == 172 && (b & 0xf0) == 16)
                || (a == 192 && b == 168)
                || (a == 192 && b == 0 && c == 2)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 224)
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return routable(IpAddr::V4(mapped));
            }
            let first = ip.segments()[0];
            !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (first & 0xffc0) == 0xfe80
                || (first & 0xfe00) == 0xfc00)
        }
    }
}

fn starts(buf: &[u8], magic: &[u8]) -> bool {
    buf.len() >= magic.len() && &buf[..magic.len()] == magic
}

fn parse_open(text: &str) -> Option<Open> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    if value.get("op").and_then(|item| item.as_str()) != Some("open") {
        return None;
    }
    let host = value.get("host").and_then(|item| item.as_str())?.trim();
    let port = value.get("port").and_then(|item| item.as_u64()).unwrap_or(62030);
    if !(1..=65535).contains(&port) {
        return None;
    }
    let (host, port) = split_endpoint(host, port as u16);
    Some(Open {
        host,
        port,
        dmr_id: value.get("dmr_id").and_then(|item| item.as_u64())? as u32,
        essid: value.get("essid").and_then(|item| item.as_u64()).unwrap_or(0) as u8,
        password: value
            .get("password")
            .and_then(|item| item.as_str())
            .unwrap_or("")
            .to_string(),
        callsign: value
            .get("callsign")
            .and_then(|item| item.as_str())
            .unwrap_or("N0CALL")
            .to_string(),
        dst: value.get("dst").and_then(|item| item.as_u64()).unwrap_or(91) as u32,
        slot: value.get("slot").and_then(|item| item.as_u64()).unwrap_or(2) as u8,
        cc: value.get("cc").and_then(|item| item.as_u64()).unwrap_or(1) as u8,
        private_call: value
            .get("private")
            .and_then(|item| item.as_bool())
            .unwrap_or(false),
    })
}

fn send_status(socket: &mut WebSocket<TcpStream>, state: &str, detail: &str) {
    send_json(
        socket,
        &serde_json::json!({ "op": "status", "state": state, "detail": detail }),
    );
}

fn send_json(socket: &mut WebSocket<TcpStream>, value: &serde_json::Value) {
    if let Ok(text) = serde_json::to_string(value) {
        let _ = socket.send(Message::Text(text));
    }
}
