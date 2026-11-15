//! One browser socket and one radio network session.

use crate::aprs;
use crate::browser_ambe::BrowserAmbe;
use crate::dmr::{self, Call, Inbound, Tx};
use crate::dmr_sms;
use crate::dstar;
use crate::echolink;
use crate::geo;
use crate::iax2;
use crate::m17_voice;
use crate::nxdn;
use crate::odtp;
use crate::p25_voice;
use crate::qso_map;
use crate::usage_log::UsageLog;
use crate::vocoder::Vocoder;
use crate::ysf_voice;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use tungstenite::{accept, Message, WebSocket};

const PACE: Duration = Duration::from_millis(60);
const BURST_SAMPLES: usize = 480;
const TX_PREFILL: usize = BURST_SAMPLES * 2;
const SOCKET_POLL: Duration = Duration::from_millis(25);
const TX_POLL: Duration = Duration::from_millis(5);
const LOGIN_WAIT: Duration = Duration::from_secs(8);
const MASTER_WAIT: Duration = Duration::from_secs(30);

enum Wire {
    Homebrew,
    Odtp,
    M17 { reflector: String, module: u8 },
    P25,
    Ysf { fcs: bool, vw: bool },
    Nxdn { ran: u8 },
    Dstar { flavor: &'static str, module: u8 },
    Iax2,
    EchoLink,
}

struct Open {
    wire: Wire,
    browser_ambe: bool,
    host: String,
    port: u16,
    target: String,
    dmr_id: u32,
    essid: u8,
    password: String,
    callsign: String,
    dst: u32,
    slot: u8,
    cc: u8,
    private_call: bool,
    lat: f64,
    lon: f64,
    aprs: Option<aprs::Config>,
}

#[derive(Clone, Copy)]
enum Phase {
    Salt,
    Auth,
    Config,
    Online,
}

impl Phase {
    fn rejection_detail(self) -> &'static str {
        match self {
            Self::Salt => "rejected_id",
            Self::Auth => "rejected_auth",
            Self::Config => "rejected_config",
            Self::Online => "closed",
        }
    }
}

struct Link {
    udp: UdpSocket,
    phase: Phase,
    call: Call,
    callsign: String,
    password: String,
    tx: Tx,
    keyed: bool,
    ending: bool,
    pcm: VecDeque<i16>,
    pending: Option<u8>,
    browser_ambe: Option<BrowserAmbe>,
    last_voice: Instant,
    last_ping: Instant,
    last_master: Instant,
    deadline: Instant,
    playing: Option<Playing>,
    voice_open: bool,
    lat: f64,
    lon: f64,
    burst: Option<Burst>,
    queued_open: Option<u32>,
    scan_dst: Option<u32>,
    sms_rx: dmr_sms::Reassembler,
    sms_tx: Option<SmsTx>,
}

struct SmsTx {
    frames: VecDeque<[u8; 55]>,
    due: Instant,
}

struct Burst {
    dst: u32,
    private_call: bool,
    tx: Tx,
    phase: u8,
    due: Instant,
    arm_reset: bool,
}

struct Playing {
    stream: u32,
    src: u32,
    last: Instant,
}

pub fn serve() -> Result<(), String> {
    let usage_log = std::env::var_os("CALLSLOT_USAGE_LOG")
        .map(|path| {
            UsageLog::open(Path::new(&path))
                .map(Arc::new)
                .map_err(|err| format!("Could not open Callslot usage log: {err}"))
        })
        .transpose()?;
    let bind = std::env::var("CALLSLOT_BIND").unwrap_or_else(|_| "127.0.0.1:8770".to_string());
    let listener =
        TcpListener::bind(&bind).map_err(|err| format!("ws://{bind} is not available: {err}"))?;
    println!("Callslot bridge listening on ws://{bind}");
    let qso = Arc::new(qso_map::Directory::default());
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let usage_log = usage_log.clone();
        let qso = qso.clone();
        thread::spawn(move || {
            let Ok(mut socket) = accept(stream) else {
                return;
            };
            let _ = socket.get_ref().set_read_timeout(Some(SOCKET_POLL));
            let _ = socket.get_ref().set_nodelay(true);
            talk(&mut socket, usage_log.as_deref(), qso.join());
        });
    }
    Ok(())
}

