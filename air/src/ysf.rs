// SPDX-License-Identifier: GPL-2.0-or-later
//! Datagram framing for YSF reflectors and FCS rooms, and YSF V/D Mode 2 voice words.
//!
//! The 120-byte Fusion frame includes sync, FICH and payload. The UDP
//! wrappers carry it verbatim. The caller owns peer checks and link state.

pub const FRAME_LEN: usize = 120;

#[derive(Debug, PartialEq, Eq)]
pub struct YsfMedia<'a> {
    pub via: [u8; 10],
    pub source: [u8; 10],
    pub destination: [u8; 10],
    pub sequence: u8,
    pub end: bool,
    pub frame: &'a [u8; FRAME_LEN],
}

#[derive(Debug, PartialEq, Eq)]
pub enum YsfPacket<'a> {
    Poll([u8; 10]),
    Unlink([u8; 10]),
    Media(YsfMedia<'a>),
}

// https://github.com/nostar/DroidStar/blob/main/ysf.cpp#L287-L338
pub fn ysf_poll(callsign: &str) -> Option<[u8; 14]> {
    ysf_control(b"YSFP", callsign)
}

pub fn ysf_unlink(callsign: &str) -> Option<[u8; 14]> {
    ysf_control(b"YSFU", callsign)
}

fn ysf_control(magic: &[u8; 4], callsign: &str) -> Option<[u8; 14]> {
    let mut packet = [0; 14];
    packet[..4].copy_from_slice(magic);
    packet[4..].copy_from_slice(&ascii_field::<10>(callsign)?);
    Some(packet)
}

// https://github.com/nostar/DroidStar/blob/main/ysf.cpp#L784-L867
pub fn ysf_media(
    via: &str,
    source: &str,
    destination: &str,
    sequence: u8,
    end: bool,
    frame: &[u8; FRAME_LEN],
) -> Option<[u8; 155]> {
    let mut packet = [0; 155];
    packet[..4].copy_from_slice(b"YSFD");
    packet[4..14].copy_from_slice(&ascii_field::<10>(via)?);
    packet[14..24].copy_from_slice(&ascii_field::<10>(source)?);
    packet[24..34].copy_from_slice(&ascii_field::<10>(destination)?);
    packet[34] = ((sequence & 0x7f) << 1) | u8::from(end);
    packet[35..].copy_from_slice(frame);
    Some(packet)
}

pub fn parse_ysf(packet: &[u8]) -> Option<YsfPacket<'_>> {
    match (packet.len(), packet.get(..4)?) {
        (14, b"YSFP") => Some(YsfPacket::Poll(packet[4..].try_into().ok()?)),
        (14, b"YSFU") => Some(YsfPacket::Unlink(packet[4..].try_into().ok()?)),
        (155, b"YSFD") => Some(YsfPacket::Media(YsfMedia {
            via: packet[4..14].try_into().ok()?,
            source: packet[14..24].try_into().ok()?,
            destination: packet[24..34].try_into().ok()?,
            sequence: packet[34] >> 1,
            end: packet[34] & 1 != 0,
            frame: packet[35..].try_into().ok()?,
        })),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct FcsMedia<'a> {
    pub frame: &'a [u8; FRAME_LEN],
    /// A gateway can carry the YSF sequence/end byte here. Some peers send zero.
    pub control: u8,
    pub tag: [u8; 8],
}

#[derive(Debug, PartialEq, Eq)]
pub enum FcsPacket<'a> {
    /// FCS clients recognize the short link/keepalive response by length.
    Reply7([u8; 7]),
    Online,
    Media(FcsMedia<'a>),
}

// https://github.com/g4klx/YSFClients/blob/master/YSFGateway/FCSNetwork.cpp
/// Link and keepalive use the same 25-byte PING packet.
pub fn fcs_link(callsign: &str, room: &[u8; 8]) -> Option<[u8; 25]> {
    if !valid_fcs_room(room) {
        return None;
    }
    let mut packet = [0; 25];
    packet[..4].copy_from_slice(b"PING");
    packet[4..10].copy_from_slice(&ascii_field::<6>(callsign)?);
    packet[10..18].copy_from_slice(room);
    Some(packet)
}

