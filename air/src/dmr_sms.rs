//! ETSI TS 102 361-3 §§5.6, 5.7.1 and 7.2 text on the compressed UDP/IPv4
//! bearer, carried in 55-byte G4KLX Homebrew DMRD datagrams.
//!
//! Supports one unconfirmed rate-½ fragment (a header and up to 126 data
//! blocks), with the indexed UDP port 5016 and radio/group address indexes.
//! TX uses MS-sourced data sync, as in the voice module. RX checks clean
//! BPTC/Golay codewords. Preambles, pacing, acknowledgements, full IPv4 headers,
//! defined short data and Motorola TMS are outside this codec's scope.

use crate::codes::GOLAY2087;
use crate::dmr::Call;
use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, Instant};

const DATA_HEADER: u8 = 6;
const RATE_HALF: u8 = 7;
const UNCONFIRMED: u8 = 2;
const SAP_COMPRESSED_UDP: u8 = 3;
const TEXT_PORT_INDEX: u8 = 1;
const BLOCK_LEN: usize = 12;
const CRC_LEN: usize = 4;
const COMPRESSED_LEN: usize = 5;
const MAX_FRAGMENT: usize = 1500; // TS 102 361-1 F.2, n_DFragMax.
const MAX_BLOCKS: usize = (MAX_FRAGMENT + CRC_LEN).div_ceil(BLOCK_LEN);
const MAX_PENDING: usize = 32;
const FRAGMENT_LIFETIME: Duration = Duration::from_secs(15);

const MS_DATA_SYNC: u64 = 0xD5D7F77FD757;
const BS_DATA_SYNC: u64 = 0xDFF57D75DF5D;
const DIRECT_SLOT1_DATA_SYNC: u64 = 0xF7FDD5DDFD55;
const DIRECT_SLOT2_DATA_SYNC: u64 = 0xD7557F5FF7F5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidCall,
    InvalidText,
    TooLong,
    InvalidBurst,
    HeaderCrc,
    InvalidHeader,
    ConflictingBlock,
    MessageCrc,
    Capacity,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidCall => "invalid DMR IDs, slot or color code",
            Self::InvalidText => "DMR text must be valid UTF-16BE in the Basic Multilingual Plane",
            Self::TooLong => "DMR text exceeds one unconfirmed fragment",
            Self::InvalidBurst => "invalid DMR data burst",
            Self::HeaderCrc => "DMR data header CRC mismatch",
            Self::InvalidHeader => "invalid DMR data header",
            Self::ConflictingBlock => "different DMR blocks share the same sequence number",
            Self::MessageCrc => "DMR message CRC mismatch",
            Self::Capacity => "too many pending DMR data fragments",
        })
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Message {
    pub src: u32,
    pub dst: u32,
    pub repeater: u32,
    pub stream: u32,
    pub slot: u8,
    pub cc: u8,
    pub private_call: bool,
    pub text: String,
}

