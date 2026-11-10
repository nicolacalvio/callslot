//! Homebrew DMR voice frames.
//!
//! A 55-byte `DMRD` datagram carries one 60 ms slot burst. The 33-byte payload
//! is either a link-control header, three 72-bit AMBE+2 codewords, or a
//! terminator. Slot type uses Golay (20,8), the voice header uses Reed-Solomon
//! (12,9) and BPTC, and the embedded signalling uses a 5-bit checksum with
//! Hamming protection.

use crate::codes::{GOLAY2087, QR1676};

const MS_VOICE_SYNC: [u8; 7] = [0x07, 0xF7, 0xD5, 0xDD, 0x57, 0xDF, 0xD0];
const MS_DATA_SYNC: [u8; 7] = [0x0D, 0x5D, 0x7F, 0x77, 0xFD, 0x75, 0x70];
const SYNC_MASK: [u8; 7] = [0x0F, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xF0];

const DT_VOICE_LC_HEADER: u8 = 1;
const DT_TERMINATOR: u8 = 2;

#[derive(Clone)]
pub struct Call {
    pub src: u32,
    pub dst: u32,
    pub repeater: u32,
    pub slot: u8,
    pub cc: u8,
    pub private_call: bool,
}

pub struct Tx {
    seq: u8,
    stream: u32,
    raw: [bool; 128],
    active: bool,
}

impl Default for Tx {
    fn default() -> Self {
        Self {
            seq: 0,
            stream: 0,
            raw: [false; 128],
            active: false,
        }
    }
}

impl Tx {
    pub fn header(&mut self, call: &Call) -> [u8; 55] {
        self.seq = 0;
        self.stream = fresh_stream();
        self.active = true;
        self.raw = embed_lc(&lc_bytes(call));
        self.packet(call, DT_VOICE_LC_HEADER, None, 0)
    }

    pub fn voice(&mut self, call: &Call, ambe: &[u8; 27]) -> [u8; 55] {
        self.seq = self.seq.wrapping_add(1);
        let n = self.seq.wrapping_sub(1) % 6;
        if n == 0 {
            self.raw = embed_lc(&lc_bytes(call));
        }
        self.packet(call, 0, Some(ambe), n)
    }

    pub fn terminator(&mut self, call: &Call) -> [u8; 55] {
        self.seq = self.seq.wrapping_add(1);
        self.active = false;
        self.packet(call, DT_TERMINATOR, None, 0)
    }

    fn packet(&self, call: &Call, data_type: u8, ambe: Option<&[u8; 27]>, n: u8) -> [u8; 55] {
        let mut frame = [0u8; 55];
        frame[0..4].copy_from_slice(b"DMRD");
        frame[4] = self.seq;
        put24(&mut frame[5..8], call.src);
        put24(&mut frame[8..11], call.dst);
        frame[11..15].copy_from_slice(&call.repeater.to_be_bytes());
        frame[16..20].copy_from_slice(&self.stream.to_le_bytes());

        let mut flags = if call.slot == 1 { 0 } else { 0x80 };
        if call.private_call {
            flags |= 0x40;
        }
        let payload = &mut frame[20..53];
        if let Some(ambe) = ambe {
            place_ambe(payload, ambe);
            if n == 0 {
                flags |= 0x10;
                apply_sync(payload, &MS_VOICE_SYNC);
            } else {
                flags |= n & 0x0F;
                let lcss = write_embedded(payload, &self.raw, n);
                apply_emb(payload, call.cc, lcss);
            }
        } else {
            flags |= 0x20 | (data_type & 0x0F);
            apply_sync(payload, &MS_DATA_SYNC);
            write_slot_type(payload, call.cc, data_type);
            bptc_encode(&protected_lc(call, data_type), payload);
        }
        frame[15] = flags;
        frame
    }
}

pub enum Inbound {
    Voice {
        src: u32,
        dst: u32,
        stream: u32,
        ambe: [u8; 27],
    },
    End {
        src: u32,
        stream: u32,
    },
    Ignore,
}

pub fn parse_inbound(buf: &[u8]) -> Inbound {
    if buf.len() != 55 || &buf[0..4] != b"DMRD" {
        return Inbound::Ignore;
    }
    let flags = buf[15];
    let src = u32::from_be_bytes([0, buf[5], buf[6], buf[7]]);
    let dst = u32::from_be_bytes([0, buf[8], buf[9], buf[10]]);
    let stream = u32::from_le_bytes(buf[16..20].try_into().unwrap());
    if flags & 0x20 != 0 {
        if flags & 0x0F == DT_TERMINATOR {
            return Inbound::End { src, stream };
        }
        return Inbound::Ignore;
    }
    let mut payload = [0u8; 33];
    payload.copy_from_slice(&buf[20..53]);
    Inbound::Voice {
        src,
        dst,
        stream,
        ambe: extract_ambe(&payload),
    }
}