pub fn fcs_info(
    rx_hz: u32,
    tx_hz: u32,
    locator: &str,
    software: &str,
    id: u32,
) -> Option<[u8; 100]> {
    if rx_hz > 999_999_999 || tx_hz > 999_999_999 || id > 9_999_999 {
        return None;
    }
    let mut packet = [b' '; 100];
    packet[..18].copy_from_slice(format!("{rx_hz:9}{tx_hz:9}").as_bytes());
    packet[18..24].copy_from_slice(&ascii_field::<6>(locator)?);
    packet[24..36].copy_from_slice(&ascii_field::<12>(software)?);
    packet[36..43].copy_from_slice(format!("{id:7}").as_bytes());
    Some(packet)
}

pub fn fcs_close() -> [u8; 11] {
    *b"CLOSE      "
}

pub fn fcs_media(room: &[u8; 8], control: u8, frame: &[u8; FRAME_LEN]) -> Option<[u8; 130]> {
    if !valid_fcs_room(room) {
        return None;
    }
    let mut packet = [b' '; 130];
    packet[..FRAME_LEN].copy_from_slice(frame);
    packet[120] = control;
    packet[121..129].copy_from_slice(room);
    Some(packet)
}

/// Parse server-to-client datagrams. Use only for the selected FCS peer.
pub fn parse_fcs(packet: &[u8]) -> Option<FcsPacket<'_>> {
    match packet.len() {
        7 => Some(FcsPacket::Reply7(packet.try_into().ok()?)),
        10 if packet.starts_with(b"ONLINE") => Some(FcsPacket::Online),
        130 => Some(FcsPacket::Media(FcsMedia {
            frame: packet[..FRAME_LEN].try_into().ok()?,
            control: packet[120],
            tag: packet[121..129].try_into().ok()?,
        })),
        _ => None,
    }
}

fn valid_fcs_room(room: &[u8; 8]) -> bool {
    room.starts_with(b"FCS") && room[3..].iter().all(u8::is_ascii_digit)
}

fn ascii_field<const N: usize>(value: &str) -> Option<[u8; N]> {
    let bytes = value.as_bytes();
    if bytes.len() > N || !bytes.iter().all(|byte| (b' '..=b'~').contains(byte)) {
        return None;
    }
    let mut field = [b' '; N];
    field[..bytes.len()].copy_from_slice(bytes);
    Some(field)
}

// First 104 whitening bits, in MSB-first order.
// https://github.com/nostar/DroidStar/blob/main/ysf.cpp#L1138-L1196
const VCH_WHITENING: [u8; 13] = [
    0x93, 0xd7, 0x51, 0x21, 0x9c, 0x2f, 0x6c, 0xd0, 0xef, 0x0f, 0xf8, 0x1d, 0xe1,
];

/// Convert 49 AMBE+2 parameter bits (packed MSB first) to a 13-byte DN VCH.
/// Only the top bit of the seventh parameter byte is used.
pub fn pack_dn_vch(ambe: &[u8; 7]) -> [u8; 13] {
    let mut repeated = [0; 13];
    for i in 0..27 {
        let value = bit(ambe, i);
        for copy in 0..3 {
            set_bit(&mut repeated, 3 * i + copy, value);
        }
    }
    for i in 27..49 {
        set_bit(&mut repeated, i + 54, bit(ambe, i));
    }

    let mut wire = [0; 13];
    for i in 0..104 {
        let whitened = bit(&repeated, i) ^ bit(&VCH_WHITENING, i);
        set_bit(&mut wire, interleaved_index(i), whitened);
    }
    wire
}