fn talk(socket: &mut WebSocket<TcpStream>, usage_log: Option<&UsageLog>, mut qso: qso_map::Member) {
    let mut live: Option<Live> = None;
    let started = Instant::now();
    let mut marked = Instant::now();
    let mut tx_polling = false;
    loop {
        if marked.elapsed() >= Duration::from_secs(20) {
            if socket.send(Message::Ping(Vec::new())).is_err() {
                break;
            }
            marked = Instant::now();
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if let Some(live) = live.as_mut() {
                    if !qso.command(&text) {
                        if let Some(reply) = live.on_text(&text) {
                            send_json(socket, &reply);
                        }
                    }
                } else if let Some(open) = parse_open(&text) {
                    let kind = match &open.wire {
                        Wire::Homebrew => "homebrew",
                        Wire::Odtp => "odtp",
                        Wire::M17 { .. } => "m17",
                        Wire::P25 => "p25",
                        Wire::Ysf {
                            fcs: true,
                            vw: true,
                        } => "fcs-vw",
                        Wire::Ysf {
                            fcs: false,
                            vw: true,
                        } => "ysf-vw",
                        Wire::Ysf { fcs: true, .. } => "fcs",
                        Wire::Ysf { fcs: false, .. } => "ysf",
                        Wire::Nxdn { .. } => "nxdn",
                        Wire::Dstar { flavor, .. } => flavor,
                        Wire::Iax2 => "iax2",
                        Wire::EchoLink => "echolink",
                    };
                    let browser_ambe = open.browser_ambe;
                    match Live::connect(open) {
                        Ok(ready) => {
                            qso.identify(&ready.callsign, kind);
                            println!(
                                "session {kind} {} -> {}:{}",
                                ready.dmr_id, ready.host, ready.port
                            );
                            if browser_ambe {
                                send_json(
                                    socket,
                                    &serde_json::json!({
                                        "op": "audio", "format": crate::browser_ambe::FORMAT
                                    }),
                                );
                            }
                            send_status(socket, "connecting", "");
                            live = Some(ready);
                        }
                        Err(detail) => {
                            send_status(socket, "fail", detail);
                            return;
                        }
                    }
                }
            }
            Ok(Message::Binary(bytes)) => {
                if let Some(live) = live.as_mut() {
                    live.push_pcm(&bytes);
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

        let Some(live) = live.as_mut() else {
            if started.elapsed() > Duration::from_secs(10) {
                return;
            }
            continue;
        };
        if let Some(detail) = live.poll(socket, usage_log) {
            println!(
                "session {} -> {}:{} ended: {detail}",
                live.dmr_id, live.host, live.port
            );
            send_status(socket, "fail", detail);
            live.disconnect();
            return;
        }
        let transmitting = live.is_transmitting();
        if let Some(snapshot) = qso.poll(live.online_started, transmitting) {
            send_json(socket, &snapshot);
        }
        if transmitting != tx_polling {
            tx_polling = transmitting;
            let timeout = if transmitting { TX_POLL } else { SOCKET_POLL };
            let _ = socket.get_ref().set_read_timeout(Some(timeout));
        }
    }
    if let Some(live) = live.as_mut() {
        live.disconnect();
    }
}

struct Live {
    kind: Kind,
    dmr_id: u32,
    callsign: String,
    host: String,
    port: u16,
    aprs_cfg: Option<aprs::Config>,
    aprs: Option<aprs::Handle>,
    online_started: bool,
}

enum Kind {
    Homebrew(Link, Vocoder),
    Odtp(odtp::Link, Vocoder),
    M17(m17_voice::Link),
    P25(p25_voice::Link),
    Ysf(ysf_voice::Link),
    Nxdn(nxdn::Link),
    Dstar(dstar::Link),
    Iax2(iax2::Link),
    EchoLink(echolink::Link),
}

impl Live {
    fn is_transmitting(&self) -> bool {
        match &self.kind {
            Kind::Homebrew(link, _) => link.keyed || link.burst.is_some() || link.sms_tx.is_some(),
            Kind::Odtp(link, _) => link.is_transmitting(),
            Kind::M17(link) => link.is_transmitting(),
            Kind::P25(link) => link.is_transmitting(),
            Kind::Ysf(link) => link.is_transmitting(),
            Kind::Nxdn(link) => link.is_transmitting(),
            Kind::Dstar(link) => link.is_transmitting(),
            Kind::Iax2(link) => link.is_transmitting(),
            Kind::EchoLink(link) => link.is_transmitting(),
        }
    }

    fn connect(open: Open) -> Result<Self, &'static str> {
        let dmr_id = open.dmr_id;
        let host = open.host.clone();
        let port = open.port;
        let kind = match &open.wire {
            Wire::Homebrew => {
                let codec = Vocoder::load().map_err(|_| "vocoder")?;
                Kind::Homebrew(Link::connect(&open)?, codec)
            }
            Wire::Odtp => {
                let codec = Vocoder::load().map_err(|_| "vocoder")?;
                Kind::Odtp(
                    odtp::Link::connect(&odtp::Open {
                        host: open.host.clone(),
                        port: open.port,
                        dmr_id: open.dmr_id,
                        callsign: open.callsign.clone(),
                        password: open.password.clone(),
                        dst: open.dst,
                        private_call: open.private_call,
                        browser_ambe: open.browser_ambe,
                    })?,
                    codec,
                )
            }
            Wire::M17 { reflector, module } => Kind::M17(m17_voice::Link::connect(
                &host,
                port,
                &open.callsign,
                reflector,
                *module,
            )?),
            Wire::P25 => Kind::P25(p25_voice::Link::connect(
                &host,
                port,
                &open.callsign,
                dmr_id,
                open.dst,
            )?),
            Wire::Ysf { fcs, vw } => Kind::Ysf(ysf_voice::Link::connect(
                &host,
                port,
                &open.callsign,
                *fcs,
                *vw,
                &open.target,
            )?),
            Wire::Nxdn { ran } => Kind::Nxdn(nxdn::Link::connect(
                &host,
                port,
                &open.callsign,
                dmr_id,
                open.dst,
                *ran,
            )?),
            Wire::Dstar { flavor, module } => {
                let (allowed_port, reflector) = match *flavor {
                    "ref" => (20001, "REF478"),
                    "xrf" => (30001, "XRF478"),
                    _ => (30051, "DCS478"),
                };
                let requested = if open.target.is_empty() {
                    reflector
                } else {
                    &open.target
                };
                let existing = host.eq_ignore_ascii_case("urf.hamvillage.org")
                    && port == allowed_port
                    && requested == reflector;
                if !existing && !crate::radio_catalog::allows(flavor, &host, port, requested) {
                    return Err("master");
                }
                Kind::Dstar(dstar::Link::connect(
                    &host,
                    port,
                    &open.callsign,
                    requested,
                    *module,
                    flavor,
                )?)
            }
            Wire::Iax2 => {
                let token = std::env::var("CALLSLOT_IAX2_ACCESS_TOKEN").map_err(|_| "master")?;
                let difference = Sha256::digest(token.as_bytes())
                    .into_iter()
                    .zip(Sha256::digest(open.password.as_bytes()))
                    .fold(0u8, |different, (expected, actual)| {
                        different | (expected ^ actual)
                    });
                if token.len() < 24 || difference != 0 {
                    return Err("rejected_auth");
                }
                Kind::Iax2(iax2::Link::connect(&host, port, &open.callsign, open.dst)?)
            }
            Wire::EchoLink => {
                let proxy = std::env::var("CALLSLOT_ECHOLINK_PROXY").map_err(|_| "master")?;
                let proxy_addr = proxy.parse().map_err(|_| "master")?;
                let proxy_password =
                    std::env::var("CALLSLOT_ECHOLINK_PROXY_PASSWORD").map_err(|_| "master")?;
                let directory =
                    std::env::var("CALLSLOT_ECHOLINK_DIRECTORY").map_err(|_| "master")?;
                let directory_addr = directory.parse().map_err(|_| "master")?;
                if !routable(IpAddr::V4(directory_addr)) {
                    return Err("master");
                }
                Kind::EchoLink(echolink::Link::connect(echolink::Config {
                    proxy_addr,
                    proxy_password: &proxy_password,
                    directory_addr,
                    callsign: &open.callsign,
                    directory_password: &open.password,
                    target_node: open.dst,
                    gsm_library: None,
                })?)
            }
        };
        Ok(Self {
            kind,
            dmr_id,
            callsign: open.callsign,
            host,
            port,
            aprs_cfg: open.aprs,
            aprs: None,
            online_started: false,
        })
    }

    fn on_text(&mut self, text: &str) -> Option<serde_json::Value> {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
            if value.get("op").and_then(|item| item.as_str()) == Some("aprs") {
                return self.on_aprs(&value);
            }
        }
        match &mut self.kind {
            Kind::Homebrew(link, _) => link.on_text(text),
            Kind::Odtp(link, _) => link.on_text(text),
            Kind::M17(link) => {
                link.on_text(text);
                None
            }
            Kind::P25(link) => {
                link.on_text(text);
                None
            }
            Kind::Ysf(link) => {
                link.on_text(text);
                None
            }
            Kind::Nxdn(link) => {
                link.on_text(text);
                None
            }
            Kind::Dstar(link) => {
                link.on_text(text);
                None
            }
            Kind::Iax2(link) => {
                link.on_text(text);
                None
            }
            Kind::EchoLink(link) => {
                link.on_text(text);
                None
            }
        }
    }

    fn on_aprs(&mut self, value: &serde_json::Value) -> Option<serde_json::Value> {
        let to = value
            .get("to")
            .and_then(|item| item.as_str())
            .unwrap_or("")
            .to_string();
        let text = value
            .get("text")
            .and_then(|item| item.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(aprs) = self.aprs.as_ref() {
            aprs.send_message(to, text);
            None
        } else {
            Some(serde_json::json!({"op":"aprs","state":"message","ok":false,"detail":"offline"}))
        }
    }

    fn push_pcm(&mut self, bytes: &[u8]) {
        match &mut self.kind {
            Kind::Homebrew(link, _) => link.push_pcm(bytes),
            Kind::Odtp(link, _) => link.push_pcm(bytes),
            Kind::M17(link) => link.push_pcm(bytes),
            Kind::P25(link) => link.push_pcm(bytes),
            Kind::Ysf(link) => link.push_pcm(bytes),
            Kind::Nxdn(link) => link.push_pcm(bytes),
            Kind::Dstar(link) => link.push_pcm(bytes),
            Kind::Iax2(link) => link.push_pcm(bytes),
            Kind::EchoLink(link) => link.push_pcm(bytes),
        }
    }

    fn poll(
        &mut self,
        socket: &mut WebSocket<TcpStream>,
        usage_log: Option<&UsageLog>,
    ) -> Option<&'static str> {
        let detail = match &mut self.kind {
            Kind::Homebrew(link, vocoder) => link.poll(vocoder, socket),
            Kind::Odtp(link, vocoder) => link.poll(vocoder, socket),
            Kind::M17(link) => link.poll(socket),
            Kind::P25(link) => link.poll(socket),
            Kind::Ysf(link) => link.poll(socket),
            Kind::Nxdn(link) => link.poll(socket),
            Kind::Dstar(link) => link.poll(socket),
            Kind::Iax2(link) => link.poll(socket),
            Kind::EchoLink(link) => link.poll(socket),
        };
        if detail.is_some() {
            return detail;
        }
        let online = match &self.kind {
            Kind::Homebrew(link, _) => link.is_online(),
            Kind::Odtp(link, _) => link.is_online(),
            Kind::M17(link) => link.is_online(),
            Kind::P25(link) => link.is_online(),
            Kind::Ysf(link) => link.is_online(),
            Kind::Nxdn(link) => link.is_online(),
            Kind::Dstar(link) => link.is_online(),
            Kind::Iax2(link) => link.is_online(),
            Kind::EchoLink(link) => link.is_online(),
        };
        if online && !self.online_started {
            self.online_started = true;
            if let Some(log) = usage_log {
                if let Err(err) = log.record(SystemTime::now(), &self.callsign) {
                    eprintln!("Could not append to Callslot usage log: {err}");
                }
            }
            if let Some(cfg) = self.aprs_cfg.take() {
                self.aprs = Some(aprs::Handle::start(cfg));
            }
        }
        if let Some(aprs) = self.aprs.as_ref() {
            while let Some(event) = aprs.poll() {
                send_json(socket, &event);
            }
        }
        None
    }

    fn disconnect(&mut self) {
        if let Some(aprs) = self.aprs.take() {
            drop(aprs);
        }
        match &mut self.kind {
            Kind::Homebrew(link, _) => link.disconnect(),
            Kind::Odtp(link, _) => link.disconnect(),
            Kind::M17(link) => link.disconnect(),
            Kind::P25(link) => link.disconnect(),
            Kind::Ysf(link) => link.disconnect(),
            Kind::Nxdn(link) => link.disconnect(),
            Kind::Dstar(link) => link.disconnect(),
            Kind::Iax2(link) => link.disconnect(),
            Kind::EchoLink(link) => link.disconnect(),
        }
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
            ending: false,
            pcm: VecDeque::new(),
            pending: None,
            browser_ambe: open.browser_ambe.then(BrowserAmbe::default),
            last_voice: now,
            last_ping: now,
            last_master: now,
            deadline: now + LOGIN_WAIT,
            playing: None,
            voice_open: false,
            lat: open.lat,
            lon: open.lon,
            burst: None,
            queued_open: None,
            scan_dst: None,
            sms_rx: dmr_sms::Reassembler::default(),
            sms_tx: None,
        })
    }

    fn is_online(&self) -> bool {
        matches!(self.phase, Phase::Online)
    }

    fn on_text(&mut self, text: &str) -> Option<serde_json::Value> {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return None;
        };
        match value.get("op").and_then(|item| item.as_str()) {
            Some("sms") => {
                let queued = self.queue_sms(&value);
                Some(
                    serde_json::json!({"op":"sms","state":if queued { "queued" } else { "failed" }}),
                )
            }
            Some("ptt") => {
                let down = value
                    .get("down")
                    .and_then(|item| item.as_bool())
                    .unwrap_or(false);
                self.set_ptt(down);
                None
            }
            Some("tune") => {
                if let Some(dst) = value.get("dst").and_then(|item| item.as_u64()) {
                    self.call.dst = dst as u32;
                }
                if let Some(private_call) = value.get("private").and_then(|item| item.as_bool()) {
                    self.call.private_call = private_call;
                }
                None
            }
            Some("scan") => {
                self.scan_dst = value["dst"]
                    .as_u64()
                    .and_then(|dst| u32::try_from(dst).ok())
                    .filter(|dst| (1..=0xFF_FFFF).contains(dst));
                None
            }
            Some("burst") => {
                let dst = value.get("dst").and_then(|item| item.as_u64()).unwrap_or(0) as u32;
                let private_call = value
                    .get("private")
                    .and_then(|item| item.as_bool())
                    .unwrap_or(false);
                let why = value
                    .get("why")
                    .and_then(|item| item.as_str())
                    .unwrap_or("");
                let valid = (1..=0xFF_FFFF).contains(&dst);
                let ok = if valid
                    && why == "open"
                    && !private_call
                    && self.burst.is_some()
                    && !self.keyed
                {
                    self.queued_open = Some(dst);
                    true
                } else {
                    valid && self.start_burst(dst, private_call)
                };
                Some(serde_json::json!({"op":"burst","ok":ok,"dst":dst,"why":why}))
            }
            _ => None,
        }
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
        if matches!(self.phase, Phase::Online) && self.last_ping.elapsed() >= Duration::from_secs(5)
        {
            let mut ping = Vec::with_capacity(11);
            ping.extend_from_slice(b"RPTPING");
            ping.extend_from_slice(&self.call.repeater.to_be_bytes());
            let _ = self.udp.send(&ping);
            self.last_ping = Instant::now();
        }
        if matches!(self.phase, Phase::Online) {
            if self.sms_tx.is_some() {
                self.pace_sms(socket);
            } else {
                self.pace(vocoder);
            }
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
            return Some(self.phase.rejection_detail());
        }
        if starts(buf, b"RPTACK") {
            return self.on_ack(buf, socket);
        }
        if matches!(self.phase, Phase::Online) {
            if buf.len() == 55 && starts(buf, b"DMRD") && matches!(buf[15] & 0x3f, 0x26 | 0x27) {
                if let Ok(Some(sms)) = self.sms_rx.push(buf) {
                    if sms.private_call && sms.dst == self.call.src {
                        send_json(
                            socket,
                            &serde_json::json!({"op":"sms","state":"rx","src":sms.src,"text":sms.text}),
                        );
                    }
                }
                return None;
            }
            self.on_dmrd(buf, vocoder, socket);
        }
        None
    }

    fn on_ack(&mut self, buf: &[u8], socket: &mut WebSocket<TcpStream>) -> Option<&'static str> {
        match self.phase {
            Phase::Salt => {
                if buf.len() < 10 {
                    return Some("invalid_challenge");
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
                let packet = config_packet(self.call.repeater, &self.callsign, self.lat, self.lon);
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
                if src == self.call.src
                    || self.keyed
                    || self.scan_dst.is_some_and(|wanted| wanted != dst)
                {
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
                if self.browser_ambe.is_some() {
                    let _ = socket.send(Message::Binary(ambe.to_vec()));
                    return;
                }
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
        if !matches!(self.phase, Phase::Online) || self.sms_tx.is_some() {
            return;
        }
        if down && self.keyed {
            self.ending = false;
            return;
        }
        if down {
            self.cancel_burst();
            self.scan_dst = None;
            self.keyed = true;
            self.pcm.clear();
            self.pending = None;
            if let Some(queue) = &mut self.browser_ambe {
                queue.clear();
            }
            self.tx = Tx::default();
            self.voice_open = false;
        } else if self.keyed {
            self.ending = true;
        }
    }

    fn push_pcm(&mut self, bytes: &[u8]) {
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

    fn pace(&mut self, vocoder: &Vocoder) {
        if self.burst.is_some() && !self.keyed {
            self.service_burst(vocoder);
            return;
        }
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
            let header = self.tx.header(&self.call);
            let _ = self.udp.send(&header);
            self.last_voice = Instant::now();
            return;
        }
        if self.last_voice.elapsed() < PACE {
            return;
        }
        if self.ending && empty {
            let end = self.tx.terminator(&self.call);
            let _ = self.udp.send(&end);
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
        let packet = self.tx.voice(&self.call, &word);
        let _ = self.udp.send(&packet);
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

    fn start_burst(&mut self, dst: u32, private_call: bool) -> bool {
        if !matches!(self.phase, Phase::Online)
            || self.keyed
            || self.burst.is_some()
            || self.sms_tx.is_some()
        {
            return false;
        }
        let call = Call {
            dst,
            private_call,
            src: self.call.src,
            repeater: self.call.repeater,
            slot: self.call.slot,
            cc: self.call.cc,
        };
        let mut tx = Tx::default();
        let header = tx.header(&call);
        if self.udp.send(&header).is_err() {
            return false;
        }
        self.burst = Some(Burst {
            dst,
            private_call,
            tx,
            phase: 1,
            due: Instant::now() + PACE,
            arm_reset: true,
        });
        true
    }

    fn queue_sms(&mut self, value: &serde_json::Value) -> bool {
        use std::hash::BuildHasher;
        if !self.is_online()
            || self.keyed
            || self.burst.is_some()
            || self.playing.is_some()
            || self.sms_tx.is_some()
        {
            return false;
        }
        let Some(dst) = value["dst"]
            .as_u64()
            .and_then(|dst| u32::try_from(dst).ok())
        else {
            return false;
        };
        let Some(text) = value["text"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
        else {
            return false;
        };
        let call = Call {
            dst,
            private_call: true,
            ..self.call.clone()
        };
        let stream =
            (std::collections::hash_map::RandomState::new().hash_one(Instant::now()) as u32).max(1);
        let Ok(frames) = dmr_sms::encode(&call, stream, 0, text) else {
            return false;
        };
        self.sms_tx = Some(SmsTx {
            frames: frames.into(),
            due: Instant::now(),
        });
        true
    }

    fn pace_sms(&mut self, socket: &mut WebSocket<TcpStream>) {
        let Some(tx) = self.sms_tx.as_mut().filter(|tx| Instant::now() >= tx.due) else {
            return;
        };
        let Some(frame) = tx.frames.front() else {
            return;
        };
        let result = self.udp.send(frame);
        if result
            .as_ref()
            .is_err_and(|err| err.kind() == ErrorKind::WouldBlock)
        {
            return;
        }
        tx.frames.pop_front();
        tx.due = Instant::now() + PACE;
        if result.is_err() || tx.frames.is_empty() {
            self.sms_tx = None;
            send_json(
                socket,
                &serde_json::json!({"op":"sms","state":if result.is_ok() { "sent" } else { "failed" }}),
            );
        }
    }

    fn service_burst(&mut self, vocoder: &Vocoder) {
        let phase = match self.burst.as_ref() {
            Some(burst) if Instant::now() >= burst.due => burst.phase,
            _ => return,
        };
        let call = Call {
            dst: self.burst.as_ref().unwrap().dst,
            private_call: self.burst.as_ref().unwrap().private_call,
            src: self.call.src,
            repeater: self.call.repeater,
            slot: self.call.slot,
            cc: self.call.cc,
        };
        if phase < 3 {
            if self.burst.as_ref().is_some_and(|burst| burst.arm_reset) {
                vocoder.reset();
                if let Some(burst) = self.burst.as_mut() {
                    burst.arm_reset = false;
                }
            }
            let mut word = [0u8; 27];
            for index in 0..3 {
                let frame = [0i16; 160];
                let encoded = vocoder.encode(&frame).unwrap_or([0u8; 9]);
                word[index * 9..index * 9 + 9].copy_from_slice(&encoded);
            }
            let packet = {
                let burst = self.burst.as_mut().unwrap();
                let voice = burst.tx.voice(&call, &word);
                burst.phase = burst.phase.saturating_add(1);
                burst.due = Instant::now() + PACE;
                voice
            };
            let _ = self.udp.send(&packet);
            return;
        }
        let end = {
            let burst = self.burst.as_mut().unwrap();
            burst.tx.terminator(&call)
        };
        self.burst = None;
        let _ = self.udp.send(&end);
        if let Some(dst) = self.queued_open.take() {
            self.start_burst(dst, false);
        }
    }

    fn cancel_burst(&mut self) {
        self.queued_open = None;
        let Some(mut burst) = self.burst.take() else {
            return;
        };
        let call = Call {
            dst: burst.dst,
            private_call: burst.private_call,
            src: self.call.src,
            repeater: self.call.repeater,
            slot: self.call.slot,
            cc: self.call.cc,
        };
        let end = burst.tx.terminator(&call);
        let _ = self.udp.send(&end);
    }

    fn disconnect(&mut self) {
        self.cancel_burst();
        if self.voice_open {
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

fn config_packet(repeater: u32, callsign: &str, lat: f64, lon: f64) -> Vec<u8> {
    let mut body = String::with_capacity(294);
    body.push_str(&fit(&callsign.to_ascii_uppercase(), 8));
    body.push_str(&format!(
        "{:09}{:09}{:02}{:02}",
        433_000_000, 433_000_000, 1, 1
    ));
    body.push_str(&fixed_coord(lat, 8));
    body.push_str(&fixed_coord(lon, 9));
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

fn fixed_coord(value: f64, width: usize) -> String {
    let value = if value.is_finite() { value } else { 0.0 };
    let mut prec = 6usize;
    let mut text = format!("{value:.prec$}");
    while text.len() > width && prec > 0 {
        prec -= 1;
        text = format!("{value:.prec$}");
    }
    if text.len() > width {
        text.chars().take(width).collect()
    } else {
        format!("{text:>width$}")
    }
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
    use super::Phase;
    use super::{config_packet, host_allowed, parse_open, public_peer, routable, split_endpoint};
    use crate::geo;
    use std::net::{IpAddr, SocketAddr};

    #[test]
    fn login_rejection_reports_the_stage() {
        assert_eq!(Phase::Salt.rejection_detail(), "rejected_id");
        assert_eq!(Phase::Auth.rejection_detail(), "rejected_auth");
        assert_eq!(Phase::Config.rejection_detail(), "rejected_config");
        assert_eq!(Phase::Online.rejection_detail(), "closed");
    }

    #[test]
    fn repeater_config_is_302_bytes() {
        let packet = config_packet(2_220_001, "IU1TEST", 0.0, 0.0);
        assert_eq!(packet.len(), 302);
        assert_eq!(&packet[..4], b"RPTC");
        assert!(packet[8..].windows(7).any(|window| window == b"IU1TEST"));
        let body = String::from_utf8_lossy(&packet[8..]);
        assert!(body.contains("0.000000"));
        assert!(body.contains(" 0.000000"));
    }

    #[test]
    fn repeater_config_uses_the_locator_centre() {
        let (lat, lon) = geo::locator_center("JN45").unwrap();
        let packet = config_packet(2_220_001, "IU1TEST", lat, lon);
        assert_eq!(packet.len(), 302);
        let body = String::from_utf8_lossy(&packet[8..]);
        assert!(body.contains("45.50000"), "{body}");
        assert!(body.contains(" 9.000000"), "{body}");
    }

    #[test]
    fn unlink_burst_is_a_dmrd_to_tg_4000() {
        let call = crate::dmr::Call {
            src: 2_220_001,
            dst: 4000,
            repeater: 2_220_001,
            slot: 2,
            cc: 1,
            private_call: false,
        };
        let mut tx = crate::dmr::Tx::default();
        let header = tx.header(&call);
        let voice = tx.voice(&call, &[0u8; 27]);
        let end = tx.terminator(&call);
        for packet in [&header, &voice, &end] {
            assert_eq!(&packet[..4], b"DMRD");
            assert_eq!(
                u32::from_be_bytes([0, packet[8], packet[9], packet[10]]),
                4000
            );
        }
        assert_ne!(header[15] & 0x20, 0);
        assert_eq!(end[15] & 0x0F, 2);
    }

    #[test]
    fn only_known_master_names_are_accepted() {
        assert!(host_allowed("2222.master.brandmeister.network"));
        assert!(host_allowed("tgif.network"));
        assert!(host_allowed("ipsc2-dl-hotspot.xreflector.net"));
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

        let open = parse_open(r#"{"op":"open","host":"44.135.169.1:62030","dmr_id":0}"#).unwrap();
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

pub(crate) fn host_allowed(host: &str) -> bool {
    let Some(host) = normalize_host(host) else {
        return false;
    };
    if host.parse::<IpAddr>().is_ok() {
        return literal_ip(&host).is_some();
    }
    master_suffixes()
        .iter()
        .any(|suffix| host == suffix.as_str() || host.ends_with(&format!(".{suffix}")))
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
        .unwrap_or_else(|_| {
            "brandmeister.network,tgif.network,ipsc2.net,opendmr.net,xreflector.net".to_string()
        })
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

pub(crate) fn public_peer(host: &str, port: u16) -> Option<SocketAddr> {
    let host = normalize_host(host)?;
    if host.parse::<IpAddr>().is_ok() {
        return literal_ip(&host).map(|ip| SocketAddr::new(ip, port));
    }
    format!("{host}:{port}")
        .to_socket_addrs()
        .ok()?
        .find(|addr| routable(addr.ip()))
}

pub(crate) fn routable(ip: IpAddr) -> bool {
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
    let port = value
        .get("port")
        .and_then(|item| item.as_u64())
        .unwrap_or(62030);
    if !(1..=65535).contains(&port) {
        return None;
    }
    let (host, port) = split_endpoint(host, port as u16);
    let locator = value
        .get("locator")
        .and_then(|item| item.as_str())
        .unwrap_or("");
    let (lat, lon) = geo::locator_center(locator).unwrap_or((0.0, 0.0));
    let wire = match value["proto"].as_str() {
        Some("odtp") => Wire::Odtp,
        Some("p25") => Wire::P25,
        Some("iax2") => Wire::Iax2,
        Some("echolink") => Wire::EchoLink,
        Some("ref" | "xrf" | "dcs") => {
            let flavor = match value["proto"].as_str()? {
                "ref" => "ref",
                "xrf" => "xrf",
                _ => "dcs",
            };
            let [module] = value["module"].as_str()?.as_bytes() else {
                return None;
            };
            if !module.is_ascii_uppercase() {
                return None;
            }
            Wire::Dstar {
                flavor,
                module: *module,
            }
        }
        Some("ysf" | "ysfvw" | "fcs" | "fcsvw") => {
            let proto = value["proto"].as_str()?;
            Wire::Ysf {
                fcs: proto.starts_with("fcs"),
                vw: proto.ends_with("vw"),
            }
        }
        Some("nxdn") => Wire::Nxdn {
            ran: value["ran"]
                .as_u64()
                .and_then(|ran| u8::try_from(ran).ok())
                .filter(|&ran| ran <= 63)?,
        },
        Some("m17") => {
            let module = value["module"].as_str()?.as_bytes();
            if module.len() != 1 || !module[0].is_ascii_uppercase() {
                return None;
            }
            Wire::M17 {
                reflector: value["reflector"].as_str()?.to_owned(),
                module: module[0],
            }
        }
        _ => Wire::Homebrew,
    };
    let aprs = value
        .get("aprs")
        .filter(|item| {
            item.get("on")
                .and_then(|flag| flag.as_bool())
                .unwrap_or(false)
        })
        .and_then(|item| {
            let minutes = item
                .get("minutes")
                .and_then(|value| value.as_u64())
                .unwrap_or(5);
            aprs::Config::new(
                item.get("callsign")
                    .and_then(|value| value.as_str())
                    .unwrap_or(""),
                item.get("ssid")
                    .and_then(|value| value.as_i64())
                    .unwrap_or(0) as i8,
                item.get("passcode")
                    .and_then(|value| value.as_str())
                    .unwrap_or(""),
                item.get("comment")
                    .and_then(|value| value.as_str())
                    .unwrap_or(""),
                item.get("icon")
                    .and_then(|value| value.as_str())
                    .unwrap_or("mic"),
                lat,
                lon,
                Duration::from_secs(minutes.clamp(1, 60) * 60),
            )
        });
    let browser_ambe = matches!(wire, Wire::Homebrew | Wire::Odtp)
        && value["audio"].as_str() == Some(crate::browser_ambe::FORMAT);
    Some(Open {
        wire,
        browser_ambe,
        host,
        port,
        target: value["target"].as_str().unwrap_or_default().to_owned(),
        lat,
        lon,
        aprs,
        dmr_id: match value["dmr_id"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
        {
            Some(id) => id,
            None if matches!(
                value["proto"].as_str(),
                Some(
                    "m17"
                        | "ysf"
                        | "fcs"
                        | "ysfvw"
                        | "fcsvw"
                        | "ref"
                        | "xrf"
                        | "dcs"
                        | "iax2"
                        | "echolink"
                )
            ) =>
            {
                0
            }
            None => return None,
        },
        essid: value
            .get("essid")
            .and_then(|item| item.as_u64())
            .unwrap_or(0) as u8,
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
        dst: value
            .get("dst")
            .and_then(|item| item.as_u64())
            .unwrap_or(91) as u32,
        slot: value
            .get("slot")
            .and_then(|item| item.as_u64())
            .unwrap_or(2) as u8,
        cc: value.get("cc").and_then(|item| item.as_u64()).unwrap_or(1) as u8,
        private_call: value
            .get("private")
            .and_then(|item| item.as_bool())
            .unwrap_or(false),
    })
}

pub(crate) fn send_status(socket: &mut WebSocket<TcpStream>, state: &str, detail: &str) {
    send_json(
        socket,
        &serde_json::json!({ "op": "status", "state": state, "detail": detail }),
    );
}

pub(crate) fn send_json(socket: &mut WebSocket<TcpStream>, value: &serde_json::Value) {
    let annotated = crate::dmr_directory::annotate(value);
    if let Ok(text) = serde_json::to_string(annotated.as_ref().unwrap_or(value)) {
        let _ = socket.send(Message::Text(text));
    }
}
