//! Outgoing GSM EchoLink link over one operator-configured private proxy.
//!
//! Wire references: EchoLink Proxy Protocol rev A (K1RFD and SM0SVX), and
//! SvxLink's EchoLinkDirectory.cpp, EchoLinkQso.cpp and rtpacket.cpp.

use libloading::Library;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::ffi::{c_int, c_void};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tungstenite::{Message, WebSocket};

const TCP_OPEN: u8 = 1;
const TCP_DATA: u8 = 2;
const TCP_CLOSE: u8 = 3;
const TCP_STATUS: u8 = 4;
const UDP_DATA: u8 = 5;
const UDP_CONTROL: u8 = 6;
const SYSTEM: u8 = 7;
const HEADER: usize = 9;
const MAX_BLOCK: usize = 64 * 1024;
const MAX_LIST: usize = 8 * 1024 * 1024;
const MAX_WRITE_QUEUE: usize = 16 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const LIST_TIMEOUT: Duration = Duration::from_secs(25);
const REFRESH: Duration = Duration::from_secs(300);
const KEEPALIVE: Duration = Duration::from_secs(10);
const PEER_TIMEOUT: Duration = Duration::from_secs(50);
const FRAME_SAMPLES: usize = 160;
const GSM_BYTES: usize = 33;
const FRAMES: usize = 4;
const SAMPLES: usize = FRAMES * FRAME_SAMPLES;
const AUDIO_HEADER: usize = 12;
const AUDIO_BYTES: usize = AUDIO_HEADER + FRAMES * GSM_BYTES;
const AUDIO_PERIOD: Duration = Duration::from_millis(80);
const RX_TIMEOUT: Duration = Duration::from_millis(320);
const MAX_PCM: usize = SAMPLES * 8;
type Detail = &'static str;
type Audio = [u8; AUDIO_BYTES];

/// The bridge operator supplies the proxy and directory endpoints. Resolve the
/// dedicated proxy once, so browser sessions use the same endpoint and lease.
/// Passwords are separate; the legacy directory password travels inside the
/// proxy TCP connection in cleartext, so use a trusted proxy and network path.
pub struct Config<'a> {
    pub proxy_addr: SocketAddr,
    pub proxy_password: &'a str,
    pub directory_addr: Ipv4Addr,
    pub callsign: &'a str,
    pub directory_password: &'a str,
    pub target_node: u32,
    /// Optional trusted path. Otherwise use the platform's libgsm soname.
    pub gsm_library: Option<&'a Path>,
}

pub struct Link {
    session: Session,
    gsm: Gsm,
    pcm: VecDeque<i16>,
    ptt: bool,
    due: Option<Instant>,
    seq: u16,
    rx: Option<(Instant, u16)>,
}

impl Link {
    pub fn connect(config: Config<'_>) -> Result<Self, Detail> {
        validate(&config)?;
        let gsm = Gsm::load(config.gsm_library)?;
        Ok(Self {
            session: Session::connect(&config)?,
            gsm,
            pcm: VecDeque::new(),
            ptt: false,
            due: None,
            seq: 0,
            rx: None,
        })
    }

    pub fn is_online(&self) -> bool {
        self.session.online
    }

    pub fn is_transmitting(&self) -> bool {
        self.ptt || !self.pcm.is_empty()
    }

    pub fn on_text(&mut self, text: &str) {
        if !self.is_online() {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return;
        };
        if value["op"] == "ptt" {
            if let Some(down) = value["down"].as_bool() {
                self.ptt = down;
            }
        }
    }

    /// Accept 8 kHz signed 16-bit little-endian mono PCM while PTT is down.
    pub fn push_pcm(&mut self, bytes: &[u8]) {
        if self.ptt {
            self.pcm.extend(
                bytes
                    .chunks_exact(2)
                    .take(MAX_PCM - self.pcm.len())
                    .map(|b| i16::from_le_bytes([b[0], b[1]])),
            );
        }
    }

    /// Pump the nonblocking proxy connection, WebSocket RX and paced TX.
    /// The caller handles terminal status details as for the other voice links.
    pub fn poll(&mut self, socket: &mut WebSocket<TcpStream>) -> Option<Detail> {
        let now = Instant::now();
        let was_online = self.is_online();
        let packets = match self.session.step(now) {
            Ok(packets) => packets,
            Err(detail) => {
                self.end_rx(socket);
                self.disconnect();
                return Some(detail);
            }
        };
        if !was_online && self.is_online() {
            let _ = socket.send(Message::Text(
                json!({"op":"status","state":"online","detail":""}).to_string(),
            ));
        }
        if self
            .rx
            .is_some_and(|(last, _)| now.duration_since(last) >= RX_TIMEOUT)
            || self.is_transmitting()
        {
            self.end_rx(socket);
        }
        for packet in packets {
            self.receive(socket, now, &packet);
        }
        if let Err(detail) = self.send_audio(now) {
            self.end_rx(socket);
            self.disconnect();
            return Some(detail);
        }
        None
    }

    fn receive(&mut self, socket: &mut WebSocket<TcpStream>, now: Instant, packet: &Audio) {
        if self.is_transmitting() {
            return;
        }
        let seq = u16::from_be_bytes([packet[2], packet[3]]);
        if self
            .rx
            .is_some_and(|(_, last)| !(1..0x8000).contains(&seq.wrapping_sub(last)))
        {
            return;
        }
        let Some(pcm) = self.gsm.decode(packet) else {
            return;
        };
        if self.rx.is_none() {
            let peer = self.session.peer.as_ref().expect("online peer");
            let _ = socket.send(Message::Text(
                json!({"op":"rx","active":true,"callsign":peer.callsign}).to_string(),
            ));
        }
        self.rx = Some((now, seq));
        let _ = socket.send(Message::Binary(pcm));
    }

