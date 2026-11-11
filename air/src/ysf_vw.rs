// SPDX-License-Identifier: GPL-2.0-or-later
//! Fusion Voice FR channel coding for 88-bit IMBE parameters.
//!
//! Wire reference: MMDVMHost AMBEFEC.cpp (Jonathan Naylor and Mathias
//! Weyland, GPL-2.0-or-later) and Hamming.cpp (Jonathan Naylor,
//! GPL-2.0-or-later). The permutation and parity checks are computed here.
//! https://github.com/g4klx/MMDVM-Host

use crate::ysf_air::{golay23_decode, golay_encode, read_bit, write_bit};

pub(super) const IMBE_LEN: usize = 11;
pub(super) const VCH_LEN: usize = 18;
const GOLAY_BITS: usize = 23;
const HAMMING_BITS: usize = 15;
const TAIL_START: usize = 4 * GOLAY_BITS + 3 * HAMMING_BITS;

pub(super) fn pack(imbe: &[u8; IMBE_LEN]) -> [u8; VCH_LEN] {
    let mut coded = [0; VCH_LEN];
    for i in 0..4 {
        let data = read_word(imbe, i * 12, 12) as u16;
        write_word(
            &mut coded,
            i * GOLAY_BITS,
            GOLAY_BITS,
            golay_encode(data) >> 1,
        );
    }
    for i in 0..3 {
        let data = read_word(imbe, 48 + i * 11, 11);
        let codeword = (data << 4) | hamming_parity(data);
        write_word(
            &mut coded,
            4 * GOLAY_BITS + i * HAMMING_BITS,
            HAMMING_BITS,
            codeword,
        );
    }
    write_word(&mut coded, TAIL_START, 7, read_word(imbe, 81, 7));
    whiten(&mut coded, read_word(imbe, 0, 12) as u16);

    let mut wire = [0; VCH_LEN];
    for i in 0..VCH_LEN * 8 {
        write_bit(&mut wire, interleaved_index(i), read_bit(&coded, i));
    }
    wire
}

pub(super) fn unpack(wire: &[u8; VCH_LEN]) -> [u8; IMBE_LEN] {
    let mut coded = [0; VCH_LEN];
    for i in 0..VCH_LEN * 8 {
        write_bit(&mut coded, i, read_bit(wire, interleaved_index(i)));
    }
    // Correct C0 before using it as the whitening seed.
    let seed = golay23_decode(read_word(&coded, 0, GOLAY_BITS));
    whiten(&mut coded, seed as u16);

    let mut imbe = [0; IMBE_LEN];
    write_word(&mut imbe, 0, 12, seed);
    for i in 1..4 {
        let codeword = read_word(&coded, i * GOLAY_BITS, GOLAY_BITS);
        write_word(&mut imbe, i * 12, 12, golay23_decode(codeword));
    }
    for i in 0..3 {
        let codeword = read_word(&coded, 4 * GOLAY_BITS + i * HAMMING_BITS, HAMMING_BITS);
        write_word(&mut imbe, 48 + i * 11, 11, hamming_decode(codeword));
    }
    write_word(&mut imbe, 81, 7, read_word(&coded, TAIL_START, 7));
    imbe
}

fn interleaved_index(index: usize) -> usize {
    // Six rows of 24 bits, transposed in pairs of columns. The second
    // column in each pair swaps the two positions within each row pair.
    let row = index / 24;
    let column = index % 24;
    6 * column + (row ^ (column & 1))
}

fn whiten(coded: &mut [u8; VCH_LEN], seed: u16) {
    let mut state = seed << 4;
    for i in GOLAY_BITS..TAIL_START {
        state = state.wrapping_mul(173).wrapping_add(13849);
        coded[i / 8] ^= ((state >> 15) as u8) << (7 - i % 8);
    }
}

fn hamming_parity(data: u32) -> u32 {
    [0x7f0, 0x78e, 0x66d, 0x55b]
        .into_iter()
        .fold(0, |parity, mask| {
            (parity << 1) | ((data & mask).count_ones() & 1)
        })
}

fn hamming_decode(codeword: u32) -> u32 {
    let data = codeword >> 4;
    let syndrome = hamming_parity(data) ^ (codeword & 15);
    // Only information bits need correction. Parity-bit syndromes are
    // the four powers of two and never match an information bit.
    match (0..11).find(|bit| hamming_parity(1 << bit) == syndrome) {
        Some(bit) => data ^ (1 << bit),
        None => data,
    }
}

fn read_word(bytes: &[u8], start: usize, count: usize) -> u32 {
    (start..start + count).fold(0, |word, index| {
        (word << 1) | u32::from(read_bit(bytes, index))
    })
}

fn write_word(bytes: &mut [u8], start: usize, count: usize, word: u32) {
    for i in 0..count {
        write_bit(bytes, start + i, ((word >> (count - i - 1)) & 1) as u8);
    }
}
