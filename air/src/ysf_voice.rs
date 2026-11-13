use crate::session::{public_peer, send_json, send_status};
use crate::vocoder::{ImbeVocoder, Vocoder};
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
    imbe: Option<ImbeVocoder>,
    vw: bool,
    started: Instant,
    last_poll: Instant,
    last_reply: Option<Instant>,
    tx: Option<Transmit>,
    rx: Option<Receive>,
}

enum Transport {
    Ysf {
        poll: [u8; 14],
        close: [u8; 14],
    },
    Fcs {
        poll: [u8; 25],
        info: [u8; 100],
        room: [u8; 8],
    },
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
    pub fn connect(
        host: &str,
        port: u16,
        callsign: &str,
        fcs: bool,
        vw: bool,
        target: &str,
    ) -> Result<Self, &'static str> {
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
            let room = if target.is_empty() {
                FCS_ROOM
            } else {
                target.as_bytes().try_into().map_err(|_| "address")?
            };
            let existing = host.eq_ignore_ascii_case("fcs002.xreflector.net")
                && port == 62500
                && room == FCS_ROOM;
            let protocol = if vw { "fcsvw" } else { "fcs" };
            if !existing && !crate::radio_catalog::allows(protocol, host, port, target) {
                return Err("master");
            }
            Transport::Fcs {
                poll: ysf::fcs_link(&callsign, room).ok_or("address")?,
                info: ysf::fcs_info(0, 0, "AA00AA", "Callslot", 0).ok_or("address")?,
                room: *room,
            }
        } else {
            let ham_village = host.eq_ignore_ascii_case("urf.hamvillage.org") && port == 42000;
            let cq_uk_echo = !vw && host == "81.150.10.62" && port == 42495;
            let protocol = if vw { "ysfvw" } else { "ysf" };
            if !ham_village
                && !cq_uk_echo
                && !crate::radio_catalog::allows(protocol, host, port, "")
            {
                return Err("master");
            }
            Transport::Ysf {
                poll: ysf::ysf_poll(&callsign).ok_or("address")?,
                close: ysf::ysf_unlink(&callsign).ok_or("address")?,
            }
        };
        let codec = Vocoder::load().map_err(|_| "vocoder")?;
        // Older AMBE-only libraries can still open DN links.
        let imbe = ImbeVocoder::load().ok();
        if vw && imbe.is_none() {
            return Err("vocoder");
        }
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
            imbe,
            vw,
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
                    if self.vw {
                        if let Some(codec) = &mut self.imbe {
                            codec.reset();
                        }
                    } else {
                        self.codec.reset();
                    }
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
                    // The socket is connected to the selected reflector. The incoming tag
                    // can identify a gateway instead of repeating the requested room.
                    Some(FcsPacket::Media(media)) => {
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
            Some(FrameKind::VwVoice { words }) if self.imbe.is_some() => {
                if self.rx.is_none() {
                    self.start_rx(source.unwrap_or_default(), now, socket);
                }
                if let Some(rx) = &mut self.rx {
                    rx.last = now;
                    if let Some(callsign) = source.filter(|s| rx.source.is_empty() && !s.is_empty())
                    {
                        rx.source = callsign.to_owned();
                        send_json(
                            socket,
                            &json!({"op":"rx","active":true,"callsign":rx.source}),
                        );
                    }
                }
                if let Some(codec) = &mut self.imbe {
                    let mut pcm = Vec::with_capacity(FRAME_SAMPLES * 2);
                    for word in words.into_iter().flatten() {
                        if let Ok(samples) = codec.decode(&word) {
                            pcm.extend(samples.into_iter().flat_map(i16::to_le_bytes));
                        }
                    }
                    if !pcm.is_empty() {
                        let _ = socket.send(Message::Binary(pcm));
                    }
                }
            }
            Some(FrameKind::Terminator) => self.end_rx(socket),
            _ => {}
        }
        if end {
            self.end_rx(socket);
        }
    }

    fn start_rx(&mut self, source: &str, now: Instant, socket: &mut WebSocket<TcpStream>) {
        self.codec.reset();
        if let Some(codec) = &mut self.imbe {
            codec.reset();
        }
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
            if self.vw {
                ysf_air::vw_header(&self.callsign, end)
            } else {
                ysf_air::header(&self.callsign, end)
            }
        } else if self.vw {
            let codec = self
                .imbe
                .as_mut()
                .ok_or_else(|| io::Error::other("IMBE encoder"))?;
            let mut words = [[0; 11]; 5];
            for word in &mut words {
                let samples = std::array::from_fn(|_| tx.pcm.pop_front().unwrap_or_default());
                *word = codec
                    .encode(&samples)
                    .map_err(|_| io::Error::other("IMBE encoder"))?;
            }
            ysf_air::vw_voice(tx.frame_number, &words)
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
            ysf_air::voice(&self.callsign, tx.frame_number, &words)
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
            Transport::Fcs { room, .. } => {
                let packet = ysf::fcs_media(room, (tx.sequence << 1) | u8::from(end), &frame)
                    .ok_or_else(|| io::Error::other("FCS datagram"))?;
                self.udp.send(&packet)?;
            }
        }
        if tx.due.is_some() && !end {
            tx.frame_number = (tx.frame_number + 1) % 7;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tungstenite::protocol::Role;

    #[test]
    fn vw_pcm_round_trip_through_ysf_and_fcs_loopback() {
        for transport in [
            Transport::Ysf {
                poll: ysf::ysf_poll("N0CALL").unwrap(),
                close: ysf::ysf_unlink("N0CALL").unwrap(),
            },
            Transport::Fcs {
                poll: ysf::fcs_link("N0CALL", FCS_ROOM).unwrap(),
                info: ysf::fcs_info(0, 0, "AA00AA", "Callslot", 0).unwrap(),
                room: *FCS_ROOM,
            },
        ] {
            let reflector = UdpSocket::bind("127.0.0.1:0").unwrap();
            reflector
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
            reflector.connect(udp.local_addr().unwrap()).unwrap();
            udp.connect(reflector.local_addr().unwrap()).unwrap();
            udp.set_nonblocking(true).unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut client = WebSocket::from_raw_socket(client, Role::Client, None);
            let (server, _) = listener.accept().unwrap();
            let mut server = WebSocket::from_raw_socket(server, Role::Server, None);

            let now = Instant::now();
            let mut link = Link {
                udp,
                transport,
                callsign: "N0CALL".into(),
                codec: Vocoder::load().unwrap(),
                imbe: Some(ImbeVocoder::load().unwrap()),
                vw: true,
                started: now,
                last_poll: now,
                last_reply: Some(now),
                tx: None,
                rx: None,
            };
            let tone: [i16; 10] = [0, 5290, 8560, 8560, 5290, 0, -5290, -8560, -8560, -5290];
            let pcm: Vec<u8> = tone
                .into_iter()
                .cycle()
                .take(FRAME_SAMPLES)
                .flat_map(i16::to_le_bytes)
                .collect();
            link.on_text(r#"{"op":"ptt","down":true}"#);
            link.push_pcm(&pcm);
            link.on_text(r#"{"op":"ptt","down":false}"#);

            let mut datagrams = Vec::new();
            for sequence in 0..3 {
                link.send(now + FRAME_PERIOD * sequence).unwrap();
                let mut packet = [0; 155];
                let len = reflector.recv(&mut packet).unwrap();
                datagrams.push(packet[..len].to_vec());
                let (frame, control) = match &link.transport {
                    Transport::Ysf { .. } => {
                        assert_eq!(len, 155);
                        (&packet[35..len], packet[34])
                    }
                    Transport::Fcs { .. } => {
                        assert_eq!(len, 130);
                        (&packet[..120], packet[120])
                    }
                };
                assert_eq!(control, ((sequence as u8) << 1) | u8::from(sequence == 2));
                let frame: &[u8; ysf_air::FRAME_LEN] = frame.try_into().unwrap();
                match sequence {
                    0 => assert_eq!(*frame, ysf_air::vw_header("N0CALL", false).unwrap()),
                    1 => assert!(matches!(
                        ysf_air::decode(frame),
                        Some(FrameKind::VwVoice { .. })
                    )),
                    _ => assert_eq!(*frame, ysf_air::vw_header("N0CALL", true).unwrap()),
                }
            }
            assert!(!link.is_transmitting());

            // The receiver must recognize VW even when its own TX mode is DN.
            link.vw = false;
            for mut packet in datagrams {
                if matches!(link.transport, Transport::Fcs { .. }) {
                    // Incoming FCS frames can carry a gateway tag instead of the room.
                    packet[120] = 0;
                    packet[121..129].copy_from_slice(b"N0CALL  ");
                }
                reflector.send(&packet).unwrap();
            }
            assert_eq!(link.poll(&mut server), None);
            let start: Value =
                serde_json::from_str(client.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(start, json!({"op":"rx","active":true,"callsign":"N0CALL"}));
            let Message::Binary(audio) = client.read().unwrap() else {
                panic!("expected PCM audio");
            };
            assert_eq!(audio.len(), FRAME_SAMPLES * 2);
            assert!(audio
                .chunks_exact(2)
                .any(|s| i16::from_le_bytes([s[0], s[1]]).abs_diff(0) > 200));
            let end: Value =
                serde_json::from_str(client.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(end, json!({"op":"rx","active":false}));
        }
    }
}