pub fn repeater_id(dmr_id: u32, essid: u8) -> u32 {
    if essid == 0 {
        dmr_id
    } else {
        dmr_id.saturating_mul(100).saturating_add(u32::from(essid - 1))
    }
}

fn fresh_stream() -> u32 {
    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u32)
        .unwrap_or(1);
    let mut x = tick | 1;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    x
}

fn put24(dest: &mut [u8], value: u32) {
    dest[0] = (value >> 16) as u8;
    dest[1] = (value >> 8) as u8;
    dest[2] = value as u8;
}

fn lc_bytes(call: &Call) -> [u8; 9] {
    let mut lc = [0u8; 9];
    lc[0] = if call.private_call { 3 } else { 0 };
    put24(&mut lc[3..6], call.dst);
    put24(&mut lc[6..9], call.src);
    lc
}

fn protected_lc(call: &Call, data_type: u8) -> [u8; 12] {
    let mut lc = [0u8; 12];
    lc[..9].copy_from_slice(&lc_bytes(call));
    let parity = rs129(&lc[..9]);
    let mask = if data_type == DT_TERMINATOR {
        [0x99u8, 0x99, 0x99]
    } else {
        [0x96u8, 0x96, 0x96]
    };
    lc[9] = parity[2] ^ mask[0];
    lc[10] = parity[1] ^ mask[1];
    lc[11] = parity[0] ^ mask[2];
    lc
}

fn place_ambe(payload: &mut [u8], ambe: &[u8; 27]) {
    payload[..13].copy_from_slice(&ambe[..13]);
    payload[13] = ambe[13] & 0xF0;
    payload[19] = ambe[13] & 0x0F;
    payload[20..33].copy_from_slice(&ambe[14..27]);
}

fn extract_ambe(payload: &[u8]) -> [u8; 27] {
    let mut ambe = [0u8; 27];
    ambe[..14].copy_from_slice(&payload[..14]);
    ambe[13] = (ambe[13] & 0xF0) | (payload[19] & 0x0F);
    ambe[14..27].copy_from_slice(&payload[20..33]);
    ambe
}

fn apply_sync(payload: &mut [u8], pattern: &[u8; 7]) {
    for i in 0..7 {
        payload[13 + i] = (payload[13 + i] & !SYNC_MASK[i]) | pattern[i];
    }
}

fn write_slot_type(payload: &mut [u8], cc: u8, data_type: u8) {
    let info = ((cc & 0x0F) << 4) | (data_type & 0x0F);
    let cksum = GOLAY2087[info as usize];
    let b0 = info;
    let b1 = (cksum & 0xFF) as u8;
    let b2 = (cksum >> 8) as u8;
    payload[12] = (payload[12] & 0xC0) | ((b0 >> 2) & 0x3F);
    payload[13] = (payload[13] & 0x0F) | ((b0 << 6) & 0xC0) | ((b1 >> 2) & 0x30);
    payload[19] = (payload[19] & 0xF0) | ((b1 >> 2) & 0x0F);
    payload[20] = (payload[20] & 0x03) | ((b1 << 6) & 0xC0) | ((b2 >> 2) & 0x3C);
}

fn apply_emb(payload: &mut [u8], cc: u8, lcss: u8) {
    let mut word = [0u8; 2];
    word[0] = ((cc & 0x0F) << 4) | ((lcss << 1) & 0x06);
    let cksum = QR1676[((word[0] >> 1) & 0x7F) as usize];
    word[0] = (cksum >> 8) as u8;
    word[1] = (cksum & 0xFF) as u8;
    payload[13] = (payload[13] & 0xF0) | ((word[0] >> 4) & 0x0F);
    payload[14] = (payload[14] & 0x0F) | ((word[0] << 4) & 0xF0);
    payload[18] = (payload[18] & 0xF0) | ((word[1] >> 4) & 0x0F);
    payload[19] = (payload[19] & 0x0F) | ((word[1] << 4) & 0xF0);
}

