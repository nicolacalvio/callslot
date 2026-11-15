use std::collections::VecDeque;

pub const FORMAT: &str = "dmr-ambe-v1";
const WORD_BYTES: usize = 9;
const BURST_BYTES: usize = 3 * WORD_BYTES;
// A valid encoded frame from 20 ms of silent PCM, verified with mbelib-neo.
const SILENCE: [u8; WORD_BYTES] = [0x00, 0x00, 0x02, 0x26, 0x41, 0x70, 0x14, 0x04, 0x05];

#[derive(Default)]
pub struct BrowserAmbe(VecDeque<[u8; WORD_BYTES]>);

impl BrowserAmbe {
    pub fn push(&mut self, bytes: &[u8]) {
        const MAX_WORDS: usize = 50;
        if let Ok(word) = bytes.try_into() {
            if self.0.len() >= MAX_WORDS {
                self.0.pop_front();
            }
            self.0.push_back(word);
        }
    }

    pub fn ready(&self) -> bool {
        self.0.len() >= 6
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn burst(&mut self, ending: bool) -> [u8; BURST_BYTES] {
        let consume = ending || self.0.len() >= 3;
        let mut burst = [0; BURST_BYTES];
        for frame in burst.chunks_exact_mut(WORD_BYTES) {
            let word = if consume { self.0.pop_front() } else { None };
            frame.copy_from_slice(&word.unwrap_or(SILENCE));
        }
        burst
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_partial_burst_until_ptt_release_then_pads_with_valid_silence() {
        let mut queue = BrowserAmbe::default();
        queue.push(&[7; 320]);
        assert!(queue.is_empty());
        queue.push(&[1; 9]);
        queue.push(&[2; 9]);
        assert_eq!(queue.burst(false), SILENCE.repeat(3).as_slice());
        let tail = queue.burst(true);
        assert_eq!(&tail[..18], &[[1; 9], [2; 9]].concat());
        assert_eq!(&tail[18..], &SILENCE);
        assert!(queue.is_empty());
    }
}
