//! Packet framing for G4KLX P25Reflector UDP datagrams.
//!
//! Wire references for this independent implementation:
//! - Jonathan Naylor (G4KLX), P25Reflector.cpp (GPL-2.0-or-later).
//!   https://repo.radio/ShaYmez/P25Clients/src/commit/c2afdf865438d354df52d494404582dd0d5a5d7c/P25Reflector/P25Reflector.cpp
//! - Jonathan Naylor (G4KLX), MMDVMHost P25Network.cpp (GPL-2.0-or-later).
//!   https://github.com/g4klx/MMDVM-Host/blob/master/P25Network.cpp
//! - Doug McLain (nostar), DroidStar p25.cpp (GPL-3.0-or-later).
//!   https://github.com/nostar/DroidStar/blob/main/p25.cpp

const POLL: u8 = 0xf0;
const UNLINK: u8 = 0xf1;
const END: u8 = 0x80;
const CALLSIGN_LEN: usize = 10;
const CONTROL_LEN: usize = 1 + CALLSIGN_LEN;
const END_LEN: usize = 17;
const IMBE_LEN: usize = 11;
const FIRST_VOICE_TAG: u8 = 0x62;
const LAST_VOICE_TAG: u8 = 0x73;

/// Position in the repeating 18-record voice cycle (LDU1 followed by LDU2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VoiceStep(u8);

impl VoiceStep {
    /// Start each new transmission here.
    pub const FIRST: Self = Self(FIRST_VOICE_TAG);

    pub fn index(self) -> u8 {
        self.0 - FIRST_VOICE_TAG
    }

    pub fn next(self) -> Self {
        if self.0 == LAST_VOICE_TAG {
            Self::FIRST
        } else {
            Self(self.0 + 1)
        }
    }

