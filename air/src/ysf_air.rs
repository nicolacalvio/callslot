// SPDX-License-Identifier: GPL-2.0-or-later
//! 120-byte Yaesu Fusion V/D Mode 2 (DN) and Voice FR (VW) frames.
//!
//! Wire references from MMDVMHost:
//! - YSFFICH.cpp, YSFConvolution.cpp, CRC.cpp, and YSFDefines.h by
//!   Jonathan Naylor (G4KLX), GPL-2.0-or-later.
//! - YSFPayload.cpp by Jonathan Naylor and Mathias Weyland (HB9FRV),
//!   GPL-2.0-only per its file header.
//! - Golay24128.cpp credits Jonathan Naylor and Robert H. Morelos-Zaragoza.
//!   The polynomial implementation below uses no upstream Golay tables.
//!   https://github.com/g4klx/MMDVM-Host
//!
//! DN transmit field values and CSD/DCH contents were cross-checked against
//! Doug McLain's DroidStar ysf.cpp (GPL-3.0-or-later) as a wire reference.
//! https://github.com/nostar/DroidStar/blob/main/ysf.cpp
//! Yaesu Amateur Radio Digital Standards v1.01, §4.4, describes Voice FR:
//! https://hb9uf.github.io/gr-ysf/Yaesu_Amateur_Radio_Digital_Specs_1V01.pdf

use crate::ysf_vw::{self, IMBE_LEN, VCH_LEN};

pub const FRAME_LEN: usize = 120;
const SYNC: [u8; 5] = [0xd4, 0x71, 0xc9, 0x63, 0x4d];
const FICH_LEN: usize = 25;
const PAYLOAD: usize = SYNC.len() + FICH_LEN;
const BLOCK_LEN: usize = 18;
const DN: u8 = 2;
const VW: u8 = 3;
const FI_HEADER: u8 = 0;
const FI_VOICE: u8 = 1;
const FI_TERMINATOR: u8 = 2;
const LAST_TX_FRAME: u8 = 6;
const BROADCAST: [u8; 10] = [b'*'; 10];
// Wire data for DT1 at frame 6 of the seven-frame DN transmit cycle.
const DN_DT1: [u8; 10] = [0x01, 0x22, 0x61, 0x5f, 0x2b, 0x03, 0x11, 0, 0, 0];
const WHITENING: [u8; 20] = [
    0x93, 0xd7, 0x51, 0x21, 0x9c, 0x2f, 0x6c, 0xd0, 0xef, 0x0f, 0xf8, 0x3d, 0xf1, 0x73, 0x20, 0x94,
    0xed, 0x1e, 0x7c, 0xd8,
];

#[derive(Debug, PartialEq, Eq)]
pub enum FrameKind {
    Header { source: String },
    Voice { words: [[u8; 13]; 5] },
    VwVoice { words: [Option<[u8; IMBE_LEN]>; 5] },
    Terminator,
}

/// Build a DN header or, with `end`, a DN terminator.
/// The callsign is space padded to ten bytes and used as source, downlink and uplink.
pub fn header(callsign: &str, end: bool) -> Option<[u8; FRAME_LEN]> {
    call_boundary(callsign, end, DN)
}

/// Build a Voice FR header or terminator with the shared CSD layout.
pub fn vw_header(callsign: &str, end: bool) -> Option<[u8; FRAME_LEN]> {
    call_boundary(callsign, end, VW)
}

fn call_boundary(callsign: &str, end: bool, mode: u8) -> Option<[u8; FRAME_LEN]> {
    let callsign = pad_callsign(callsign)?;
    let fi = if end { FI_TERMINATOR } else { FI_HEADER };
    let mut frame = start_frame(fi, 0, mode);
    let mut csd1 = [0; 20];
    csd1[..10].copy_from_slice(&BROADCAST);
    csd1[10..].copy_from_slice(&callsign);
    let mut csd2 = [0; 20];
    csd2[..10].copy_from_slice(&callsign);
    csd2[10..].copy_from_slice(&callsign);
    let first = encode_dch::<45>(&csd1);
    let second = encode_dch::<45>(&csd2);
    for (i, block) in frame[PAYLOAD..].chunks_exact_mut(BLOCK_LEN).enumerate() {
        block[..9].copy_from_slice(&first[i * 9..][..9]);
        block[9..].copy_from_slice(&second[i * 9..][..9]);
    }
    Some(frame)
}

