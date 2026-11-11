//! Nonblocking UDP transport for M17 v2 Codec2 3200 reflector clients.
//!
//! Wire layout and control messages: [M17 Internet Interface].
//! CRC parameters, TYPE bits, and base-40 addresses: [M17 Air Interface],
//! sections 2.6 and 3.2 and appendix A.
//!
//! [M17 Internet Interface]: https://github.com/M17-Project/M17_inet/blob/main/M17%20Internet%20Interface.md
//! [M17 Air Interface]: https://spec.m17project.org/files/M17_spec.pdf

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const CALLSIGN_ALPHABET: &[u8; 40] = b" ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-/.";
const CALLSIGN_LIMIT: u64 = 40u64.pow(9);
const VOICE_MAGIC: &[u8; 4] = b"M17 ";
const VOICE_TYPE: u16 = 0x0005;
// Mask the stream, data type, encryption type and signed-stream bits.
const VOICE_TYPE_MASK: u16 = 0x081f;
const VOICE_LEN: usize = 54;
const CRC_OFFSET: usize = 52;
const END_BIT: u16 = 0x8000;
const CONNECT_RETRY: Duration = Duration::from_secs(1);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
pub struct VoiceFrame {
    /// The decoded destination, or `@ALL` for the broadcast address.
    pub destination: String,
    pub source: String,
    pub stream_id: u16,
    /// The sequence number with the end bit removed.
    pub frame_number: u16,
    pub end: bool,
    /// Two consecutive Codec2 3200 blocks, carrying 40 ms of audio.
    pub payload: [u8; 16],
}

impl VoiceFrame {
    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != VOICE_LEN || !bytes.starts_with(VOICE_MAGIC) {
            return None;
        }
        let voice_type = u16::from_be_bytes(bytes[18..20].try_into().ok()?);
        let received_crc = u16::from_be_bytes(bytes[CRC_OFFSET..].try_into().ok()?);
        if voice_type & VOICE_TYPE_MASK != VOICE_TYPE || crc16(&bytes[..CRC_OFFSET]) != received_crc
        {
            return None;
        }

        let destination = if bytes[6..12] == [0xff; 6] {
            "@ALL".to_owned()
        } else {
            decode_callsign(bytes[6..12].try_into().ok()?)?
        };
        let sequence = u16::from_be_bytes(bytes[34..36].try_into().ok()?);
        Some(Self {
            destination,
            source: decode_callsign(bytes[12..18].try_into().ok()?)?,
            stream_id: u16::from_be_bytes(bytes[4..6].try_into().ok()?),
            frame_number: sequence & !END_BIT,
            end: sequence & END_BIT != 0,
            payload: bytes[36..CRC_OFFSET].try_into().ok()?,
        })
    }
}

enum Link {
    Connecting {
        started: Instant,
        last_conn: Instant,
    },
    Connected {
        last_ping: Instant,
    },
    Disconnecting,
    Closed,
}

pub struct M17Client {
    socket: UdpSocket,
    source: [u8; 6],
    destination: [u8; 6],
    module: u8,
    link: Link,
}