/// Builds a data header followed by its rate-½ blocks. Use a fresh Homebrew
/// stream ID for each message. Text is limited to 747 BMP characters.
pub fn encode(call: &Call, stream: u32, first_seq: u8, text: &str) -> Result<Vec<[u8; 55]>, Error> {
    if !(1..=2).contains(&call.slot)
        || call.cc > 15
        || !(1..=0xff_ffff).contains(&call.src)
        || !(1..=0xff_ffff).contains(&call.dst)
    {
        return Err(Error::InvalidCall);
    }

    let mut fragment = Vec::new();
    // IPv4 identification, radio/group address indexes, then opcode 0 and
    // the two preconfigured port indexes (no extended header).
    fragment.extend_from_slice(&(stream as u16).to_be_bytes());
    fragment.extend_from_slice(&[
        address_indexes(call.private_call),
        TEXT_PORT_INDEX,
        TEXT_PORT_INDEX,
    ]);
    for ch in text.chars() {
        let unit = u16::try_from(u32::from(ch)).map_err(|_| Error::InvalidText)?;
        if fragment.len() + 2 > MAX_FRAGMENT {
            return Err(Error::TooLong);
        }
        fragment.extend_from_slice(&unit.to_be_bytes());
    }

    let count = (fragment.len() + CRC_LEN).div_ceil(BLOCK_LEN);
    let padded_len = count * BLOCK_LEN - CRC_LEN;
    let pad = (padded_len - fragment.len()) as u8;
    fragment.resize(padded_len, 0);
    let crc = message_crc(&fragment);
    fragment.extend_from_slice(&crc.to_le_bytes());

    let src = call.src.to_be_bytes();
    let dst = call.dst.to_be_bytes();
    let mut header = [0; BLOCK_LEN];
    header[0] = (u8::from(!call.private_call) << 7) | UNCONFIRMED;
    header[1] = (SAP_COMPRESSED_UDP << 4) | pad;
    header[2..5].copy_from_slice(&dst[1..]);
    header[5..8].copy_from_slice(&src[1..]);
    header[8] = 0x80 | count as u8; // Full message. FSN is 0 for unconfirmed.
    let crc = header_crc(&header[..10]);
    header[10..].copy_from_slice(&crc.to_be_bytes());

    let mut envelope = [0; 55];
    envelope[..4].copy_from_slice(b"DMRD");
    envelope[5..8].copy_from_slice(&src[1..]);
    envelope[8..11].copy_from_slice(&dst[1..]);
    envelope[11..15].copy_from_slice(&call.repeater.to_be_bytes());
    envelope[15] = (u8::from(call.slot == 2) << 7) | (u8::from(call.private_call) << 6) | 0x20;
    envelope[16..20].copy_from_slice(&stream.to_le_bytes());

    let mut frames = Vec::with_capacity(count + 1);
    for (index, pdu) in std::iter::once(&header[..])
        .chain(fragment.chunks_exact(BLOCK_LEN))
        .enumerate()
    {
        let data_type = if index == 0 { DATA_HEADER } else { RATE_HALF };
        let mut frame = envelope;
        frame[4] = first_seq.wrapping_add(index as u8);
        frame[15] |= data_type;
        frame[20..53].copy_from_slice(&encode_burst(pdu.try_into().unwrap(), call.cc, data_type));
        frames.push(frame);
    }
    Ok(frames)
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Route {
    src: u32,
    dst: u32,
    repeater: u32,
    stream: u32,
    slot: u8,
    private_call: bool,
}

impl Route {
    fn from_frame(frame: &[u8]) -> Self {
        Self {
            src: id24(&frame[5..8]),
            dst: id24(&frame[8..11]),
            repeater: u32::from_be_bytes(frame[11..15].try_into().unwrap()),
            stream: u32::from_le_bytes(frame[16..20].try_into().unwrap()),
            slot: 1 + (frame[15] >> 7),
            private_call: frame[15] & 0x40 != 0,
        }
    }
}

struct Pending {
    started: Instant,
    header_seq: u8,
    cc: u8,
    text_end: usize,
    blocks: Vec<Option<[u8; BLOCK_LEN]>>,
    remaining: usize,
}

/// Reassembles up to 32 simultaneous fragments, each expiring 15 seconds
/// after its header. Use one instance per Homebrew connection.
#[derive(Default)]
pub struct Reassembler {
    pending: HashMap<Route, Pending>,
}

impl Reassembler {
    /// Call with each Homebrew datagram. The header must arrive first.
    /// Subsequent blocks may be reordered or duplicated. Returns `Ok(None)`
    /// for unrelated datagrams or while awaiting more blocks.
    pub fn push(&mut self, frame: &[u8]) -> Result<Option<Message>, Error> {
        if frame.len() != 55 || &frame[..4] != b"DMRD" || frame[15] & 0x30 != 0x20 {
            return Ok(None);
        }
        let data_type = frame[15] & 0x0f;
        if !matches!(data_type, DATA_HEADER | RATE_HALF) {
            return Ok(None);
        }
        let now = Instant::now();
        self.pending
            .retain(|_, pending| now.duration_since(pending.started) < FRAGMENT_LIFETIME);
        let route = Route::from_frame(frame);
        let seq = frame[4];
        if data_type == RATE_HALF && !self.pending.contains_key(&route) {
            return Ok(None);
        }
        let burst: &[u8; 33] = frame[20..53].try_into().unwrap();
        let cc = decode_slot_type(burst, data_type)?;
        let pdu = decode_bptc(burst)?;

        if data_type == DATA_HEADER {
            self.start(route, seq, cc, &pdu, now)?;
            return Ok(None);
        }

        let pending = self.pending.get_mut(&route).unwrap();
        if cc != pending.cc {
            return Err(Error::InvalidBurst);
        }
        let index = usize::from(seq.wrapping_sub(pending.header_seq).wrapping_sub(1));
        let Some(block) = pending.blocks.get_mut(index) else {
            return Ok(None);
        };
        if let Some(previous) = block {
            if *previous == pdu {
                return Ok(None);
            }
            self.pending.remove(&route);
            return Err(Error::ConflictingBlock);
        }
        *block = Some(pdu);
        pending.remaining -= 1;
        if pending.remaining > 0 {
            return Ok(None);
        }
        let pending = self.pending.remove(&route).unwrap();
        finish(route, pending)
    }

    fn start(
        &mut self,
        route: Route,
        seq: u8,
        cc: u8,
        header: &[u8; BLOCK_LEN],
        now: Instant,
    ) -> Result<(), Error> {
        if header_crc(&header[..10]).to_be_bytes() != header[10..] {
            return Err(Error::HeaderCrc);
        }
        if header[0] & 0x0f != UNCONFIRMED || header[1] >> 4 != SAP_COMPRESSED_UDP {
            self.pending.remove(&route);
            return Ok(());
        }
        let count = usize::from(header[8] & 0x7f);
        let pad = usize::from((header[0] & 0x10) | (header[1] & 0x0f));
        let expected_group = u8::from(!route.private_call) << 7;
        let Some(text_end) = (count * BLOCK_LEN).checked_sub(CRC_LEN + pad) else {
            return Err(Error::InvalidHeader);
        };
        if header[0] & 0xe0 != expected_group
            || id24(&header[2..5]) != route.dst
            || id24(&header[5..8]) != route.src
            || header[8] & 0x80 == 0
            || header[9] != 0
            || count > MAX_BLOCKS
            || !(COMPRESSED_LEN..=MAX_FRAGMENT).contains(&text_end)
        {
            return Err(Error::InvalidHeader);
        }
        if let Some(previous) = self.pending.get(&route) {
            if previous.header_seq == seq
                && previous.cc == cc
                && previous.blocks.len() == count
                && previous.text_end == text_end
            {
                return Ok(());
            }
        } else if self.pending.len() == MAX_PENDING {
            return Err(Error::Capacity);
        }
        self.pending.insert(
            route,
            Pending {
                started: now,
                header_seq: seq,
                cc,
                text_end,
                blocks: vec![None; count],
                remaining: count,
            },
        );
        Ok(())
    }
}

fn finish(route: Route, pending: Pending) -> Result<Option<Message>, Error> {
    let fragment: Vec<_> = pending
        .blocks
        .into_iter()
        .flat_map(Option::unwrap)
        .collect();
    let crc_at = fragment.len() - CRC_LEN;
    if message_crc(&fragment[..crc_at]).to_le_bytes() != fragment[crc_at..] {
        return Err(Error::MessageCrc);
    }
    if fragment[2..5]
        != [
            address_indexes(route.private_call),
            TEXT_PORT_INDEX,
            TEXT_PORT_INDEX,
        ]
    {
        return Ok(None);
    }
    let text = &fragment[COMPRESSED_LEN..pending.text_end];
    if text.len() % 2 != 0 {
        return Err(Error::InvalidText);
    }
    let text: String = text
        .chunks_exact(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .map(|unit| char::from_u32(u32::from(unit)).ok_or(Error::InvalidText))
        .collect::<Result<_, _>>()?;
    Ok(Some(Message {
        src: route.src,
        dst: route.dst,
        repeater: route.repeater,
        stream: route.stream,
        slot: route.slot,
        cc: pending.cc,
        private_call: route.private_call,
        text,
    }))
}

fn address_indexes(private_call: bool) -> u8 {
    // Source radio network (SAID 0), destination radio/group (DAID 0/2).
    if private_call {
        0
    } else {
        2
    }
}

fn id24(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]])
}