/// Build one DN communications frame with five already wire-coded VCH words.
/// Supply FICH frame numbers 0 through 6 in order and wrap to 0.
pub fn voice(callsign: &str, frame_number: u8, words: &[[u8; 13]; 5]) -> Option<[u8; FRAME_LEN]> {
    let callsign = pad_callsign(callsign)?;
    let dch = match frame_number {
        0 => BROADCAST,
        1..=3 => callsign,
        4 | 5 => [b' '; 10],
        LAST_TX_FRAME => DN_DT1,
        _ => return None,
    };

    let mut frame = start_frame(FI_VOICE, frame_number, DN);
    let coded = encode_dch::<25>(&dch);
    for (i, block) in frame[PAYLOAD..].chunks_exact_mut(BLOCK_LEN).enumerate() {
        block[..5].copy_from_slice(&coded[i * 5..][..5]);
        block[5..].copy_from_slice(&words[i]);
    }
    Some(frame)
}

/// Build a five-word Voice FR communications frame using the reflector's
/// seven-frame numbering cycle (as in DroidStar).
pub fn vw_voice(frame_number: u8, words: &[[u8; IMBE_LEN]; 5]) -> Option<[u8; FRAME_LEN]> {
    if frame_number > LAST_TX_FRAME {
        return None;
    }
    let mut frame = start_frame(FI_VOICE, frame_number, VW);
    for (block, word) in frame[PAYLOAD..].chunks_exact_mut(VCH_LEN).zip(words) {
        block.copy_from_slice(&ysf_vw::pack(word));
    }
    Some(frame)
}

/// Decode a DN or VW frame. Voice words remain usable when their separate
/// DCH fails CRC.
pub fn decode(frame: &[u8; FRAME_LEN]) -> Option<FrameKind> {
    let fich = frame_fich(frame)?;
    let mode = fich[2] & 3;
    if mode != DN && mode != VW {
        return None;
    }
    match fich[0] >> 6 {
        FI_HEADER => {
            let csd1 = decode_dch::<20>(&collect_dch::<45>(frame))?;
            Some(FrameKind::Header {
                source: read_callsign(&csd1[10..])?,
            })
        }
        FI_VOICE if mode == DN => {
            let words = std::array::from_fn(|i| {
                let start = PAYLOAD + i * BLOCK_LEN + 5;
                let mut word = [0; 13];
                word.copy_from_slice(&frame[start..start + 13]);
                word
            });
            Some(FrameKind::Voice { words })
        }
        FI_VOICE => {
            // Yaesu §4.4 CC0 (FN=0, FT=1): CSD3 and reserved bits occupy
            // the first three slots. The last two slots are ordinary VCH.
            let first_voice = if fich[1] & 0x3f == 1 { 3 } else { 0 };
            let words = std::array::from_fn(|i| {
                (i >= first_voice).then(|| {
                    let start = PAYLOAD + i * VCH_LEN;
                    ysf_vw::unpack(frame[start..start + VCH_LEN].try_into().unwrap())
                })
            });
            Some(FrameKind::VwVoice { words })
        }
        FI_TERMINATOR => Some(FrameKind::Terminator),
        _ => None,
    }
}

/// Read the CRC-checked source callsign from DN communications frame number 1.
/// The DCH of frames 2 and 3 identifies the downlink and uplink instead.
pub fn decode_voice_source(frame: &[u8; FRAME_LEN]) -> Option<String> {
    let fich = frame_fich(frame)?;
    if fich[2] & 3 != DN || fich[0] >> 6 != FI_VOICE || (fich[1] >> 3) & 7 != 1 {
        return None;
    }
    let dch = decode_dch::<10>(&collect_dch::<25>(frame))?;
    read_callsign(&dch)
}