fn write_embedded(payload: &mut [u8], raw: &[bool; 128], n: u8) -> u8 {
    if (1..5).contains(&n) {
        let block = (n - 1) as usize;
        let mut bits = [false; 40];
        bits[4..36].copy_from_slice(&raw[block * 32..block * 32 + 32]);
        let mut bytes = [0u8; 5];
        for i in 0..5 {
            bytes[i] = pack8(&bits[i * 8..i * 8 + 8]);
        }
        payload[14] = (payload[14] & 0xF0) | (bytes[0] & 0x0F);
        payload[15] = bytes[1];
        payload[16] = bytes[2];
        payload[17] = bytes[3];
        payload[18] = (payload[18] & 0x0F) | (bytes[4] & 0xF0);
        match block {
            0 => 1,
            3 => 2,
            _ => 3,
        }
    } else {
        payload[14] &= 0xF0;
        payload[15] = 0;
        payload[16] = 0;
        payload[17] = 0;
        payload[18] &= 0x0F;
        0
    }
}

fn embed_lc(lc: &[u8; 9]) -> [bool; 128] {
    let mut bits = [false; 72];
    for (i, byte) in lc.iter().enumerate() {
        for bit in 0..8 {
            bits[i * 8 + bit] = byte & (0x80 >> bit) != 0;
        }
    }
    let crc = lc.iter().map(|byte| u32::from(*byte)).sum::<u32>() % 31;
    let mut data = [false; 128];
    data[106] = crc & 0x01 != 0;
    data[90] = crc & 0x02 != 0;
    data[74] = crc & 0x04 != 0;
    data[58] = crc & 0x08 != 0;
    data[42] = crc & 0x10 != 0;

    let mut cursor = 0;
    for index in (0..11)
        .chain(16..27)
        .chain(32..42)
        .chain(48..58)
        .chain(64..74)
        .chain(80..90)
        .chain(96..106)
    {
        data[index] = bits[cursor];
        cursor += 1;
    }
    for row in (0..112).step_by(16) {
        hamming16114(&mut data[row..row + 16]);
    }
    for column in 0..16 {
        data[column + 112] = data[column]
            ^ data[column + 16]
            ^ data[column + 32]
            ^ data[column + 48]
            ^ data[column + 64]
            ^ data[column + 80]
            ^ data[column + 96];
    }
    let mut raw = [false; 128];
    let mut column = 0;
    for index in 0..128 {
        raw[index] = data[column];
        column += 16;
        if column > 127 {
            column -= 127;
        }
    }
    raw
}

fn bptc_encode(lc: &[u8; 12], payload: &mut [u8]) {
    let mut info = [false; 96];
    for (i, byte) in lc.iter().enumerate() {
        for bit in 0..8 {
            info[i * 8 + bit] = byte & (0x80 >> bit) != 0;
        }
    }
    let mut matrix = [false; 196];
    let mut cursor = 0;
    for span in [
        4..=11,
        16..=26,
        31..=41,
        46..=56,
        61..=71,
        76..=86,
        91..=101,
        106..=116,
        121..=131,
    ] {
        for index in span {
            matrix[index] = info[cursor];
            cursor += 1;
        }
    }
    for row in 0..9 {
        let at = row * 15 + 1;
        hamming15113(&mut matrix[at..at + 15]);
    }
    for column in 0..15 {
        let mut bits = [false; 13];
        for row in 0..13 {
            bits[row] = matrix[column + 1 + row * 15];
        }
        hamming1393(&mut bits);
        for row in 0..13 {
            matrix[column + 1 + row * 15] = bits[row];
        }
    }
    let mut raw = [false; 196];
    for index in 0..196 {
        raw[(index * 181) % 196] = matrix[index];
    }
    for index in 0..12 {
        payload[index] = pack8(&raw[index * 8..index * 8 + 8]);
    }
    let split = pack8(&raw[96..104]);
    payload[12] = (payload[12] & 0x3F) | (split & 0xC0);
    payload[20] = (payload[20] & 0xFC) | ((split >> 4) & 0x03);
    for index in 0..12 {
        payload[21 + index] = pack8(&raw[100 + index * 8..108 + index * 8]);
    }
}

fn hamming15113(d: &mut [bool]) {
    d[11] = d[0] ^ d[1] ^ d[2] ^ d[3] ^ d[5] ^ d[7] ^ d[8];
    d[12] = d[1] ^ d[2] ^ d[3] ^ d[4] ^ d[6] ^ d[8] ^ d[9];
    d[13] = d[2] ^ d[3] ^ d[4] ^ d[5] ^ d[7] ^ d[9] ^ d[10];
    d[14] = d[0] ^ d[1] ^ d[2] ^ d[4] ^ d[6] ^ d[7] ^ d[10];
}