fn header_crc(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let feedback = crc >> 15;
            crc = (crc << 1) ^ (feedback * 0x1021);
        }
    }
    !crc ^ 0xcccc
}

fn message_crc(bytes: &[u8]) -> u32 {
    // ETSI TS 102 361-1 B.3.9 swaps the octets of each 16-bit word before
    // processing MSB first. The caller includes padding and emits the CRC LE.
    debug_assert_eq!(bytes.len() % 2, 0);
    let mut crc = 0u32;
    for pair in bytes.chunks_exact(2) {
        crc ^= u32::from(u16::from_le_bytes([pair[0], pair[1]])) << 16;
        for _ in 0..16 {
            let feedback = crc >> 31;
            crc = (crc << 1) ^ (feedback * 0x04c11db7);
        }
    }
    crc
}

fn slot_word(info: u8) -> u64 {
    let parity = GOLAY2087[usize::from(info)];
    (u64::from(info) << 12) | (u64::from(parity & 0xff) << 4) | u64::from(parity >> 12)
}

fn encode_burst(pdu: &[u8; BLOCK_LEN], cc: u8, data_type: u8) -> [u8; 33] {
    let mut burst = [0; 33];
    let slot = slot_word((cc << 4) | data_type);
    write_bits(&mut burst, 98, 10, slot >> 10);
    write_bits(&mut burst, 108, 48, MS_DATA_SYNC);
    write_bits(&mut burst, 156, 10, slot & 0x3ff);
    for (index, bit) in bptc_matrix(pdu).into_iter().enumerate() {
        if bit {
            set_bit(&mut burst, bptc_position(index));
        }
    }
    burst
}