fn pad_callsign(callsign: &str) -> Option<[u8; 10]> {
    let mut field = [b' '; 10];
    if callsign.len() > field.len() || !valid_callsign(callsign) {
        return None;
    }
    field[..callsign.len()].copy_from_slice(callsign.as_bytes());
    Some(field)
}

fn read_callsign(field: &[u8]) -> Option<String> {
    let callsign = std::str::from_utf8(field).ok()?.trim_matches(' ');
    valid_callsign(callsign).then(|| callsign.to_owned())
}

fn valid_callsign(callsign: &str) -> bool {
    callsign.bytes().any(|byte| byte.is_ascii_graphic())
        && callsign
            .bytes()
            .all(|byte| byte == b' ' || byte.is_ascii_graphic())
}

fn start_frame(fi: u8, number: u8, mode: u8) -> [u8; FRAME_LEN] {
    // CS=2, group CQ, a single block, FT=6, direct, and no tone squelch.
    let fields = [(fi << 6) | 0x20, (number << 3) | LAST_TX_FRAME, mode, 0];
    let mut frame = [0; FRAME_LEN];
    frame[..SYNC.len()].copy_from_slice(&SYNC);
    frame[SYNC.len()..PAYLOAD].copy_from_slice(&encode_fich(fields));
    frame
}

fn frame_fich(frame: &[u8; FRAME_LEN]) -> Option<[u8; 4]> {
    if !frame.starts_with(&SYNC) {
        return None;
    }
    decode_fich(&frame[SYNC.len()..PAYLOAD])
}

fn encode_fich(fields: [u8; 4]) -> [u8; FICH_LEN] {
    let crc = crc16(&fields).to_be_bytes();
    let [a, b, c, d] = fields;
    let words = [
        u16::from_be_bytes([a, b]) >> 4,
        u16::from_be_bytes([b & 15, c]),
        u16::from_be_bytes([d, crc[0]]) >> 4,
        u16::from_be_bytes([crc[0] & 15, crc[1]]),
    ];
    let mut data = [0; 12];
    for (out, word) in data.chunks_exact_mut(3).zip(words) {
        out.copy_from_slice(&golay_encode(word).to_be_bytes()[1..]);
    }
    encode_channel(&data)
}

fn decode_fich(coded: &[u8]) -> Option<[u8; 4]> {
    let data = decode_channel(coded);
    let mut fields_and_crc = [0; 6];
    for (out, pair) in fields_and_crc
        .chunks_exact_mut(3)
        .zip(data[..12].chunks_exact(6))
    {
        let first = golay_decode(u32::from_be_bytes([0, pair[0], pair[1], pair[2]]))?;
        let second = golay_decode(u32::from_be_bytes([0, pair[3], pair[4], pair[5]]))?;
        out.copy_from_slice(&((u32::from(first) << 12) | u32::from(second)).to_be_bytes()[1..]);
    }
    let [a, b, c, d, crc_hi, crc_lo] = fields_and_crc;
    let fields = [a, b, c, d];
    (crc16(&fields).to_be_bytes() == [crc_hi, crc_lo]).then_some(fields)
}

// Systematic Golay (23,12) with generator 0xC75, extended by even parity.
pub(crate) const fn golay_encode(data: u16) -> u32 {
    let message = (data as u32) << 11;
    let mut remainder = message;
    let mut bit = 22;
    while bit >= 11 {
        if remainder & (1 << bit) != 0 {
            remainder ^= 0xc75 << (bit - 11);
        }
        bit -= 1;
    }
    let code = message | remainder;
    (code << 1) | (code.count_ones() & 1)
}

static GOLAY_CODEWORDS: [u32; 4096] = {
    let mut words = [0; 4096];
    let mut i = 0;
    while i < words.len() {
        words[i] = golay_encode(i as u16);
        i += 1;
    }
    words
};

fn golay_decode(received: u32) -> Option<u16> {
    decode_golay::<0>(received)
}