/// Recover the 49 parameter bits using majority voting on the triplicated bits.
/// The unused low seven bits in the last parameter byte are cleared.
// https://github.com/g4klx/MMDVM-Host/blob/master/YSFPayload.cpp#L384-L449
pub fn unpack_dn_vch(wire: &[u8; 13]) -> [u8; 7] {
    let mut repeated = [0; 13];
    for i in 0..104 {
        let value = bit(wire, interleaved_index(i)) ^ bit(&VCH_WHITENING, i);
        set_bit(&mut repeated, i, value);
    }

    let mut ambe = [0; 7];
    for i in 0..27 {
        let start = 3 * i;
        let votes = bit(&repeated, start) + bit(&repeated, start + 1) + bit(&repeated, start + 2);
        set_bit(&mut ambe, i, u8::from(votes >= 2));
    }
    for i in 27..49 {
        set_bit(&mut ambe, i, bit(&repeated, i + 54));
    }
    ambe
}

fn interleaved_index(index: usize) -> usize {
    (index % 26) * 4 + index / 26
}

fn bit(bytes: &[u8], index: usize) -> u8 {
    (bytes[index / 8] >> (7 - index % 8)) & 1
}

// The destination is zero-initialized and each bit is written once.
fn set_bit(bytes: &mut [u8], index: usize, value: u8) {
    bytes[index / 8] |= value << (7 - index % 8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ysf_poll_and_unlink_vectors() {
        // DVReflectors/YSFReflector/Network.cpp and DroidStar/ysf.cpp.
        assert_eq!(ysf_poll("IU3NNX"), Some(*b"YSFPIU3NNX    "));
        assert_eq!(ysf_unlink("IU3NNX"), Some(*b"YSFUIU3NNX    "));
        assert_eq!(
            parse_ysf(b"YSFPREFLECTOR "),
            Some(YsfPacket::Poll(*b"REFLECTOR "))
        );
        assert_eq!(
            parse_ysf(b"YSFUIU3NNX    "),
            Some(YsfPacket::Unlink(*b"IU3NNX    "))
        );
        assert_eq!(ysf_poll("IU3NNX\n"), None);
        assert_eq!(ysf_unlink("TOO-LONG-123"), None);
        assert_eq!(parse_ysf(b"YSFPREFLECTOR"), None);
        assert_eq!(parse_ysf(b"YSFSREFLECTOR "), None);
    }

    #[test]
    fn ysf_media_vector() {
        let mut frame = [0x5a; 120];
        frame[..5].copy_from_slice(&[0xd4, 0x71, 0xc9, 0x63, 0x4d]);
        // DroidStar encode_header(true): (127 << 1) | 1 at offset 34.
        let mut expected = [0x5a; 155];
        expected[..40]
            .copy_from_slice(b"YSFDNODE      IU3NNX    ALL       \xff\xd4\x71\xc9\x63\x4d");
        assert_eq!(
            ysf_media("NODE", "IU3NNX", "ALL", 127, true, &frame),
            Some(expected)
        );
        let Some(YsfPacket::Media(parsed)) = parse_ysf(&expected) else {
            panic!("expected YSFD");
        };
        assert_eq!(parsed.via, *b"NODE      ");
        assert_eq!(parsed.source, *b"IU3NNX    ");
        assert_eq!(parsed.destination, *b"ALL       ");
        assert_eq!(parsed.sequence, 127);
        assert!(parsed.end);
        assert_eq!(*parsed.frame, frame);
        assert_eq!(
            ysf_media("NODE", "IU3NNX", "ALL", 128, false, &frame).unwrap()[34],
            0
        );
        assert_eq!(parse_ysf(&expected[..154]), None);
        expected[0] = b'X';
        assert_eq!(parse_ysf(&expected), None);
    }

    #[test]
    fn fcs_link_info_and_close_vectors() {
        // FCSNetwork.cpp's fixed widths, with DroidStar's example INFO values.
        assert_eq!(
            fcs_link("IU3NNX", b"FCS00120"),
            Some(*b"PINGIU3NNXFCS00120\0\0\0\0\0\0\0")
        );
        assert_eq!(
            fcs_link("K1AB", b"FCS00120"),
            Some(*b"PINGK1AB  FCS00120\0\0\0\0\0\0\0")
        );
        assert_eq!(fcs_link("IU3NNX/A", b"FCS00120"), None);
        assert_eq!(fcs_link("IU3NNX", b"FCS0012A"), None);
        assert_eq!(fcs_close(), *b"CLOSE      ");

        let mut expected = [b' '; 100];
        expected[..43].copy_from_slice(b"438000000438000000AA00AAMMDVM       1234567");
        assert_eq!(
            fcs_info(438000000, 438000000, "AA00AA", "MMDVM", 1234567),
            Some(expected)
        );
        let low = fcs_info(0, 42, "AA00", "Callslot", 7).unwrap();
        assert_eq!(&low[..43], b"        0       42AA00  Callslot          7");
        assert_eq!(fcs_info(1_000_000_000, 0, "AA00AA", "Callslot", 7), None);
        assert_eq!(fcs_info(0, 0, "AA00AA", "Callslot", 10_000_000), None);
        assert_eq!(parse_fcs(b"ONLINE    "), Some(FcsPacket::Online));
        assert!(matches!(parse_fcs(&[0; 7]), Some(FcsPacket::Reply7(_))));
        assert_eq!(parse_fcs(b"ONLINE   "), None);
    }

    #[test]
    fn fcs_media_vectors() {
        let mut frame = [0x5a; 120];
        frame[..5].copy_from_slice(&[0xd4, 0x71, 0xc9, 0x63, 0x4d]);
        let mut expected = [0x5a; 130];
        expected[..5].copy_from_slice(b"\xd4\x71\xc9\x63\x4d");
        expected[120..].copy_from_slice(b"\x03FCS00120 ");
        assert_eq!(fcs_media(b"FCS00120", 3, &frame), Some(expected));
        let Some(FcsPacket::Media(parsed)) = parse_fcs(&expected) else {
            panic!("expected FCS media");
        };
        assert_eq!(parsed.tag, *b"FCS00120");
        assert_eq!(parsed.control, 3);
        assert_eq!(*parsed.frame, frame);

        // DroidStar uses zero for the control and final pad bytes.
        expected[120] = 0;
        expected[129] = 0;
        assert!(
            matches!(parse_fcs(&expected), Some(FcsPacket::Media(media)) if media.control == 0)
        );
        assert_eq!(parse_fcs(&expected[..129]), None);
        assert_eq!(fcs_media(b"BAD00120", 3, &frame), None);
    }

    #[test]
    fn dn_vch_wire_vectors() {
        // Computed from DroidStar ysf_scramble/generate_vch_vd2 using a 4×26
        // bit matrix. These are framing vectors, not encoded speech.
        let zero = [
            0xf3, 0x19, 0x37, 0xda, 0x8c, 0x4c, 0x2b, 0xb9, 0x6b, 0x7f, 0x54, 0x0c, 0x63,
        ];
        let mixed = [
            0x2a, 0xa3, 0xc8, 0xa9, 0xb7, 0xa2, 0xd5, 0x47, 0xd2, 0xe2, 0xa3, 0x7a, 0x99,
        ];
        let ambe = [0xde, 0xad, 0xbe, 0xef, 0xca, 0xfe, 0x80];
        assert_eq!(pack_dn_vch(&[0; 7]), zero);
        assert_eq!(unpack_dn_vch(&zero), [0; 7]);
        assert_eq!(pack_dn_vch(&ambe), mixed);
        assert_eq!(unpack_dn_vch(&mixed), ambe);
        let mut with_unused_bits = ambe;
        with_unused_bits[6] = 0xff;
        assert_eq!(pack_dn_vch(&with_unused_bits), mixed);

        // The three copies of parameter bit 0 are at wire offsets 0, 4 and 8.
        // Flipping the middle copy also distinguishes voting from picking it.
        let mut damaged = mixed;
        damaged[0] ^= 0x08;
        assert_eq!(unpack_dn_vch(&damaged), ambe);
    }
}