impl M17Client {
    /// Send CONN to a caller-vetted address. Poll until ACKN before sending voice.
    ///
    /// Supply the base reflector callsign (up to eight characters) and an ASCII
    /// module letter `A` through `Z`. Callsign letters are case-insensitive.
    pub fn connect(
        peer: SocketAddr,
        callsign: &str,
        reflector: &str,
        module: u8,
        now: Instant,
    ) -> io::Result<Self> {
        let source = encode_callsign(callsign)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid M17 callsign"))?;
        let reflector = reflector.trim_end_matches(' ');
        if !module.is_ascii_uppercase()
            || reflector.len() > 8
            || encode_callsign(reflector).is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid M17 reflector callsign or module",
            ));
        }
        // Legacy reflectors route by the module letter in the ninth position.
        let destination = encode_callsign(&format!("{reflector:8}{}", char::from(module)))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "invalid M17 destination")
            })?;

        let bind_ip = match peer {
            SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        let socket = UdpSocket::bind(SocketAddr::new(bind_ip, 0))?;
        socket.connect(peer)?;
        socket.set_nonblocking(true)?;
        let client = Self {
            socket,
            source,
            destination,
            module,
            link: Link::Connecting {
                started: now,
                last_conn: now,
            },
        };
        client.send_conn()?;
        Ok(client)
    }

    pub fn is_connected(&self) -> bool {
        matches!(self.link, Link::Connected { .. })
    }

    /// Service incoming control packets and return up to one validated voice frame.
    ///
    /// Call regularly with monotonic time. NACK, remote DISC and link timeouts
    /// close the link and are reported as I/O errors.
    pub fn poll(&mut self, now: Instant) -> io::Result<Option<VoiceFrame>> {
        if matches!(self.link, Link::Closed) {
            return Ok(None);
        }

        // The extra byte keeps a truncated, oversized UDP datagram from looking
        // like an exact-length voice frame. Winsock reports truncation as an error.
        let mut bytes = [0; VOICE_LEN + 1];
        let mut frame = None;
        for _ in 0..32 {
            let size = match self.socket.recv(&mut bytes) {
                Ok(size) => size,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                #[cfg(windows)]
                Err(err) if err.raw_os_error() == Some(10040) => continue, // WSAEMSGSIZE
                Err(err) => return Err(err),
            };
            match (&mut self.link, &bytes[..size]) {
                (Link::Connecting { .. }, b"ACKN") => {
                    self.link = Link::Connected { last_ping: now };
                }
                (Link::Connecting { .. }, b"NACK") => {
                    self.link = Link::Closed;
                    return Err(io::Error::new(io::ErrorKind::ConnectionRefused, "M17 NACK"));
                }
                (Link::Connected { last_ping }, [b'P', b'I', b'N', b'G', call @ ..])
                    if valid_control_callsign(call) =>
                {
                    *last_ping = now;
                    self.send_control(b"PONG")?;
                }
                (Link::Disconnecting, [b'P', b'I', b'N', b'G', call @ ..])
                    if valid_control_callsign(call) =>
                {
                    self.send_control(b"DISC")?;
                }
                (Link::Disconnecting, b"DISC") => {
                    self.link = Link::Closed;
                    return Ok(None);
                }
                (_, [b'D', b'I', b'S', b'C', call @ ..]) if valid_control_callsign(call) => {
                    let closing = matches!(self.link, Link::Disconnecting);
                    self.link = Link::Closed;
                    if closing {
                        return Ok(None);
                    }
                    return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "M17 DISC"));
                }
                (Link::Connected { .. }, datagram) => {
                    frame = VoiceFrame::decode(datagram);
                    if frame.is_some() {
                        break;
                    }
                }
                _ => {}
            }
        }

        match self.link {
            Link::Connecting { started, .. } if now.duration_since(started) >= CONNECT_TIMEOUT => {
                self.link = Link::Closed;
                return Err(io::Error::new(io::ErrorKind::TimedOut, "M17 ACKN timeout"));
            }
            Link::Connecting { started, last_conn }
                if now.duration_since(last_conn) >= CONNECT_RETRY =>
            {
                self.send_conn()?;
                self.link = Link::Connecting {
                    started,
                    last_conn: now,
                };
            }
            Link::Connected { last_ping } if now.duration_since(last_ping) >= KEEPALIVE_TIMEOUT => {
                self.link = Link::Closed;
                return Err(io::Error::new(io::ErrorKind::TimedOut, "M17 PING timeout"));
            }
            _ => {}
        }
        Ok(frame)
    }

    /// Send one voice frame. The caller supplies stream IDs, sequence and pacing.
    pub fn send_voice(
        &self,
        stream_id: u16,
        frame_number: u16,
        end: bool,
        payload: [u8; 16],
    ) -> io::Result<()> {
        if !self.is_connected() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        if frame_number & END_BIT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "M17 frame number exceeds 15 bits",
            ));
        }
        let sequence = if end {
            frame_number | END_BIT
        } else {
            frame_number
        };
        let mut bytes = [0; VOICE_LEN];
        bytes[..4].copy_from_slice(VOICE_MAGIC);
        bytes[4..6].copy_from_slice(&stream_id.to_be_bytes());
        bytes[6..12].copy_from_slice(&self.destination);
        bytes[12..18].copy_from_slice(&self.source);
        bytes[18..20].copy_from_slice(&VOICE_TYPE.to_be_bytes());
        bytes[34..36].copy_from_slice(&sequence.to_be_bytes());
        bytes[36..CRC_OFFSET].copy_from_slice(&payload);
        let crc = crc16(&bytes[..CRC_OFFSET]);
        bytes[CRC_OFFSET..].copy_from_slice(&crc.to_be_bytes());
        self.socket.send(&bytes).map(|_| ())
    }

    /// Send DISC. Further polls can process its acknowledgement or retry on PING.
    pub fn disconnect(&mut self) -> io::Result<()> {
        if matches!(self.link, Link::Closed) {
            return Ok(());
        }
        self.send_control(b"DISC")?;
        self.link = Link::Disconnecting;
        Ok(())
    }

    fn send_conn(&self) -> io::Result<()> {
        let mut bytes = *b"CONN\0\0\0\0\0\0\0";
        bytes[4..10].copy_from_slice(&self.source);
        bytes[10] = self.module;
        self.socket.send(&bytes).map(|_| ())
    }

    fn send_control(&self, tag: &[u8; 4]) -> io::Result<()> {
        let mut bytes = [0; 10];
        bytes[..4].copy_from_slice(tag);
        bytes[4..].copy_from_slice(&self.source);
        self.socket.send(&bytes).map(|_| ())
    }
}