fn decode_slot_type(burst: &[u8; 33], data_type: u8) -> Result<u8, Error> {
    let sync = read_bits(burst, 108, 48);
    let slot = (read_bits(burst, 98, 10) << 10) | read_bits(burst, 156, 10);
    let info = (slot >> 12) as u8;
    if !matches!(
        sync,
        MS_DATA_SYNC | BS_DATA_SYNC | DIRECT_SLOT1_DATA_SYNC | DIRECT_SLOT2_DATA_SYNC
    ) || info & 0x0f != data_type
        || slot != slot_word(info)
    {
        return Err(Error::InvalidBurst);
    }
    Ok(info >> 4)
}

// BPTC(196,96), TS 102 361-1 B.1.1. The three reserved information bits
// occupy the start of row zero. Matrix index zero is outside the product code.
fn info_positions() -> impl Iterator<Item = usize> {
    (4..12).chain((1..9).flat_map(|row| (1..12).map(move |col| row * 15 + col)))
}

fn bptc_position(index: usize) -> usize {
    let interleaved = index * 181 % 196;
    if interleaved < 98 {
        interleaved
    } else {
        interleaved + 68
    }
}

fn bptc_matrix(pdu: &[u8; BLOCK_LEN]) -> [bool; 196] {
    const ROWS: [&[usize]; 4] = [
        &[0, 1, 2, 3, 5, 7, 8],
        &[1, 2, 3, 4, 6, 8, 9],
        &[2, 3, 4, 5, 7, 9, 10],
        &[0, 1, 2, 4, 6, 7, 10],
    ];
    const COLS: [&[usize]; 4] = [
        &[0, 1, 3, 5, 6],
        &[0, 1, 2, 4, 6, 7],
        &[0, 1, 2, 3, 5, 7, 8],
        &[0, 2, 4, 5, 8],
    ];
    let mut matrix = [false; 196];
    for (bit, at) in info_positions().enumerate() {
        matrix[at] = get_bit(pdu, bit);
    }
    for row in 0..9 {
        let start = 1 + row * 15;
        for (i, taps) in ROWS.iter().enumerate() {
            matrix[start + 11 + i] = taps.iter().fold(false, |p, &col| p ^ matrix[start + col]);
        }
    }
    for col in 1..=15 {
        for (i, taps) in COLS.iter().enumerate() {
            matrix[col + (9 + i) * 15] = taps
                .iter()
                .fold(false, |p, &row| p ^ matrix[col + row * 15]);
        }
    }
    matrix
}