fn hamming1393(d: &mut [bool]) {
    d[9] = d[0] ^ d[1] ^ d[3] ^ d[5] ^ d[6];
    d[10] = d[0] ^ d[1] ^ d[2] ^ d[4] ^ d[6] ^ d[7];
    d[11] = d[0] ^ d[1] ^ d[2] ^ d[3] ^ d[5] ^ d[7] ^ d[8];
    d[12] = d[0] ^ d[2] ^ d[4] ^ d[5] ^ d[8];
}

fn hamming16114(d: &mut [bool]) {
    d[11] = d[0] ^ d[1] ^ d[2] ^ d[3] ^ d[5] ^ d[7] ^ d[8];
    d[12] = d[1] ^ d[2] ^ d[3] ^ d[4] ^ d[6] ^ d[8] ^ d[9];
    d[13] = d[2] ^ d[3] ^ d[4] ^ d[5] ^ d[7] ^ d[9] ^ d[10];
    d[14] = d[0] ^ d[1] ^ d[2] ^ d[4] ^ d[6] ^ d[7] ^ d[10];
    d[15] = d[0] ^ d[2] ^ d[5] ^ d[6] ^ d[8] ^ d[9] ^ d[10];
}

fn pack8(bits: &[bool]) -> u8 {
    let mut byte = 0u8;
    for (index, bit) in bits.iter().take(8).enumerate() {
        if *bit {
            byte |= 0x80 >> index;
        }
    }
    byte
}

fn gf_tables() -> &'static ([u8; 512], [u8; 256]) {
    use std::sync::OnceLock;
    static TABLES: OnceLock<([u8; 512], [u8; 256])> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut value = 1u16;
        for i in 0..255 {
            exp[i] = value as u8;
            log[value as usize] = i as u8;
            value <<= 1;
            if value & 0x100 != 0 {
                value ^= 0x11D;
            }
        }
        for i in 255..511 {
            exp[i] = exp[i - 255];
        }
        (exp, log)
    })
}

fn gmul(left: u8, right: u8) -> u8 {
    if left == 0 || right == 0 {
        return 0;
    }
    let (exp, log) = gf_tables();
    exp[usize::from(log[usize::from(left)]) + usize::from(log[usize::from(right)])]
}

fn rs129(message: &[u8]) -> [u8; 4] {
    const POLY: [u8; 3] = [64, 56, 14];
    let mut parity = [0u8; 4];
    for byte in message {
        let mixed = byte ^ parity[2];
        parity[2] = parity[1] ^ gmul(POLY[2], mixed);
        parity[1] = parity[0] ^ gmul(POLY[1], mixed);
        parity[0] = gmul(POLY[0], mixed);
    }
    parity
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Call {
        Call {
            src: 2_220_001,
            dst: 91,
            repeater: 2_220_001,
            slot: 2,
            cc: 1,
            private_call: false,
        }
    }

    #[test]
    fn header_carries_slot_and_sync() {
        let frame = Tx::default().header(&sample());
        assert_eq!(&frame[..4], b"DMRD");
        assert_eq!(frame.len(), 55);
        assert_eq!(frame[15] & 0xA1, 0xA1);
        assert_eq!(frame[33] & 0x0F, 0x0D);
        assert_eq!(u32::from_be_bytes([0, frame[8], frame[9], frame[10]]), 91);
    }

    #[test]
    fn voice_round_trips_the_ambe_bytes() {
        let mut tx = Tx::default();
        let call = sample();
        let _ = tx.header(&call);
        let mut ambe = [0u8; 27];
        for (i, byte) in ambe.iter_mut().enumerate() {
            *byte = 0xA0 | (i as u8);
        }
        let frame = tx.voice(&call, &ambe);
        assert_eq!(frame[15] & 0x10, 0x10);
        match parse_inbound(&frame) {
            Inbound::Voice { ambe: back, dst, .. } => {
                assert_eq!(dst, 91);
                assert_eq!(back[..13], ambe[..13]);
                assert_eq!(back[13] & 0xF0, ambe[13] & 0xF0);
                assert_eq!(back[14..], ambe[14..]);
            }
            _ => panic!("voice frame was not parsed"),
        }
    }

    #[test]
    fn essid_builds_the_repeater_id() {
        assert_eq!(repeater_id(2220001, 0), 2220001);
        assert_eq!(repeater_id(2220001, 1), 222000100);
        assert_eq!(repeater_id(2220001, 2), 222000101);
    }
}