pub(crate) fn golay23_decode(received: u32) -> u32 {
    // The punctured (23,12) code is perfect and always has a match.
    u32::from(decode_golay::<1>(received).expect("Golay (23,12) covering radius is three"))
}

fn decode_golay<const SHIFT: u32>(received: u32) -> Option<u16> {
    let systematic = (received >> (12 - SHIFT)) as usize;
    if ((GOLAY_CODEWORDS[systematic] >> SHIFT) ^ received).count_ones() <= 3 {
        return Some(systematic as u16);
    }
    // Both versions have at most one codeword within three bits.
    GOLAY_CODEWORDS
        .iter()
        .position(|codeword| ((codeword >> SHIFT) ^ received).count_ones() <= 3)
        .map(|index| index as u16)
}

fn collect_dch<const N: usize>(frame: &[u8; FRAME_LEN]) -> [u8; N] {
    let mut dch = [0; N];
    let chunk_len = N / 5;
    for (part, block) in dch
        .chunks_exact_mut(chunk_len)
        .zip(frame[PAYLOAD..].chunks_exact(BLOCK_LEN))
    {
        part.copy_from_slice(&block[..chunk_len]);
    }
    dch
}

fn encode_dch<const WIRE: usize>(data: &[u8]) -> [u8; WIRE] {
    let mut protected = [0; 22];
    let (whitened, crc) = protected[..data.len() + 2].split_at_mut(data.len());
    for (out, (byte, mask)) in whitened.iter_mut().zip(data.iter().zip(WHITENING)) {
        *out = byte ^ mask;
    }
    crc.copy_from_slice(&crc16(whitened).to_be_bytes());
    encode_channel(&protected[..data.len() + 2])
}

fn decode_dch<const N: usize>(coded: &[u8]) -> Option<[u8; N]> {
    let protected = decode_channel(coded);
    let (whitened, crc) = protected[..N + 2].split_at(N);
    if crc16(whitened).to_be_bytes() != crc {
        return None;
    }
    Some(std::array::from_fn(|i| whitened[i] ^ WHITENING[i]))
}

// CCITT-162, MSB-first, initial value zero, with an inverted result.
fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let high = crc & 0x8000 != 0;
            crc <<= 1;
            if high {
                crc ^= 0x1021;
            }
        }
    }
    !crc
}

pub(crate) fn read_bit(data: &[u8], index: usize) -> u8 {
    (data[index / 8] >> (7 - index % 8)) & 1
}

pub(crate) fn write_bit(data: &mut [u8], index: usize, bit: u8) {
    data[index / 8] |= bit << (7 - index % 8);
}

// Rate-1/2, constraint length 5. The new bit is the low bit of the register.
fn symbol(register: u8) -> u8 {
    let g1 = (register & 0b11001).count_ones() as u8 & 1;
    let g2 = (register & 0b10111).count_ones() as u8 & 1;
    (g1 << 1) | g2
}

// Twenty rows of dibits, with five columns for FICH/voice DCH or nine for CSD.
fn interleaved_bit(step: usize, wire_bytes: usize) -> usize {
    let columns = wire_bytes / 5;
    2 * (20 * (step % columns) + step / columns)
}

fn encode_channel<const N: usize>(data: &[u8]) -> [u8; N] {
    let mut output = [0; N];
    let mut state = 0;
    let input = (0..data.len() * 8).map(|i| read_bit(data, i));
    for (step, bit) in input.chain([0; 4]).enumerate() {
        let register = (state << 1) | bit;
        let dibit = symbol(register);
        let offset = interleaved_bit(step, N);
        write_bit(&mut output, offset, dibit >> 1);
        write_bit(&mut output, offset + 1, dibit & 1);
        state = register & 15;
    }
    output
}