fn decode_bptc(burst: &[u8; 33]) -> Result<[u8; BLOCK_LEN], Error> {
    let mut pdu = [0; BLOCK_LEN];
    for (bit, at) in info_positions().enumerate() {
        if get_bit(burst, bptc_position(at)) {
            set_bit(&mut pdu, bit);
        }
    }
    for (i, bit) in bptc_matrix(&pdu).into_iter().enumerate().skip(1) {
        if get_bit(burst, bptc_position(i)) != bit {
            return Err(Error::InvalidBurst);
        }
    }
    Ok(pdu)
}

fn get_bit(bytes: &[u8], index: usize) -> bool {
    bytes[index / 8] & (0x80 >> (index % 8)) != 0
}

fn set_bit(bytes: &mut [u8], index: usize) {
    bytes[index / 8] |= 0x80 >> (index % 8);
}

fn write_bits(bytes: &mut [u8], start: usize, len: usize, value: u64) {
    for offset in 0..len {
        if value & (1 << (len - 1 - offset)) != 0 {
            set_bit(bytes, start + offset);
        }
    }
}

fn read_bits(bytes: &[u8], start: usize, len: usize) -> u64 {
    (start..start + len).fold(0, |word, index| {
        (word << 1) | u64::from(get_bit(bytes, index))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call() -> Call {
        Call {
            src: 0x010203,
            dst: 0x040506,
            repeater: 0x12345678,
            slot: 2,
            cc: 1,
            private_call: true,
        }
    }

    fn block(frame: &[u8; 55]) -> [u8; 12] {
        decode_bptc(frame[20..53].try_into().unwrap()).unwrap()
    }

    #[test]
    fn etsi_header_and_message_crc_vectors() {
        // Header CRC from CRC-CCITT (init 0, complemented, mask CCCC).
        // Message CRC from polynomial division of 4433010000010041,
        // the padded block's 16-bit words with their bytes reversed.
        let frames = encode(&call(), 0x11223344, 9, "A").unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(
            &frames[0][..20],
            b"DMRD\x09\x01\x02\x03\x04\x05\x06\x12\x34\x56\x78\xe6\x44\x33\x22\x11"
        );
        assert_eq!(frames[1][15], 0xe7);
        // Burst fixture cross-checked with dmr.rs's independent BPTC/slot encoder.
        assert_eq!(
            &frames[0][20..53],
            b"\x43\x67\x00\x84\x03\x2f\x1b\x20\x13\x91\x75\x45\x05\x8d\x5d\x7f\x77\xfd\x75\x73\x38\x11\x01\xd2\x42\x01\x06\x26\x0e\xc7\x07\x34\x97"
        );
        assert_eq!(
            block(&frames[0]),
            *b"\x02\x31\x04\x05\x06\x01\x02\x03\x81\x00\x3f\x73"
        );
        assert_eq!(
            block(&frames[1]),
            *b"\x33\x44\x00\x01\x01\x00\x41\x00\x32\xbb\xbe\x01"
        );
    }

    #[test]
    fn interleaved_streams_reassemble_across_sequence_wrap() {
        let a = encode(&call(), 5, 254, "DMR 世界\0").unwrap();
        let mut group = call();
        group.slot = 1;
        group.private_call = false;
        let b = encode(&group, 5, 254, "ABC").unwrap();
        assert_eq!(a.len(), 3);
        assert_eq!(a[2][4], 0);
        let mut rx = Reassembler::default();
        for frame in [&a[0], &a[2], &b[0], &a[0], &a[2], &b[1]] {
            assert_eq!(rx.push(frame), Ok(None));
        }
        let message = rx.push(&a[1]).unwrap().unwrap();
        assert_eq!(message.text, "DMR 世界\0");
        assert_eq!(
            (message.src, message.dst, message.slot),
            (0x010203, 0x040506, 2)
        );
        assert!(message.private_call);
        let message = rx.push(&b[2]).unwrap().unwrap();
        assert_eq!(message.text, "ABC");
        assert!(!message.private_call);
    }

    #[test]
    fn valid_fec_does_not_hide_header_crc_failure() {
        let mut frames = encode(&call(), 5, 0, "A").unwrap();
        let mut header = block(&frames[0]);
        header[10] ^= 1;
        frames[0][20..53].copy_from_slice(&encode_burst(&header, 1, DATA_HEADER));
        let mut rx = Reassembler::default();
        assert_eq!(rx.push(&frames[0]), Err(Error::HeaderCrc));
        assert_eq!(rx.push(&frames[1]), Ok(None));
    }

    #[test]
    fn message_crc_covers_padding() {
        let mut frames = encode(&call(), 5, 0, "ABC").unwrap();
        let mut data = block(&frames[1]);
        data[11] ^= 1; // First pad byte of this two-block fragment.
        frames[1][20..53].copy_from_slice(&encode_burst(&data, 1, RATE_HALF));
        let mut rx = Reassembler::default();
        assert_eq!(rx.push(&frames[0]), Ok(None));
        assert_eq!(rx.push(&frames[1]), Ok(None));
        assert_eq!(rx.push(&frames[2]), Err(Error::MessageCrc));
    }

    #[test]
    fn valid_packet_for_another_udp_service_is_ignored() {
        let mut frames = encode(&call(), 5, 0, "A").unwrap();
        let mut data = block(&frames[1]);
        data[4] = 2; // ETSI indexed location port (5017).
        let crc = message_crc(&data[..8]);
        data[8..].copy_from_slice(&crc.to_le_bytes());
        frames[1][20..53].copy_from_slice(&encode_burst(&data, 1, RATE_HALF));
        let mut rx = Reassembler::default();
        assert_eq!(rx.push(&frames[0]), Ok(None));
        assert_eq!(rx.push(&frames[1]), Ok(None));
    }

    #[test]
    fn a_corrupt_burst_does_not_fill_a_block_position() {
        let frames = encode(&call(), 5, 0, "ABC").unwrap();
        let mut corrupt = frames[1];
        corrupt[20] ^= 0x40;
        let mut rx = Reassembler::default();
        assert_eq!(rx.push(&frames[0]), Ok(None));
        assert_eq!(rx.push(&corrupt), Err(Error::InvalidBurst));
        assert_eq!(rx.push(&frames[2]), Ok(None));
        assert_eq!(rx.push(&frames[1]).unwrap().unwrap().text, "ABC");
    }

    #[test]
    fn bounds_unconfirmed_text_to_one_etsi_fragment() {
        let text = "a".repeat(747);
        let frames = encode(&call(), 5, 0, &text).unwrap();
        assert_eq!(frames.len(), 127);
        let mut rx = Reassembler::default();
        for frame in &frames[..126] {
            assert_eq!(rx.push(frame), Ok(None));
        }
        assert_eq!(rx.push(&frames[126]).unwrap().unwrap().text, text);
        assert_eq!(encode(&call(), 5, 0, &"a".repeat(748)), Err(Error::TooLong));
        assert_eq!(encode(&call(), 5, 0, "🙂"), Err(Error::InvalidText));
    }
}