    /// Datagram length and the zero-based offset of its 11-byte IMBE frame.
    fn layout(self) -> (usize, usize) {
        match self.0 {
            0x62 | 0x6b => (22, 10),
            0x63 | 0x6c => (14, 1),
            0x6a | 0x73 => (16, 4),
            _ => (17, 5),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VoiceMetadata {
    /// The link-control format from record 0x64. Zero denotes a group call.
    LinkControlFormat(u8),
    /// The 24-bit destination from 0x65. For a group call this is the talkgroup.
    Destination(u32),
    /// The 24-bit source from 0x66.
    Source(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VoiceRecord {
    pub step: VoiceStep,
    pub imbe: [u8; IMBE_LEN],
    pub metadata: Option<VoiceMetadata>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Packet {
    /// The poll request and its reflector echo have the same wire format.
    Poll([u8; CALLSIGN_LEN]),
    Unlink([u8; CALLSIGN_LEN]),
    Voice(VoiceRecord),
    EndOfTransmission,
}

/// Encode the initial link request or a subsequent keepalive poll.
pub fn encode_poll(callsign: &str) -> Option<[u8; CONTROL_LEN]> {
    encode_control(POLL, callsign)
}

/// Encode the unlink request.
pub fn encode_unlink(callsign: &str) -> Option<[u8; CONTROL_LEN]> {
    encode_control(UNLINK, callsign)
}

fn encode_control(tag: u8, callsign: &str) -> Option<[u8; CONTROL_LEN]> {
    if callsign.len() > CALLSIGN_LEN
        || callsign.trim().is_empty()
        || !callsign
            .bytes()
            .all(|byte| byte == b' ' || byte.is_ascii_graphic())
    {
        return None;
    }
    let mut datagram = [b' '; CONTROL_LEN];
    datagram[0] = tag;
    datagram[1..1 + callsign.len()].copy_from_slice(callsign.as_bytes());
    Some(datagram)
}

/// Encode one clear group-voice record using the DroidStar transmit wire format.
/// Source and talkgroup must fit in 24 bits. The caller advances the step per frame.
pub fn encode_voice(
    step: VoiceStep,
    imbe: [u8; IMBE_LEN],
    source: u32,
    talkgroup: u32,
) -> Option<Vec<u8>> {
    if source > 0x00ff_ffff || talkgroup > 0x00ff_ffff {
        return None;
    }

    let (len, offset) = step.layout();
    let mut datagram = vec![0; len];
    datagram[0] = step.0;
    datagram[offset..offset + IMBE_LEN].copy_from_slice(&imbe);

    match step.0 {
        0x62 | 0x6b => datagram[1..10].copy_from_slice(&[2, 2, 0x0c, 0x0b, 0x12, 0x64, 0, 0, 0x80]),
        0x65 => datagram[1..4].copy_from_slice(&talkgroup.to_be_bytes()[1..]),
        0x66 => datagram[1..4].copy_from_slice(&source.to_be_bytes()[1..]),
        0x67 => datagram[1..4].copy_from_slice(&[0xf0, 0x9d, 0x6a]),
        0x68 => datagram[1..4].copy_from_slice(&[0x19, 0xd4, 0x26]),
        0x69 => datagram[1..4].copy_from_slice(&[0xe0, 0xeb, 0x7b]),
        0x6a | 0x73 => datagram[3] = 2,
        0x70 => datagram[1] = 0x80, // Clear algorithm ID.
        0x71 => datagram[1..4].copy_from_slice(&[0xac, 0xb8, 0xa4]),
        0x72 => datagram[1..4].copy_from_slice(&[0x9b, 0xdc, 0x75]),
        _ => {}
    }

    if len == 14 || len == 17 {
        datagram[len - 1] = 2;
    }
    Some(datagram)
}

/// Encode the standalone end-of-transmission record.
pub fn encode_end() -> [u8; END_LEN] {
    let mut datagram = [0; END_LEN];
    datagram[0] = END;
    datagram
}

/// Decode one datagram of a known type and exact wire length.
/// Control callsigns are returned as raw bytes, including padding.
pub fn decode(datagram: &[u8]) -> Option<Packet> {
    let (&tag, body) = datagram.split_first()?;
    match tag {
        POLL => Some(Packet::Poll(body.try_into().ok()?)),
        UNLINK => Some(Packet::Unlink(body.try_into().ok()?)),
        END if datagram.len() == END_LEN => Some(Packet::EndOfTransmission),
        FIRST_VOICE_TAG..=LAST_VOICE_TAG => {
            let step = VoiceStep(tag);
            let (len, offset) = step.layout();
            if datagram.len() != len {
                return None;
            }
            let metadata = match tag {
                0x64 => Some(VoiceMetadata::LinkControlFormat(datagram[1])),
                0x65 => Some(VoiceMetadata::Destination(read_id(datagram))),
                0x66 => Some(VoiceMetadata::Source(read_id(datagram))),
                _ => None,
            };
            Some(Packet::Voice(VoiceRecord {
                step,
                imbe: datagram[offset..offset + IMBE_LEN].try_into().ok()?,
                metadata,
            }))
        }
        _ => None,
    }
}

fn read_id(datagram: &[u8]) -> u32 {
    u32::from_be_bytes([0, datagram[1], datagram[2], datagram[3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMBE: [u8; 11] = [
        0x10, 0x21, 0x32, 0x43, 0x54, 0x65, 0x76, 0x87, 0x98, 0xa9, 0xba,
    ];
    const SOURCE: u32 = 0x81_23_45;
    const TALKGROUP: u32 = 0xab_cd_ef;

    // DroidStar TX vectors, with synthetic IMBE and IDs to exercise every byte position.
    const VOICE: [&str; 18] = [
        "62 02 02 0c 0b 12 64 00 00 80 10 21 32 43 54 65 76 87 98 a9 ba 00",
        "63 10 21 32 43 54 65 76 87 98 a9 ba 00 02",
        "64 00 00 00 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "65 ab cd ef 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "66 81 23 45 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "67 f0 9d 6a 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "68 19 d4 26 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "69 e0 eb 7b 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "6a 00 00 02 10 21 32 43 54 65 76 87 98 a9 ba 00",
        "6b 02 02 0c 0b 12 64 00 00 80 10 21 32 43 54 65 76 87 98 a9 ba 00",
        "6c 10 21 32 43 54 65 76 87 98 a9 ba 00 02",
        "6d 00 00 00 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "6e 00 00 00 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "6f 00 00 00 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "70 80 00 00 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "71 ac b8 a4 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "72 9b dc 75 00 10 21 32 43 54 65 76 87 98 a9 ba 02",
        "73 00 00 02 10 21 32 43 54 65 76 87 98 a9 ba 00",
    ];
    const END: &str = "80 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";

    fn bytes(hex: &str) -> Vec<u8> {
        hex.split_ascii_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).unwrap())
            .collect()
    }

    #[test]
    fn poll_and_unlink_match_wire_format() {
        let poll = *b"\xf0N0CALL    ";
        let unlink = *b"\xf1N0CALL    ";
        assert_eq!(encode_poll("N0CALL"), Some(poll));
        assert_eq!(encode_unlink("N0CALL"), Some(unlink));
        assert_eq!(decode(&poll), Some(Packet::Poll(*b"N0CALL    ")));
        assert_eq!(decode(&unlink), Some(Packet::Unlink(*b"N0CALL    ")));
        assert_eq!(encode_poll("N0CALL/123"), Some(*b"\xf0N0CALL/123"));
    }

    #[test]
    fn control_encoding_rejects_invalid_callsigns() {
        for callsign in ["", "   ", "N0CALL/1234", "N0CÀLL", "N0CALL\n"] {
            assert_eq!(encode_poll(callsign), None);
            assert_eq!(encode_unlink(callsign), None);
        }
    }

    #[test]
    fn encodes_a_full_voice_cycle_and_wraps() {
        let mut step = VoiceStep::FIRST;
        for (index, expected) in VOICE.into_iter().enumerate() {
            assert_eq!(step.index(), index as u8);
            assert_eq!(
                encode_voice(step, IMBE, SOURCE, TALKGROUP),
                Some(bytes(expected))
            );
            step = step.next();
        }
        assert_eq!(step, VoiceStep::FIRST);
    }

    #[test]
    fn decodes_imbe_and_record_specific_metadata() {
        for (index, expected) in VOICE.into_iter().enumerate() {
            let Some(Packet::Voice(record)) = decode(&bytes(expected)) else {
                panic!("expected voice record at step {index}");
            };
            assert_eq!(record.step.index(), index as u8);
            assert_eq!(record.imbe, IMBE);
            let metadata = match index {
                2 => Some(VoiceMetadata::LinkControlFormat(0)),
                3 => Some(VoiceMetadata::Destination(TALKGROUP)),
                4 => Some(VoiceMetadata::Source(SOURCE)),
                _ => None,
            };
            assert_eq!(record.metadata, metadata);
        }
    }

    #[test]
    fn decodes_voice_with_non_default_link_control_and_ancillary_bytes() {
        let datagram = bytes("64 03 90 20 00 10 21 32 43 54 65 76 87 98 a9 ba ff");
        let Some(Packet::Voice(record)) = decode(&datagram) else {
            panic!("expected voice record");
        };
        assert_eq!(record.imbe, IMBE);
        assert_eq!(record.metadata, Some(VoiceMetadata::LinkControlFormat(3)));
    }

    #[test]
    fn rejects_ids_that_cannot_fit_in_24_bits() {
        assert_eq!(
            encode_voice(VoiceStep::FIRST, IMBE, 0x100_00_00, TALKGROUP),
            None
        );
        assert_eq!(
            encode_voice(VoiceStep::FIRST, IMBE, SOURCE, 0x100_00_00),
            None
        );
        assert!(encode_voice(VoiceStep::FIRST, IMBE, 0xff_ff_ff, 0xff_ff_ff).is_some());
    }

    #[test]
    fn end_is_a_separate_packet_without_imbe() {
        assert_eq!(encode_end().as_slice(), bytes(END));
        assert_eq!(decode(&bytes(END)), Some(Packet::EndOfTransmission));
    }

    #[test]
    fn rejects_unknown_tags_and_wrong_datagram_lengths() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(b"\xf2N0CALL    "), None);
        assert_eq!(decode(&[0x74; 17]), None);
        for mut datagram in VOICE
            .into_iter()
            .chain([END])
            .map(bytes)
            .chain([b"\xf0N0CALL    ".to_vec(), b"\xf1N0CALL    ".to_vec()])
        {
            for len in 1..datagram.len() {
                assert_eq!(decode(&datagram[..len]), None);
            }
            datagram.push(0);
            assert_eq!(decode(&datagram), None);
        }
    }
}