    fn end_rx(&mut self, socket: &mut WebSocket<TcpStream>) {
        if self.rx.take().is_some() {
            let _ = socket.send(Message::Text(json!({"op":"rx","active":false}).to_string()));
        }
    }

    fn send_audio(&mut self, now: Instant) -> Result<(), Detail> {
        if self.pcm.is_empty() {
            if !self.ptt {
                self.due = None;
            }
            return Ok(());
        }
        if self.due.is_some_and(|due| now < due) || (self.ptt && self.pcm.len() < SAMPLES) {
            return Ok(());
        }

        // Finish the last 80 ms packet with silence when the operator releases PTT.
        let mut samples = [0; SAMPLES];
        for sample in &mut samples {
            *sample = self.pcm.pop_front().unwrap_or(0);
        }
        let packet = self.gsm.encode(self.seq, &mut samples);
        self.seq = self.seq.wrapping_add(1);
        self.due = Some(now + AUDIO_PERIOD);
        let peer = self.session.peer.as_ref().ok_or("closed")?;
        self.session.proxy.queue(UDP_DATA, peer.ip, &packet)?;
        self.session.proxy.flush()
    }

    /// Send BYE and attempt directory logout within a bounded grace period.
    pub fn disconnect(&mut self) {
        self.ptt = false;
        self.pcm.clear();
        self.due = None;
        self.session.disconnect();
    }
}

fn validate(config: &Config<'_>) -> Result<(), Detail> {
    let callsign = config.callsign.to_ascii_uppercase();
    let base = callsign
        .strip_suffix("-L")
        .or_else(|| callsign.strip_suffix("-R"))
        .unwrap_or(&callsign);
    if callsign.len() > 15
        || !base.bytes().all(|b| b.is_ascii_alphanumeric())
        || !base.bytes().any(|b| b.is_ascii_alphabetic())
        || !base.bytes().any(|b| b.is_ascii_digit())
        || config.target_node == 0
        || config.proxy_addr.port() == 0
        || config.proxy_addr.ip().is_unspecified()
        || config.proxy_addr.ip().is_multicast()
        || config.directory_addr.is_unspecified()
        || config.directory_addr.is_multicast()
        || config.directory_addr.is_broadcast()
    {
        return Err("address");
    }
    for password in [config.proxy_password, config.directory_password] {
        if password.trim().is_empty()
            || password.len() > 128
            || !password.bytes().all(|b| (b' '..=b'~').contains(&b))
        {
            return Err("rejected");
        }
    }
    if config.proxy_password.trim().eq_ignore_ascii_case("PUBLIC") {
        return Err("rejected");
    }
    Ok(())
}

static LEASES: LazyLock<Mutex<HashSet<SocketAddr>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

struct Lease(SocketAddr);

impl Lease {
    fn take(addr: SocketAddr) -> Result<Self, Detail> {
        // Canonicalize IPv4-mapped IPv6 to the same socket as native IPv4.
        let addr = match addr {
            SocketAddr::V6(v6) if v6.ip().to_ipv4_mapped().is_some() => SocketAddr::new(
                v6.ip().to_ipv4_mapped().expect("mapped IPv4").into(),
                v6.port(),
            ),
            _ => addr,
        };
        if !LEASES.lock().map_err(|_| "busy")?.insert(addr) {
            return Err("busy");
        }
        Ok(Self(addr))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut leases) = LEASES.lock() {
            leases.remove(&self.0);
        }
    }
}

struct Block {
    kind: u8,
    ip: Ipv4Addr,
    data: Vec<u8>,
}

struct Proxy {
    stream: TcpStream,
    input: Vec<u8>,
    output: VecDeque<u8>,
    lease: Option<Lease>,
}

impl Proxy {
    fn connect(addr: SocketAddr) -> Result<Self, Detail> {
        let lease = Lease::take(addr)?;
        let stream =
            TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(io_detail)?;
        stream.set_nonblocking(true).map_err(io_detail)?;
        stream.set_nodelay(true).map_err(io_detail)?;
        Ok(Self {
            stream,
            input: Vec::new(),
            output: VecDeque::new(),
            lease: Some(lease),
        })
    }