fn encode_callsign(callsign: &str) -> Option<[u8; 6]> {
    if callsign.len() > 9 {
        return None;
    }
    let mut value = 0u64;
    let mut weight = 1;
    for byte in callsign.bytes() {
        let digit = CALLSIGN_ALPHABET
            .iter()
            .position(|&c| c == byte.to_ascii_uppercase())?;
        value += digit as u64 * weight;
        weight *= 40;
    }
    if value == 0 {
        return None;
    }
    value.to_be_bytes()[2..].try_into().ok()
}

fn callsign_value(bytes: &[u8]) -> Option<u64> {
    let address: &[u8; 6] = bytes.try_into().ok()?;
    let value = address
        .iter()
        .fold(0u64, |value, &byte| (value << 8) | u64::from(byte));
    (1..CALLSIGN_LIMIT).contains(&value).then_some(value)
}

fn valid_control_callsign(bytes: &[u8]) -> bool {
    callsign_value(bytes).is_some()
}

fn decode_callsign(bytes: &[u8; 6]) -> Option<String> {
    let mut value = callsign_value(bytes)?;
    let mut callsign = String::with_capacity(9);
    while value != 0 {
        callsign.push(char::from(CALLSIGN_ALPHABET[(value % 40) as usize]));
        value /= 40;
    }
    Some(callsign)
}

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0xffff;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let feedback = if crc & 0x8000 != 0 { 0x5935 } else { 0 };
            crc = (crc << 1) ^ feedback;
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    // Independently assembled from the wire field layout and CRC polynomial.
    const VOICE: [u8; 54] = [
        0x4d, 0x31, 0x37, 0x20, 0x12, 0x34, 0x06, 0x0f, 0x49, 0x0c, 0xfa, 0xed, 0x00, 0x00, 0x00,
        0x9f, 0xdd, 0x51, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x80, 0x42, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08,
        0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x31, 0x88,
    ];
    const CALL: [u8; 6] = [0, 0, 0, 0x9f, 0xdd, 0x51];
    const PAYLOAD: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

    #[test]
    fn spec_vectors() {
        assert_eq!(crc16(b""), 0xffff);
        assert_eq!(crc16(b"A"), 0x206e);
        assert_eq!(crc16(b"123456789"), 0x772b);
        assert_eq!(encode_callsign("AB1CD"), Some(CALL));
        assert_eq!(decode_callsign(&CALL).as_deref(), Some("AB1CD"));
        assert_eq!(
            encode_callsign("........."),
            Some([0xee, 0x6b, 0x27, 0xff, 0xff, 0xff])
        );
        for invalid in ["", "  ", "ABCDEFGHIJ", "AB?CD", "é"] {
            assert_eq!(encode_callsign(invalid), None);
        }
        assert_eq!(decode_callsign(&[0; 6]), None);
        assert_eq!(decode_callsign(&[0xee, 0x6b, 0x28, 0, 0, 0]), None);
    }

    #[test]
    fn voice_validation() {
        let frame = VoiceFrame::decode(&VOICE).unwrap();
        assert_eq!(frame.destination, "M17-XYZ A");
        assert_eq!(frame.source, "AB1CD");
        assert_eq!(frame.stream_id, 0x1234);
        assert_eq!(frame.frame_number, 0x42);
        assert!(frame.end);
        assert_eq!(frame.payload, PAYLOAD);
        assert!(VoiceFrame::decode(&VOICE[..53]).is_none());

        let mut corrupted = VOICE;
        corrupted[36] ^= 1;
        assert!(VoiceFrame::decode(&corrupted).is_none());
        for invalid_type in [0x0004u16, 0x0007, 0x000d, 0x0805] {
            let mut wrong_type = VOICE;
            wrong_type[18..20].copy_from_slice(&invalid_type.to_be_bytes());
            let crc = crc16(&wrong_type[..52]);
            wrong_type[52..].copy_from_slice(&crc.to_be_bytes());
            assert!(VoiceFrame::decode(&wrong_type).is_none());
        }
        let mut bad_source = VOICE;
        bad_source[12..18].fill(0xff);
        let crc = crc16(&bad_source[..52]);
        bad_source[52..].copy_from_slice(&crc.to_be_bytes());
        assert!(VoiceFrame::decode(&bad_source).is_none());

        let mut forwarded = VOICE;
        forwarded[6..12].fill(0xff);
        forwarded[18..20].copy_from_slice(&0x07a5u16.to_be_bytes());
        let crc = crc16(&forwarded[..52]);
        forwarded[52..].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(VoiceFrame::decode(&forwarded).unwrap().destination, "@ALL");
    }

    fn fixture(now: Instant) -> (UdpSocket, M17Client, SocketAddr) {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let client =
            M17Client::connect(server.local_addr().unwrap(), "ab1cd", "M17-XYZ", b'A', now)
                .unwrap();
        let mut buf = [0; 64];
        let (n, addr) = server.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"CONN\x00\x00\x00\x9f\xdd\x51A");
        server.connect(addr).unwrap();
        (server, client, addr)
    }

    fn receive(server: &UdpSocket, expected: &[u8]) {
        let mut buf = [0; 64];
        let n = server.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], expected);
    }

    #[test]
    fn reflector_round_trip() {
        let now = Instant::now();
        let (server, mut client, addr) = fixture(now);
        let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
        stranger.send_to(b"ACKN", addr).unwrap();
        server.send(b"ACKNextra").unwrap();
        assert_eq!(client.poll(now).unwrap(), None);
        assert!(!client.is_connected());
        assert_eq!(
            client.send_voice(1, 0, false, PAYLOAD).unwrap_err().kind(),
            io::ErrorKind::NotConnected
        );

        server.send(b"ACKN").unwrap();
        client.poll(now).unwrap();
        assert!(client.is_connected());
        server.send(b"PING\x00\x00\x00\x00\x00\x01").unwrap();
        let keepalive = now + Duration::from_secs(20);
        client.poll(keepalive).unwrap();
        receive(&server, b"PONG\x00\x00\x00\x9f\xdd\x51");
        assert_eq!(
            client
                .send_voice(1, 0x8000, false, PAYLOAD)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        client.send_voice(0x1234, 0x42, true, PAYLOAD).unwrap();
        receive(&server, &VOICE);

        let mut oversized = VOICE.to_vec();
        oversized.extend_from_slice(&[0; 64]);
        server.send(&oversized).unwrap();
        assert_eq!(client.poll(keepalive).unwrap(), None);
        server.send(&VOICE).unwrap();
        assert_eq!(client.poll(keepalive).unwrap(), VoiceFrame::decode(&VOICE));

        client.disconnect().unwrap();
        assert!(!client.is_connected());
        receive(&server, b"DISC\x00\x00\x00\x9f\xdd\x51");
        server.send(b"PING\x00\x00\x00\x00\x00\x01").unwrap();
        client.poll(keepalive).unwrap();
        receive(&server, b"DISC\x00\x00\x00\x9f\xdd\x51");
        server.send(b"DISC").unwrap();
        assert_eq!(client.poll(keepalive).unwrap(), None);
    }

    #[test]
    fn handshake_retry_and_refusal() {
        let now = Instant::now();
        let (server, mut client, _) = fixture(now);
        let retry = now + Duration::from_secs(1);
        client.poll(retry).unwrap();
        receive(&server, b"CONN\x00\x00\x00\x9f\xdd\x51A");
        server.send(b"NACK").unwrap();
        assert_eq!(
            client.poll(retry).unwrap_err().kind(),
            io::ErrorKind::ConnectionRefused
        );
        assert!(!client.is_connected());
    }

    #[test]
    fn timeouts_and_reflector_disconnect() {
        let now = Instant::now();
        let (_, mut pending, _) = fixture(now);
        assert_eq!(
            pending
                .poll(now + Duration::from_secs(5))
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        let (server, mut linked, _) = fixture(now);
        server.send(b"ACKN").unwrap();
        linked.poll(now).unwrap();
        assert_eq!(
            linked
                .poll(now + Duration::from_secs(30))
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        assert!(!linked.is_connected());

        let (server, mut linked, _) = fixture(now);
        server.send(b"ACKN").unwrap();
        linked.poll(now).unwrap();
        server.send(b"DISC\x00\x00\x00\x00\x00\x01").unwrap();
        assert_eq!(
            linked.poll(now).unwrap_err().kind(),
            io::ErrorKind::ConnectionAborted
        );
        assert!(!linked.is_connected());
    }
}