// Hard-decision Viterbi. The four tail bits terminate the trellis at state zero.
fn decode_channel(coded: &[u8]) -> [u8; 22] {
    let steps = coded.len() * 4;
    let mut trace = [[0u8; 16]; 180];
    let mut metrics = [1000u16; 16];
    metrics[0] = 0;
    for (step, previous) in trace[..steps].iter_mut().enumerate() {
        let offset = interleaved_bit(step, coded.len());
        let received = (read_bit(coded, offset) << 1) | read_bit(coded, offset + 1);
        let mut next = [0; 16];
        for (state, metric) in next.iter_mut().enumerate() {
            let low = state >> 1;
            let high = low | 8;
            let low_cost = metrics[low] + (received ^ symbol(state as u8)).count_ones() as u16;
            let high_cost =
                metrics[high] + (received ^ symbol((state | 16) as u8)).count_ones() as u16;
            let (cost, predecessor) = if low_cost <= high_cost {
                (low_cost, low)
            } else {
                (high_cost, high)
            };
            *metric = cost;
            previous[state] = predecessor as u8;
        }
        metrics = next;
    }
    let mut output = [0; 22];
    let mut state = 0;
    for (step, previous) in trace[..steps].iter().enumerate().rev() {
        if step < steps - 4 {
            write_bit(&mut output, step, state as u8 & 1);
        }
        state = previous[state] as usize;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    // Generated independently of this module from MMDVMHost's Golay, CRC
    // and interleave tables, with DroidStar's DN fields and synthetic VCH.
    const HEADER: &str = "
        d471c9634d213d38a4be3121fc3123cf8280e0944bb300767c4fdc230728
        f3f8ff3c12531183f4c4135f3c18938f33f4b0a5e07fb29226ffbabf15aa
        bfb29907c4baa9a82cd342511b9c75a9ace40f8251111bc6714f0d3ee8be
        499f8f314f09b6a53e499ae425bc3604570e1231a4137c3633c4d59231b8
    ";
    const TERMINATOR: &str = "
        d471c9634de29d38784170c1ff01b883b28296bdc1f300f7378c1c23aad8
        f3f8ff3c12531183f4c4135f3c18938f33f4b0a5e07fb29226ffbabf15aa
        bfb29907c4baa9a82cd342511b9c75a9ace40f8251111bc6714f0d3ee8be
        499f8f314f09b6a53e499ae425bc3604570e1231a4137c3633c4d59231b8
    ";
    const VOICE_0: &str = "
        d471c9634d11cd384dc1f2b1fc46dd8e7283e40e077302e857c51c23f260
        e77bfc86e1000102030405060708090a0b0c485358796d10111213141516
        1718191a1b1ca9f0ebfdce202122232425262728292a2b2c18fb301a5730
        3132333435363738393a3b3c34df1946e0404142434445464748494a4b4c
    ";
    const VOICE_1: &str = "
        d471c9634d11dd40dc62f2a2f333558e501274f00743f08ca1c5df80a637
        c75c136ebd000102030405060708090a0b0ca650ca068a10111213141516
        1718191a1b1c304ea5744d202122232425262728292a2b2c39ba07e03230
        3132333435363738393a3b3cc453c1d96b404142434445464748494a4b4c
    ";
    const VOICE_6: &str = "
        d471c9634d1ded383450f8d1ff46978d828173bd09330210dfc2dc205e98
        d1388b23b4000102030405060708090a0b0c57e73fb76510111213141516
        1718191a1b1c667cb4a631202122232425262728292a2b2c6dd39af38e30
        3132333435363738393a3b3c812487f567404142434445464748494a4b4c
    ";

    fn hex<const N: usize>(text: &str) -> [u8; N] {
        let text: String = text.split_ascii_whitespace().collect();
        assert_eq!(text.len(), N * 2);
        std::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
    }

    fn words() -> [[u8; 13]; 5] {
        std::array::from_fn(|row| std::array::from_fn(|col| (row * 16 + col) as u8))
    }

    // Independent FICH and VCH vectors from MMDVMHost's Golay table and
    // IMBE interleave, with synthetic parameters. CC0 has a deliberately
    // invalid CSD3 to verify that its two VCH words are still usable.
    const VW_FULL: &str = "
        d471c9634d11ce3c70eef2b360a2258e72439b580770b1e259c51dd1671b
        48934312402e78b3ac5803c37c13854a440de39edac9e9f1f1885089fa76
        e76fd6dfbadb08b1a800e3f3300c04d0de4e13b114e0b0beabbef0d36e4f
        f905760fe572c2cc67654e58ca734e7880823e103e73642afc4271d9cf95
    ";
    const VW_MIXED: &str = "
        d471c9634d11fad87a68f29cbf02608e407294ea075310f986c51fd3ad03
        a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5
        a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5000000000000000000abbef0d36e4f
        f905760fe572c2cc67654e58ca734e7880823e103e73642afc4271d9cf95
    ";

    fn imbe_words() -> [[u8; IMBE_LEN]; 5] {
        [
            "0000000000000000000000",
            "ffffffffffffffffffffff",
            "0123456789abcdef012345",
            "fedcba9876543210fedcba",
            "8010204080010204081020",
        ]
        .map(hex)
    }

    #[test]
    fn vw_decodes_full_and_mixed_communications() {
        let full = hex(VW_FULL);
        let words = imbe_words();
        assert_eq!(vw_voice(0, &words), Some(full));
        assert_eq!(vw_voice(7, &words), None);
        assert_eq!(
            decode(&full),
            Some(FrameKind::VwVoice {
                words: words.map(Some)
            })
        );
        let mixed = hex(VW_MIXED);
        assert_eq!(
            decode(&mixed),
            Some(FrameKind::VwVoice {
                words: [None, None, None, Some(words[3]), Some(words[4])],
            })
        );
        assert_eq!(decode_voice_source(&mixed), None);
    }

    #[test]
    fn vw_headers_and_terminators_keep_csd_and_set_dt() {
        let mut start = hex(HEADER);
        start[..30].copy_from_slice(&hex::<30>(
            "d471c9634d213e3c9991312360d5dbcf82409fc24bb0b37c724fddd19253",
        ));
        let mut end = hex(TERMINATOR);
        end[..30].copy_from_slice(&hex::<30>(
            "d471c9634de29e3c456e70c363e54083b242e9ebc1f0b3fd398c1dd13fa3",
        ));
        assert_eq!(vw_header("N0CALL", false), Some(start));
        assert_eq!(vw_header("N0CALL", true), Some(end));
        assert_eq!(
            decode(&start),
            Some(FrameKind::Header {
                source: "N0CALL".into()
            })
        );
        assert_eq!(decode(&end), Some(FrameKind::Terminator));
    }

    #[test]
    fn vw_survives_golay_and_hamming_errors() {
        let mut frame = hex(VW_FULL);
        // Corrupt C0's seed and parity (three bits), and the information
        // bits in C1 (three) and the three Hamming words (one each).
        for bit in [0, 7, 19, 139, 1, 6, 123, 71, 17] {
            frame[PAYLOAD + 2 * VCH_LEN + bit / 8] ^= 0x80 >> (bit % 8);
        }
        assert_eq!(
            decode(&frame),
            Some(FrameKind::VwVoice {
                words: imbe_words().map(Some)
            })
        );
    }

    #[test]
    fn vw_reflector_datagrams_carry_the_reference_air_frame() {
        use crate::ysf::{self, FcsPacket, YsfPacket};

        let reference = hex::<FRAME_LEN>(VW_FULL);
        let frame = vw_voice(0, &imbe_words()).unwrap();
        let mut ysf_wire = [0; 155];
        ysf_wire[..35].copy_from_slice(b"YSFDN0CALL    N0CALL    ALL       \x02");
        ysf_wire[35..].copy_from_slice(&reference);
        assert_eq!(
            ysf::ysf_media("N0CALL", "N0CALL", "ALL", 1, false, &frame),
            Some(ysf_wire)
        );

        let mut fcs_wire = [0; 130];
        fcs_wire[..120].copy_from_slice(&reference);
        fcs_wire[120..].copy_from_slice(b"\x02FCS00299\0");
        assert_eq!(ysf::fcs_media(b"FCS00299", 2, &frame), Some(fcs_wire));

        let Some(YsfPacket::Media(ysf)) = ysf::parse_ysf(&ysf_wire) else {
            panic!("reference YSF media datagram");
        };
        let Some(FcsPacket::Media(fcs)) = ysf::parse_fcs(&fcs_wire) else {
            panic!("reference FCS media datagram");
        };
        for frame in [ysf.frame, fcs.frame] {
            assert_eq!(
                decode(frame),
                Some(FrameKind::VwVoice {
                    words: imbe_words().map(Some)
                })
            );
        }
    }

    #[test]
    fn header_and_terminator_match_reference_frames() {
        let start = hex(HEADER);
        let end = hex(TERMINATOR);
        assert_eq!(header("N0CALL", false), Some(start));
        assert_eq!(header("N0CALL", true), Some(end));
        assert_eq!(
            decode(&start),
            Some(FrameKind::Header {
                source: "N0CALL".into()
            })
        );
        assert_eq!(decode(&end), Some(FrameKind::Terminator));
    }

    #[test]
    fn dn_voice_matches_reference_frames_and_extracts_precoded_words() {
        for (number, fixture) in [(0, VOICE_0), (1, VOICE_1), (6, VOICE_6)] {
            let expected = hex(fixture);
            assert_eq!(voice("N0CALL", number, &words()), Some(expected));
            assert_eq!(decode(&expected), Some(FrameKind::Voice { words: words() }));
            assert_eq!(
                decode_voice_source(&expected).as_deref(),
                (number == 1).then_some("N0CALL")
            );
        }
    }

    #[test]
    fn rejects_bad_sync_other_modes_and_invalid_fich_crc() {
        let mut frame = hex(HEADER);
        frame[0] ^= 1;
        assert_eq!(decode(&frame), None);
        for unsupported_dt in [0, 1] {
            let mut frame = hex(VOICE_1);
            frame[5..30].copy_from_slice(&encode_fich([0x60, 0x0e, unsupported_dt, 0]));
            assert_eq!(decode(&frame), None);
            assert_eq!(decode_voice_source(&frame), None);
        }
        let mut frame = hex(HEADER);
        frame[5..30].copy_from_slice(&hex::<25>(
            "213d38a4b23121fc3118cf8280e08b4bb30076bd4fdc23078f",
        ));
        assert_eq!(decode(&frame), None);
    }

    #[test]
    fn bad_dch_crc_blocks_callsign_but_preserves_voice() {
        let mut frame = hex(VOICE_1);
        for block in frame[30..].chunks_exact_mut(18) {
            block[..5].fill(0);
        }
        assert_eq!(decode_voice_source(&frame), None);
        assert_eq!(decode(&frame), Some(FrameKind::Voice { words: words() }));

        let mut frame = hex(HEADER);
        for block in frame[30..].chunks_exact_mut(18) {
            block[..9].fill(0);
        }
        assert_eq!(decode(&frame), None);
    }

    #[test]
    fn viterbi_recovers_from_single_bit_errors_in_fich_and_csd1() {
        let mut frame = hex(HEADER);
        frame[9] ^= 0x20;
        frame[52] ^= 0x80;
        frame[70] ^= 0x04;
        assert_eq!(
            decode(&frame),
            Some(FrameKind::Header {
                source: "N0CALL".into()
            })
        );
    }

    #[test]
    fn golay_corrects_three_bits_and_rejects_four() {
        // MMDVMHost extended Golay codeword for information bits 0x602.
        let codeword = 0x60206d;
        assert_eq!(golay_encode(0x602), codeword);
        assert_eq!(golay_decode(codeword ^ 0x811000), Some(0x602));
        assert_eq!(golay_decode(codeword ^ 0x811001), None);
    }

    #[test]
    fn rejects_invalid_transmit_arguments() {
        for callsign in ["", "  ", "N0CALLTOOLONG", "N0CÀLL", "N0CALL\n"] {
            assert_eq!(header(callsign, false), None);
            assert_eq!(voice(callsign, 0, &words()), None);
        }
        assert_eq!(voice("N0CALL", 7, &words()), None);
    }
}