    fn read(&mut self) -> Result<bool, Detail> {
        let mut bytes = [0; 16 * 1024];
        // Drain previously buffered blocks before reading more when a peer
        // sends many small messages in one TCP read.
        if self.input.len() >= MAX_BLOCK + HEADER {
            return Ok(true);
        }
        match self.stream.read(&mut bytes) {
            Ok(0) => Ok(false),
            Ok(n) => {
                self.input.extend_from_slice(&bytes[..n]);
                Ok(true)
            }
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(true)
            }
            Err(err) => Err(io_detail(err)),
        }
    }

    fn next_block(&mut self) -> Result<Option<Block>, Detail> {
        let Some(header) = self.input.get(..HEADER) else {
            return Ok(None);
        };
        let len = u32::from_le_bytes(header[5..9].try_into().expect("fixed header")) as usize;
        if len > MAX_BLOCK {
            return Err("network");
        }
        let Some(data) = self.input.get(HEADER..HEADER + len) else {
            return Ok(None);
        };
        let block = Block {
            kind: header[0],
            ip: Ipv4Addr::new(header[1], header[2], header[3], header[4]),
            data: data.to_vec(),
        };
        self.input.drain(..HEADER + len);
        Ok(Some(block))
    }

    fn enqueue(&mut self, bytes: &[u8]) -> Result<(), Detail> {
        if bytes.len() > MAX_WRITE_QUEUE - self.output.len() {
            return Err("network");
        }
        self.output.extend(bytes);
        Ok(())
    }

    fn queue(&mut self, kind: u8, ip: Ipv4Addr, data: &[u8]) -> Result<(), Detail> {
        if HEADER + data.len() > MAX_WRITE_QUEUE - self.output.len() {
            return Err("network");
        }
        self.output.push_back(kind);
        self.output.extend(ip.octets());
        self.output.extend((data.len() as u32).to_le_bytes());
        self.output.extend(data);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Detail> {
        loop {
            let (bytes, _) = self.output.as_slices();
            if bytes.is_empty() {
                return Ok(());
            }
            match self.stream.write(bytes) {
                Ok(0) => return Err("closed"),
                Ok(n) => {
                    self.output.drain(..n);
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(io_detail(err)),
            }
        }
    }

    fn close(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
        self.lease.take();
    }
}

fn io_detail(err: io::Error) -> Detail {
    match err.kind() {
        io::ErrorKind::TimedOut => "timeout",
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::BrokenPipe => "closed",
        _ => "network",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Login,
    List,
    Refresh,
    Logout,
}

enum Directory {
    Idle,
    Opening(Job, Instant),
    Reading(Job, Instant),
    Closing(Job, Instant),
}

struct Peer {
    ip: Ipv4Addr,
    callsign: String,
    last_control: Instant,
    next_control: Instant,
}

struct Session {
    proxy: Proxy,
    credentials: Option<String>,
    nonce_deadline: Instant,
    directory: Directory,
    directory_addr: Ipv4Addr,
    callsign: String,
    password: String,
    target_node: u32,
    listing: StationList,
    registered: bool,
    refresh_at: Instant,
    peer: Option<Peer>,
    online: bool,
    stopping: bool,
}

impl Session {
    fn connect(config: &Config<'_>) -> Result<Self, Detail> {
        let proxy = Proxy::connect(config.proxy_addr)?;
        let now = Instant::now();
        Ok(Self {
            proxy,
            credentials: Some(config.proxy_password.to_owned()),
            nonce_deadline: now + IO_TIMEOUT,
            directory: Directory::Idle,
            directory_addr: config.directory_addr,
            callsign: config.callsign.to_ascii_uppercase(),
            password: config.directory_password.to_owned(),
            target_node: config.target_node,
            listing: StationList::default(),
            registered: false,
            refresh_at: now + REFRESH,
            peer: None,
            online: false,
            stopping: false,
        })
    }

    fn step(&mut self, now: Instant) -> Result<Vec<Audio>, Detail> {
        self.proxy.flush()?;
        let connected = self.proxy.read()?;
        if self.credentials.is_some() {
            if self.proxy.input.len() < 8 {
                if !connected {
                    return Err("closed");
                }
                return if now >= self.nonce_deadline {
                    Err("timeout")
                } else {
                    Ok(Vec::new())
                };
            }
            let nonce: [u8; 8] = self.proxy.input[..8]
                .try_into()
                .expect("checked nonce size");
            if !nonce.iter().all(|b| (b' '..=b'~').contains(b)) {
                return Err("network");
            }
            self.proxy.input.drain(..8);
            let password = self.credentials.take().expect("pending challenge");
            self.proxy
                .enqueue(&proxy_auth(&self.callsign, &password, &nonce))?;
            // The protocol has no positive authentication ACK. A successful
            // proxied TCP_OPEN proves the proxy accepted the credentials.
            self.open_directory(Job::Login, now)?;
        }

        let mut audio = Vec::new();
        for _ in 0..128 {
            let Some(block) = self.proxy.next_block()? else {
                break;
            };
            match block.kind {
                SYSTEM if matches!(block.data.as_slice(), [1] | [2]) => return Err("rejected"),
                TCP_STATUS => self.directory_opened(&block.data, now)?,
                TCP_DATA => self.directory_data(&block.data, now)?,
                TCP_CLOSE if block.data.is_empty() => self.directory_closed(now)?,
                UDP_CONTROL if !self.stopping => self.control(&block, now)?,
                UDP_DATA
                    if self.online
                        && self.peer.as_ref().is_some_and(|peer| peer.ip == block.ip) =>
                {
                    if let Ok(packet) = Audio::try_from(block.data.as_slice()) {
                        if is_gsm(&packet) {
                            audio.push(packet);
                        }
                    }
                }
                UDP_DATA | UDP_CONTROL => {}
                _ => return Err("network"),
            }
        }
        if !connected && audio.is_empty() {
            return Err("closed");
        }

        match self.directory {
            Directory::Opening(_, deadline)
            | Directory::Reading(_, deadline)
            | Directory::Closing(_, deadline)
                if now >= deadline =>
            {
                return Err("timeout")
            }
            Directory::Idle if self.stopping && self.registered => {
                self.open_directory(Job::Logout, now)?
            }
            Directory::Idle if !self.stopping && self.registered && now >= self.refresh_at => {
                self.open_directory(Job::Refresh, now)?;
            }
            _ => {}
        }

        if let Some(peer) = self.peer.as_mut().filter(|_| !self.stopping) {
            if now.duration_since(peer.last_control) >= PEER_TIMEOUT {
                return Err(if self.online { "closed" } else { "timeout" });
            }
            if now >= peer.next_control {
                self.proxy
                    .queue(UDP_CONTROL, peer.ip, &sdes(&self.callsign))?;
                peer.next_control = now + KEEPALIVE;
            }
        }
        self.proxy.flush()?;
        Ok(audio)
    }

    fn open_directory(&mut self, job: Job, now: Instant) -> Result<(), Detail> {
        self.proxy.queue(TCP_OPEN, self.directory_addr, &[])?;
        self.directory = Directory::Opening(job, now + IO_TIMEOUT);
        Ok(())
    }

    fn directory_opened(&mut self, data: &[u8], now: Instant) -> Result<(), Detail> {
        let Directory::Opening(job, _) = self.directory else {
            return Err("network");
        };
        if data != [0, 0, 0, 0] {
            return Err("network");
        }
        if self.stopping && job != Job::Logout {
            return self.close_directory(job, now);
        }
        let request = if job == Job::List {
            b"s".to_vec()
        } else {
            registration(&self.callsign, &self.password, job == Job::Logout)
        };
        self.proxy
            .queue(TCP_DATA, Ipv4Addr::UNSPECIFIED, &request)?;
        self.directory = Directory::Reading(
            job,
            now + if job == Job::List {
                LIST_TIMEOUT
            } else {
                IO_TIMEOUT
            },
        );
        Ok(())
    }

    fn directory_data(&mut self, data: &[u8], now: Instant) -> Result<(), Detail> {
        let Directory::Reading(job, _) = self.directory else {
            return match self.directory {
                Directory::Closing(..) => Ok(()), // Tail bytes after a completed reply.
                _ => Err("network"),
            };
        };
        self.listing.append(data)?;
        if job == Job::List {
            let Some(station) = self.listing.find(self.target_node)? else {
                return Ok(());
            };
            self.peer = Some(Peer {
                ip: station.0,
                callsign: station.1,
                last_control: now,
                next_control: now,
            });
        } else {
            if self.listing.data.len() < 2 {
                return Ok(());
            }
            if !self.listing.data.starts_with(b"OK") {
                return Err("rejected");
            }
            self.registered = job != Job::Logout;
            self.refresh_at = now + REFRESH;
        }
        self.close_directory(job, now)
    }

    fn close_directory(&mut self, job: Job, now: Instant) -> Result<(), Detail> {
        self.listing = StationList::default();
        self.proxy.queue(TCP_CLOSE, Ipv4Addr::UNSPECIFIED, &[])?;
        self.directory = Directory::Closing(job, now + IO_TIMEOUT);
        Ok(())
    }

    fn directory_closed(&mut self, now: Instant) -> Result<(), Detail> {
        match self.directory {
            Directory::Closing(job, _) => {
                self.directory = Directory::Idle;
                if job == Job::Login && !self.stopping {
                    self.open_directory(Job::List, now)?;
                }
            }
            // A remote EOF can race with our explicit close. TCP_STATUS
            // identifies the next stream, so ignore an empty close before it.
            Directory::Opening(..) | Directory::Idle => {}
            Directory::Reading(..) => return Err("network"),
        }
        Ok(())
    }

    fn control(&mut self, block: &Block, now: Instant) -> Result<(), Detail> {
        let Some(peer) = self.peer.as_mut().filter(|peer| peer.ip == block.ip) else {
            return Ok(());
        };
        match control_packet(&block.data) {
            Some(Control::Sdes(call)) if peer.callsign.eq_ignore_ascii_case(call) => {
                peer.last_control = now;
                if !self.online {
                    self.online = true;
                    self.proxy.queue(UDP_DATA, peer.ip, b"oNDATA\rCallslot\0")?;
                }
            }
            Some(Control::Bye) => {
                self.peer = None;
                return Err(if self.online { "closed" } else { "rejected" });
            }
            _ => {}
        }
        Ok(())
    }

    fn disconnect(&mut self) {
        if self.stopping {
            return;
        }
        self.stopping = true;
        self.online = false;
        if let Some(peer) = self.peer.take() {
            let _ = self.proxy.queue(UDP_CONTROL, peer.ip, &BYE);
        }
        if let Directory::Reading(job, _) = self.directory {
            let _ = self.close_directory(job, Instant::now());
        }
        let until = Instant::now() + Duration::from_millis(400);
        let _ = self.proxy.flush();
        while Instant::now() < until && (self.registered || !self.proxy.output.is_empty()) {
            if self.step(Instant::now()).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.proxy.close();
    }
}

fn registration(callsign: &str, password: &str, offline: bool) -> Vec<u8> {
    let mut command = format!("l{callsign}").into_bytes();
    command.extend_from_slice(&[0xac, 0xac]);
    command.extend_from_slice(password.as_bytes());
    if offline {
        command.extend_from_slice(b"\rOFF-V3.40\rCallslot\r");
    } else {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let hour = seconds / 3600 % 24;
        let minute = seconds / 60 % 60;
        command.extend_from_slice(
            format!("\rONLINE3.38({hour:02}:{minute:02})\rCallslot\r").as_bytes(),
        );
    }
    command
}

#[derive(Default)]
struct StationList {
    data: Vec<u8>,
    offset: usize,
    remaining: Option<usize>,
    station: Option<(Ipv4Addr, String)>,
    incorrect_password: bool,
}

impl StationList {
    fn append(&mut self, data: &[u8]) -> Result<(), Detail> {
        if data.len() > MAX_LIST - self.data.len() {
            return Err("network");
        }
        self.data.extend_from_slice(data);
        Ok(())
    }

    fn find(&mut self, node: u32) -> Result<Option<(Ipv4Addr, String)>, Detail> {
        let data = &self.data[self.offset..];
        if self.remaining.is_none() {
            let mut lines = data.split_inclusive(|b| *b == b'\n');
            let Some(((header, header_len), (count, count_len))) =
                lines.next().and_then(line).zip(lines.next().and_then(line))
            else {
                return if data.len() > 32 {
                    Err("network")
                } else {
                    Ok(None)
                };
            };
            if header != b"@@@" {
                return Err("network");
            }
            self.remaining = Some(
                parse_number::<usize>(count)
                    .filter(|n| *n <= 100_000)
                    .ok_or("network")?,
            );
            self.offset += header_len + count_len;
        }
        let mut remaining = self.remaining.expect("header parsed");
        let mut lines = self.data[self.offset..].split_inclusive(|b| *b == b'\n');
        while remaining > 0 {
            let (
                Some((call, call_len)),
                Some((description, desc_len)),
                Some((id, id_len)),
                Some((ip, ip_len)),
            ) = (
                lines.next().and_then(line),
                lines.next().and_then(line),
                lines.next().and_then(line),
                lines.next().and_then(line),
            )
            else {
                self.remaining = Some(remaining);
                return if self.data.len() - self.offset > 4096 {
                    Err("network")
                } else {
                    Ok(None)
                };
            };
            self.offset += call_len + desc_len + id_len + ip_len;
            if call == b"." {
                continue;
            }
            remaining -= 1;
            if call == b" " && description.starts_with(b"INCORRECT PASSWORD") {
                self.incorrect_password = true;
            }
            if call != b" " && parse_number::<u32>(id) == Some(node) {
                let ip = std::str::from_utf8(ip)
                    .ok()
                    .and_then(|s| s.trim().parse::<Ipv4Addr>().ok())
                    .ok_or("address")?;
                let call = std::str::from_utf8(call).map_err(|_| "address")?.trim();
                if !peer_address(ip)
                    || call.is_empty()
                    || call.len() > 32
                    || !call.bytes().all(|b| b.is_ascii_graphic())
                {
                    return Err("address");
                }
                self.station = Some((ip, call.to_owned()));
            }
        }
        self.remaining = Some(0);
        let footer = &self.data[self.offset..];
        if footer.len() < 3 {
            return Ok(None);
        }
        if !footer.starts_with(b"+++") {
            return Err("network");
        }
        if self.incorrect_password {
            return Err("rejected");
        }
        self.station.take().map(Some).ok_or("address")
    }
}

fn line(bytes: &[u8]) -> Option<(&[u8], usize)> {
    let width = bytes.len();
    let bytes = bytes.strip_suffix(b"\n")?;
    Some((bytes.strip_suffix(b"\r").unwrap_or(bytes), width))
}

fn parse_number<T: std::str::FromStr>(bytes: &[u8]) -> Option<T> {
    std::str::from_utf8(bytes).ok()?.trim().parse().ok()
}

fn peer_address(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a != 0
        && a < 224
        && !(a == 100 && (64..=127).contains(&b))
        && !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && !(a == 198 && (18..=19).contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    // One 20 ms 800 Hz frame encoded by FFmpeg's libgsm encoder.
    const GSM_FIXTURE: [u8; GSM_BYTES] = [
        0xd3, 0x79, 0xec, 0x29, 0xa2, 0x50, 0x50, 0x62, 0x7d, 0x33, 0x17, 0x1b, 0x5e, 0x03, 0x81,
        0x1d, 0xa9, 0x48, 0xa4, 0xae, 0x61, 0x88, 0xb6, 0x06, 0xd3, 0x6d, 0xea, 0x41, 0xec, 0x0d,
        0xa6, 0xdc, 0x9f,
    ];
    const DIRECTORY: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
    const STATION: Ipv4Addr = Ipv4Addr::new(44, 0, 0, 2);
    const NO_IP: Ipv4Addr = Ipv4Addr::UNSPECIFIED;
    const AUTH: &[u8] = b"N0CALL\n\xac\x16\xdb\xfd\x05\x8e\xcd\xf2\xb2\x85\x1f\x3d\x78\xbc\x3a\x36";

    fn config(proxy_addr: SocketAddr) -> Config<'static> {
        Config {
            proxy_addr,
            proxy_password: "sEcReT",
            directory_addr: DIRECTORY,
            callsign: "n0call",
            directory_password: "Dir-Fixture",
            target_node: 42,
            gsm_library: None,
        }
    }

    #[test]
    fn md5_vectors_and_proxy_digest() {
        assert_eq!(
            md5(b"abc"),
            [
                0x90, 0x01, 0x50, 0x98, 0x3c, 0xd2, 0x4f, 0xb0, 0xd6, 0x96, 0x3f, 0x7d, 0x28, 0xe1,
                0x7f, 0x72
            ]
        );
        assert_eq!(proxy_auth("N0CALL", "sEcReT", b"12345678"), AUTH);
        assert_eq!(
            md5(&[b'a'; 80]),
            [
                0xb1, 0x5a, 0xf9, 0xcd, 0xab, 0xba, 0xea, 0x05, 0x16, 0x86, 0x6a, 0x33, 0xd8, 0xfd,
                0x0f, 0x98
            ]
        );
    }

    #[test]
    fn media_wire_format_and_control() {
        let packet = audio_packet(0x1234);
        assert_eq!(packet.len(), 144);
        assert_eq!(
            &packet[..12],
            &[0xc0, 3, 0x12, 0x34, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            control_packet(&sdes("N0CALL-R")),
            Some(Control::Sdes("N0CALL-R"))
        );
        assert_eq!(control_packet(&BYE), Some(Control::Bye));
        let mut malformed = sdes("N0CALL-R");
        malformed.pop();
        assert_eq!(control_packet(&malformed), None);
    }

    #[test]
    fn explicit_credentials_and_endpoint_are_required() {
        let mut cfg = config("127.0.0.1:8100".parse().unwrap());
        assert!(validate(&cfg).is_ok());
        cfg.proxy_password = " pUbLiC ";
        assert_eq!(validate(&cfg), Err("rejected"));
        cfg.proxy_password = "";
        assert_eq!(validate(&cfg), Err("rejected"));
        cfg.proxy_password = "private";
        cfg.directory_password = "pass\rword";
        assert_eq!(validate(&cfg), Err("rejected"));
        cfg.directory_password = "fixture";
        cfg.callsign = "N0CALL\n";
        assert_eq!(validate(&cfg), Err("address"));
    }

    #[test]
    fn station_list_is_incremental_and_requires_the_footer() {
        let mut list = StationList::default();
        let data = b"@@@\r\n1\n.\nignored\n0\n0.0.0.0\nN0TEST-R\nNode\n42\n44.0.0.2\n+++";
        for &byte in &data[..data.len() - 1] {
            list.append(&[byte]).unwrap();
            assert_eq!(list.find(42).unwrap(), None);
        }
        list.append(b"+").unwrap();
        assert_eq!(list.find(42), Ok(Some((STATION, "N0TEST-R".into()))));

        let mut list = StationList::default();
        list.append(b"@@@\n1\n \nINCORRECT PASSWORD\n0\n0.0.0.0\n+++")
            .unwrap();
        assert_eq!(list.find(42), Err("rejected"));
    }

    fn read_block(socket: &mut TcpStream, kind: u8, ip: Ipv4Addr) -> Vec<u8> {
        let mut header = [0; HEADER];
        socket.read_exact(&mut header).unwrap();
        assert_eq!(header[0], kind);
        assert_eq!(header[1..5], ip.octets());
        let len = u32::from_le_bytes(header[5..].try_into().unwrap()) as usize;
        assert!(len <= MAX_BLOCK);
        let mut body = vec![0; len];
        socket.read_exact(&mut body).unwrap();
        body
    }

    fn write_block(socket: &mut TcpStream, kind: u8, ip: Ipv4Addr, body: &[u8]) {
        let mut bytes = vec![kind];
        bytes.extend(ip.octets());
        bytes.extend((body.len() as u32).to_le_bytes());
        bytes.extend(body);
        // Split the proxy header across writes. The directory reply is also
        // fragmented at the TCP_DATA layer in the complete QSO fixture.
        socket.write_all(&bytes[..3]).unwrap();
        socket.write_all(&bytes[3..]).unwrap();
    }

    fn accept(listener: &TcpListener) -> TcpStream {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket.set_nodelay(true).unwrap();
        socket.write_all(b"123").unwrap();
        thread::sleep(Duration::from_millis(10));
        socket.write_all(b"45678").unwrap();
        let mut auth = vec![0; AUTH.len()];
        socket.read_exact(&mut auth).unwrap();
        assert_eq!(auth, AUTH);
        socket
    }

    fn accept_directory(socket: &mut TcpStream) -> Vec<u8> {
        assert!(read_block(socket, TCP_OPEN, DIRECTORY).is_empty());
        write_block(socket, TCP_STATUS, NO_IP, &[0; 4]);
        read_block(socket, TCP_DATA, NO_IP)
    }

    fn close_directory(socket: &mut TcpStream) {
        assert!(read_block(socket, TCP_CLOSE, NO_IP).is_empty());
        write_block(socket, TCP_CLOSE, NO_IP, b"");
    }

    fn assert_online_command(command: &[u8]) {
        let rest = command
            .strip_prefix(b"lN0CALL\xac\xacDir-Fixture\rONLINE3.38(")
            .unwrap();
        assert_eq!(rest.len(), b"00:00)\rCallslot\r".len());
        assert_eq!(rest[2], b':');
        assert!(rest[..5]
            .iter()
            .enumerate()
            .all(|(i, b)| i == 2 || b.is_ascii_digit()));
        assert_eq!(&rest[5..], b")\rCallslot\r");
    }

    fn fixture_audio(sequence: u16) -> Audio {
        let mut packet = audio_packet(sequence);
        for frame in packet[AUDIO_HEADER..].chunks_exact_mut(GSM_BYTES) {
            frame.copy_from_slice(&GSM_FIXTURE);
        }
        packet
    }

    #[test]
    fn loopback_proxy_directory_qso_and_logout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cfg = config(listener.local_addr().unwrap());
        let fixture = thread::spawn(move || {
            let mut socket = accept(&listener);
            assert_online_command(&accept_directory(&mut socket));
            write_block(&mut socket, TCP_DATA, NO_IP, b"O");
            write_block(&mut socket, TCP_DATA, NO_IP, b"K\r");
            close_directory(&mut socket);

            assert_eq!(accept_directory(&mut socket), b"s");
            write_block(&mut socket, TCP_DATA, NO_IP, b"@@@\n1\nN0TEST-R\nTe");
            write_block(&mut socket, TCP_DATA, NO_IP, b"st\n42\n44.0.0.2\n+");
            write_block(&mut socket, TCP_DATA, NO_IP, b"++\n");
            close_directory(&mut socket);
            let greeting = read_block(&mut socket, UDP_CONTROL, STATION);
            assert_eq!(control_packet(&greeting), Some(Control::Sdes("N0CALL")));

            let incoming = fixture_audio(21);
            write_block(&mut socket, UDP_CONTROL, STATION, &sdes("N0OTHER"));
            write_block(&mut socket, UDP_DATA, STATION, &incoming);
            write_block(&mut socket, UDP_CONTROL, STATION, &sdes("N0TEST-R"));
            write_block(&mut socket, UDP_DATA, DIRECTORY, &incoming);
            write_block(&mut socket, UDP_DATA, STATION, &incoming);
            assert_eq!(
                read_block(&mut socket, UDP_DATA, STATION),
                b"oNDATA\rCallslot\0"
            );
            assert_eq!(
                read_block(&mut socket, UDP_DATA, STATION),
                fixture_audio(22)
            );

            assert_online_command(&accept_directory(&mut socket));
            write_block(&mut socket, TCP_DATA, NO_IP, b"OK");
            close_directory(&mut socket);

            let bye = read_block(&mut socket, UDP_CONTROL, STATION);
            assert_eq!(control_packet(&bye), Some(Control::Bye));
            assert_eq!(
                accept_directory(&mut socket),
                b"lN0CALL\xac\xacDir-Fixture\rOFF-V3.40\rCallslot\r"
            );
            write_block(&mut socket, TCP_DATA, NO_IP, b"OK");
            assert!(read_block(&mut socket, TCP_CLOSE, NO_IP).is_empty());
        });
        let mut session = Session::connect(&cfg).unwrap();
        assert!(matches!(Session::connect(&cfg), Err("busy")));
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut received = Vec::new();
        while received.is_empty() {
            assert!(Instant::now() < deadline);
            received.extend(session.step(Instant::now()).unwrap());
            thread::sleep(Duration::from_millis(2));
        }
        assert!(session.registered && session.online);
        assert_eq!(received, vec![fixture_audio(21)]);
        session
            .proxy
            .queue(UDP_DATA, STATION, &fixture_audio(22))
            .unwrap();
        session.refresh_at = Instant::now();
        loop {
            assert!(Instant::now() < deadline);
            session.step(Instant::now()).unwrap();
            if matches!(session.directory, Directory::Idle) && session.refresh_at > Instant::now() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        session.disconnect();
        assert!(!session.online && !session.registered);
        assert!(Lease::take(cfg.proxy_addr).is_ok());
        fixture.join().unwrap();
    }

    #[test]
    fn proxy_and_directory_rejections_stay_offline() {
        for proxy_rejects in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let cfg = config(listener.local_addr().unwrap());
            let fixture = thread::spawn(move || {
                let mut socket = accept(&listener);
                if proxy_rejects {
                    assert!(read_block(&mut socket, TCP_OPEN, DIRECTORY).is_empty());
                    write_block(&mut socket, SYSTEM, NO_IP, &[1]);
                } else {
                    assert_online_command(&accept_directory(&mut socket));
                    write_block(&mut socket, TCP_DATA, NO_IP, b"NO");
                }
                // Wait for the client to close so the rejection is read before EOF.
                let mut byte = [0];
                assert_eq!(socket.read(&mut byte).unwrap(), 0);
            });
            let mut session = Session::connect(&cfg).unwrap();
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                assert!(Instant::now() < deadline);
                if let Err(detail) = session.step(Instant::now()) {
                    assert_eq!(detail, "rejected");
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
            assert!(!session.registered && !session.online);
            session.proxy.close();
            fixture.join().unwrap();
        }
    }

    #[test]
    #[ignore = "requires libgsm; set CALLSLOT_TEST_LIBGSM to its absolute path if needed"]
    fn libgsm_encodes_and_decodes_echo_link_audio() {
        let path = std::env::var_os("CALLSLOT_TEST_LIBGSM");
        let mut codec = Gsm::load(path.as_deref().map(Path::new)).expect("load libgsm");
        let reference = codec.decode(&fixture_audio(0)).unwrap();
        assert_eq!(reference.len(), 2 * SAMPLES);
        assert!(reference
            .chunks_exact(2)
            .any(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 100));
        let mut pcm = std::array::from_fn(|i| if i % 10 < 5 { 6000 } else { -6000 });
        let encoded = codec.encode(11, &mut pcm);
        assert!(is_gsm(&encoded));
        assert_eq!(&encoded[2..4], &[0, 11]);
        let round_trip = codec.decode(&encoded).unwrap();
        assert!(round_trip
            .chunks_exact(2)
            .any(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 500));
    }
}

fn proxy_auth(callsign: &str, password: &str, nonce: &[u8; 8]) -> Vec<u8> {
    let mut challenge = password.to_ascii_uppercase().into_bytes();
    challenge.extend_from_slice(nonce);
    let mut response = callsign.as_bytes().to_vec();
    response.push(b'\n');
    response.extend_from_slice(&md5(&challenge));
    response
}

// RFC 1321, used solely for the mandatory legacy proxy handshake.
fn md5(input: &[u8]) -> [u8; 16] {
    const ROT: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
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
    let mut padded = input.to_vec();
    padded.push(0x80);
    padded.resize((padded.len() + 8).div_ceil(64) * 64 - 8, 0);
    padded.extend_from_slice(&(input.len() as u64 * 8).to_le_bytes());
    let mut state = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    for block in padded.chunks_exact(64) {
        let words: [u32; 16] = std::array::from_fn(|i| {
            u32::from_le_bytes(block[4 * i..4 * i + 4].try_into().expect("fixed MD5 word"))
        });
        let [mut a, mut b, mut c, mut d] = state;
        for (i, k) in K.into_iter().enumerate() {
            let round = i / 16;
            let (f, word) = match round {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let next = a.wrapping_add(f).wrapping_add(k).wrapping_add(words[word]);
            (a, b, c, d) = (d, b.wrapping_add(next.rotate_left(ROT[round][i % 4])), b, c);
        }
        for (word, addend) in state.iter_mut().zip([a, b, c, d]) {
            *word = word.wrapping_add(addend);
        }
    }
    let mut result = [0; 16];
    for (word, bytes) in state.into_iter().zip(result.chunks_exact_mut(4)) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    result
}

const RR: [u8; 8] = [0xc0, 201, 0, 1, 0, 0, 0, 0];
const BYE: [u8; 24] = [
    0xc0, 201, 0, 1, 0, 0, 0, 0, 0xc1, 203, 0, 3, 0, 0, 0, 0, 7, b'j', b'a', b'n', b'2', b'0',
    b'0', b'2',
];

fn sdes(callsign: &str) -> Vec<u8> {
    let mut packet = RR.to_vec();
    packet.extend_from_slice(&[0xc1, 202, 0, 0, 0, 0, 0, 0]);
    let name = format!("{callsign:<15}Callslot");
    // EchoLink expects the padded callsign in NAME. Omitting PRIV advertises
    // no alternative to the default GSM codec.
    for (kind, value) in [
        (1, "CALLSIGN"),
        (2, name.as_str()),
        (3, "CALLSIGN"),
        (4, "08:30"),
    ] {
        packet.extend_from_slice(&[kind, value.len() as u8]);
        packet.extend_from_slice(value.as_bytes());
    }
    packet.extend_from_slice(&[0, 0]);
    packet.resize(packet.len().next_multiple_of(4), 0);
    let words = ((packet.len() - RR.len()) / 4 - 1) as u16;
    packet[10..12].copy_from_slice(&words.to_be_bytes());
    packet
}

#[derive(Debug, PartialEq, Eq)]
enum Control<'a> {
    Sdes(&'a str),
    Bye,
}

fn control_packet(mut data: &[u8]) -> Option<Control<'_>> {
    let mut control = None;
    while !data.is_empty() {
        let header = data.get(..4)?;
        // SvxLink accepts legacy version 1 as well as EchoLink's version 3.
        if !matches!(header[0] >> 6, 1 | 3) {
            return None;
        }
        let len = (usize::from(u16::from_be_bytes([header[2], header[3]])) + 1) * 4;
        let packet = data.get(..len)?;
        let sources = usize::from(header[0] & 0x1f);
        match header[1] {
            203 if sources != 0 && packet.len() >= 4 + sources * 4 => control = Some(Control::Bye),
            202 if sources != 0 && control != Some(Control::Bye) => {
                if let Some(call) = sdes_callsign(packet.get(8..)?) {
                    control = Some(Control::Sdes(call));
                }
            }
            _ => {}
        }
        data = &data[len..];
    }
    control
}

fn sdes_callsign(mut items: &[u8]) -> Option<&str> {
    let mut callsign = None;
    while let Some((&kind, rest)) = items.split_first() {
        if kind == 0 {
            return callsign;
        }
        let (&len, rest) = rest.split_first()?;
        let (value, tail) = rest.split_at_checked(usize::from(len))?;
        if kind == 2 {
            let end = value
                .iter()
                .position(|b| b.is_ascii_whitespace())
                .unwrap_or(value.len());
            callsign = std::str::from_utf8(&value[..end])
                .ok()
                .filter(|s| !s.is_empty());
        }
        items = tail;
    }
    None
}

fn audio_packet(seq: u16) -> Audio {
    let mut packet = [0; AUDIO_BYTES];
    packet[..2].copy_from_slice(&[0xc0, 3]);
    packet[2..4].copy_from_slice(&seq.to_be_bytes());
    packet
}

fn is_gsm(packet: &Audio) -> bool {
    packet[..2] == [0xc0, 3]
        && packet[AUDIO_HEADER..]
            .chunks_exact(GSM_BYTES)
            .all(|f| f[0] >> 4 == 0xd)
}

type GsmCreate = unsafe extern "C" fn() -> *mut c_void;
type GsmDestroy = unsafe extern "C" fn(*mut c_void);
type GsmEncode = unsafe extern "C" fn(*mut c_void, *mut i16, *mut u8);
type GsmDecode = unsafe extern "C" fn(*mut c_void, *mut u8, *mut i16) -> c_int;

struct Gsm {
    encoder: NonNull<c_void>,
    decoder: NonNull<c_void>,
    destroy: GsmDestroy,
    encode: GsmEncode,
    decode: GsmDecode,
    _library: Library,
}

impl Gsm {
    fn load(path: Option<&Path>) -> Result<Self, Detail> {
        let library = if let Some(path) = path {
            if !path.is_absolute() {
                return Err("vocoder");
            }
            unsafe { Library::new(path) }.map_err(|_| "vocoder")?
        } else {
            let names: &[&str] = if cfg!(windows) {
                &["libgsm.dll", "gsm.dll", "libgsm-1.dll"]
            } else if cfg!(target_os = "macos") {
                &["libgsm.1.dylib", "libgsm.dylib"]
            } else {
                &["libgsm.so.1", "libgsm.so"]
            };
            names
                .iter()
                .find_map(|name| unsafe { Library::new(name).ok() })
                .ok_or("vocoder")?
        };

        // libgsm uses a 160-sample signed short buffer and a 33-byte frame
        // in its default mode. Keep the library loaded until both handles die.
        unsafe {
            let create = *library
                .get::<GsmCreate>(b"gsm_create\0")
                .map_err(|_| "vocoder")?;
            let destroy = *library
                .get::<GsmDestroy>(b"gsm_destroy\0")
                .map_err(|_| "vocoder")?;
            let encode = *library
                .get::<GsmEncode>(b"gsm_encode\0")
                .map_err(|_| "vocoder")?;
            let decode = *library
                .get::<GsmDecode>(b"gsm_decode\0")
                .map_err(|_| "vocoder")?;
            let encoder = NonNull::new(create()).ok_or("vocoder")?;
            let Some(decoder) = NonNull::new(create()) else {
                destroy(encoder.as_ptr());
                return Err("vocoder");
            };
            Ok(Self {
                encoder,
                decoder,
                destroy,
                encode,
                decode,
                _library: library,
            })
        }
    }

    fn encode(&mut self, seq: u16, samples: &mut [i16; SAMPLES]) -> Audio {
        let mut packet = audio_packet(seq);
        for (pcm, frame) in samples
            .chunks_exact_mut(FRAME_SAMPLES)
            .zip(packet[AUDIO_HEADER..].chunks_exact_mut(GSM_BYTES))
        {
            unsafe { (self.encode)(self.encoder.as_ptr(), pcm.as_mut_ptr(), frame.as_mut_ptr()) };
        }
        packet
    }

    fn decode(&mut self, packet: &Audio) -> Option<Vec<u8>> {
        let mut samples = [0i16; SAMPLES];
        for (pcm, frame) in samples
            .chunks_exact_mut(FRAME_SAMPLES)
            .zip(packet[AUDIO_HEADER..].chunks_exact(GSM_BYTES))
        {
            let mut frame: [u8; GSM_BYTES] = frame.try_into().expect("fixed GSM frame size");
            if unsafe { (self.decode)(self.decoder.as_ptr(), frame.as_mut_ptr(), pcm.as_mut_ptr()) }
                != 0
            {
                return None;
            }
        }
        Some(samples.into_iter().flat_map(i16::to_le_bytes).collect())
    }
}

impl Drop for Gsm {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.encoder.as_ptr());
            (self.destroy)(self.decoder.as_ptr());
        }
    }
}
