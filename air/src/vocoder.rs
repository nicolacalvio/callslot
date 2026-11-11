//! Loads the native mbelib-neo bridge for AMBE+2 and P25 IMBE.

use libloading::{Library, Symbol};
use std::ffi::{c_char, c_void, CStr};
use std::path::PathBuf;

type NewFn = unsafe extern "C" fn() -> *mut c_void;
type FreeFn = unsafe extern "C" fn(*mut c_void);
type ResetFn = unsafe extern "C" fn(*mut c_void);
type EncodeFn = unsafe extern "C" fn(*mut c_void, *const i16, *mut u8) -> i32;
type DecodeFn = unsafe extern "C" fn(*mut c_void, *const u8, *mut i16) -> i32;
type VersionFn = unsafe extern "C" fn() -> *const c_char;

// Bridge-specific status for older DLLs with only the framed AMBE API.
const RAW_AMBE_UNAVAILABLE: i32 = -3;

/// Stateful AMBE2450 codec. Raw and DMR methods share history in each direction.
pub struct Vocoder {
    _lib: Library,
    ptr: *mut c_void,
    free: FreeFn,
    reset_fn: ResetFn,
    encode_fn: EncodeFn,
    decode_fn: DecodeFn,
    encode_raw_fn: Option<EncodeFn>,
    decode_raw_fn: Option<DecodeFn>,
}

impl Vocoder {
    pub fn load() -> Result<Self, String> {
        let path = locate()?;
        let lib = unsafe { Library::new(&path) }
            .map_err(|err| format!("vocoder library {}: {err}", path.display()))?;
        let symbol_error = |err| format!("vocoder symbol: {err}");
        let (new, free, reset_fn, encode_fn, decode_fn, encode_raw_fn, decode_raw_fn) = unsafe {
            (
                *lib.get::<NewFn>(b"cs_vocoder_new").map_err(symbol_error)?,
                *lib.get::<FreeFn>(b"cs_vocoder_free")
                    .map_err(symbol_error)?,
                *lib.get::<ResetFn>(b"cs_vocoder_reset")
                    .map_err(symbol_error)?,
                *lib.get::<EncodeFn>(b"cs_encode").map_err(symbol_error)?,
                *lib.get::<DecodeFn>(b"cs_decode").map_err(symbol_error)?,
                lib.get::<EncodeFn>(b"cs_encode_raw")
                    .ok()
                    .map(|symbol| *symbol),
                lib.get::<DecodeFn>(b"cs_decode_raw")
                    .ok()
                    .map(|symbol| *symbol),
            )
        };
        let ptr = unsafe { new() };
        if ptr.is_null() {
            return Err("vocoder context could not be allocated".into());
        }
        Ok(Self {
            _lib: lib,
            ptr,
            free,
            reset_fn,
            encode_fn,
            decode_fn,
            encode_raw_fn,
            decode_raw_fn,
        })
    }

    pub fn version() -> Result<String, String> {
        let path = locate()?;
        let lib = unsafe { Library::new(&path) }.map_err(|err| err.to_string())?;
        unsafe {
            let version: Symbol<VersionFn> = lib
                .get(b"cs_mbe_version")
                .map_err(|err| err.to_string())?;
            let text = CStr::from_ptr(version());
            Ok(text.to_string_lossy().into_owned())
        }
    }

    pub fn reset(&self) {
        unsafe { (self.reset_fn)(self.ptr) };
    }

    pub fn encode(&self, pcm: &[i16; 160]) -> Result<[u8; 9], i32> {
        let mut ambe = [0u8; 9];
        let status = unsafe { (self.encode_fn)(self.ptr, pcm.as_ptr(), ambe.as_mut_ptr()) };
        if status < 0 {
            Err(status)
        } else {
            Ok(ambe)
        }
    }

    pub fn decode(&self, ambe: &[u8; 9]) -> Result<[i16; 160], i32> {
        let mut pcm = [0i16; 160];
        let status = unsafe { (self.decode_fn)(self.ptr, ambe.as_ptr(), pcm.as_mut_ptr()) };
        if status < 0 {
            Err(status)
        } else {
            Ok(pcm)
        }
    }

    /// Encodes 20 ms of 8 kHz PCM as 49 unpacked AMBE2450 parameter bits in
    /// mbelib-neo `ambe_d` order, before air-interface FEC or interleaving.
    /// Returns `Err(-3)` if the loaded bridge lacks raw AMBE support.
    pub fn encode_ambe2450(&self, pcm: &[i16; 160]) -> Result<[u8; 49], i32> {
        let encode = self.encode_raw_fn.ok_or(RAW_AMBE_UNAVAILABLE)?;
        let mut bits = [0; 49];
        let status = unsafe { encode(self.ptr, pcm.as_ptr(), bits.as_mut_ptr()) };
        if status < 0 {
            Err(status)
        } else {
            Ok(bits)
        }
    }

    /// Decodes 49 unpacked AMBE2450 parameter bits in mbelib-neo `ambe_d`
    /// order. Each byte must be 0 or 1. An older bridge returns `Err(-3)`.
    pub fn decode_ambe2450(&self, bits: &[u8; 49]) -> Result<[i16; 160], i32> {
        let decode = self.decode_raw_fn.ok_or(RAW_AMBE_UNAVAILABLE)?;
        let mut pcm = [0; 160];
        let status = unsafe { decode(self.ptr, bits.as_ptr(), pcm.as_mut_ptr()) };
        if status < 0 {
            Err(status)
        } else {
            Ok(pcm)
        }
    }
}

impl Drop for Vocoder {
    fn drop(&mut self) {
        unsafe { (self.free)(self.ptr) };
    }
}

/// Stateful P25 Phase 1 vocoder for 20 ms of 8 kHz PCM and raw IMBE payloads.
pub struct ImbeVocoder {
    _lib: Library,
    ptr: *mut c_void,
    free: FreeFn,
    reset_fn: ResetFn,
    encode_fn: EncodeFn,
    decode_fn: DecodeFn,
}

impl ImbeVocoder {
    pub fn load() -> Result<Self, String> {
        let path = locate()?;
        let lib = unsafe { Library::new(&path) }
            .map_err(|err| format!("vocoder library {}: {err}", path.display()))?;
        let symbol_error = |err| format!("IMBE vocoder symbol in {}: {err}", path.display());
        let (new, free, reset_fn, encode_fn, decode_fn) = unsafe {
            (
                *lib.get::<NewFn>(b"cs_imbe_vocoder_new")
                    .map_err(symbol_error)?,
                *lib.get::<FreeFn>(b"cs_imbe_vocoder_free")
                    .map_err(symbol_error)?,
                *lib.get::<ResetFn>(b"cs_imbe_vocoder_reset")
                    .map_err(symbol_error)?,
                *lib.get::<EncodeFn>(b"cs_imbe_encode")
                    .map_err(symbol_error)?,
                *lib.get::<DecodeFn>(b"cs_imbe_decode")
                    .map_err(symbol_error)?,
            )
        };
        let ptr = unsafe { new() };
        if ptr.is_null() {
            return Err("IMBE vocoder context could not be allocated".into());
        }
        Ok(Self {
            _lib: lib,
            ptr,
            free,
            reset_fn,
            encode_fn,
            decode_fn,
        })
    }

    pub fn reset(&mut self) {
        unsafe { (self.reset_fn)(self.ptr) };
    }

    pub fn encode(&mut self, pcm: &[i16; 160]) -> Result<[u8; 11], i32> {
        let mut imbe = [0u8; 11];
        let status = unsafe { (self.encode_fn)(self.ptr, pcm.as_ptr(), imbe.as_mut_ptr()) };
        if status < 0 {
            Err(status)
        } else {
            Ok(imbe)
        }
    }

    pub fn decode(&mut self, imbe: &[u8; 11]) -> Result<[i16; 160], i32> {
        let mut pcm = [0i16; 160];
        let status = unsafe { (self.decode_fn)(self.ptr, imbe.as_ptr(), pcm.as_mut_ptr()) };
        if status < 0 {
            Err(status)
        } else {
            Ok(pcm)
        }
    }
}

impl Drop for ImbeVocoder {
    fn drop(&mut self) {
        unsafe { (self.free)(self.ptr) };
    }
}

fn locate() -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Ok(path) = std::env::var("CALLSLOT_VOCODER") {
        candidates.push(PathBuf::from(path));
    }
    candidates.push(PathBuf::from(env!("CS_VOCODER_DLL")));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in ["libcallslot-vocoder.so", "callslot-vocoder.dll"] {
                candidates.push(dir.join(name));
            }
        }
    }
    for name in ["libcallslot-vocoder.so", "callslot-vocoder.dll"] {
        candidates.push(PathBuf::from(name));
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| "mbelib-neo bridge library was not found".into())
}

pub fn self_test() -> Result<String, String> {
    let version = Vocoder::version()?;
    let vocoder = Vocoder::load()?;
    let mut loudest = 0.0f64;
    for frame in 0..12 {
        let mut pcm = [0i16; 160];
        for (index, sample) in pcm.iter_mut().enumerate() {
            let angle = (frame * 160 + index) as f64 * 800.0 * std::f64::consts::TAU / 8000.0;
            *sample = (angle.sin() * 9000.0) as i16;
        }
        let ambe = vocoder.encode(&pcm).map_err(|err| format!("encode {err}"))?;
        let back = vocoder.decode(&ambe).map_err(|err| format!("decode {err}"))?;
        let energy = rms(&back);
        if energy > loudest {
            loudest = energy;
        }
    }
    if loudest < 200.0 {
        return Err(format!(
            "round trip stayed quiet ({loudest:.0}), mbelib-neo did not decode its own voice"
        ));
    }
    Ok(format!("{version}  tone rms {loudest:.0}"))
}

fn rms(pcm: &[i16]) -> f64 {
    let total: f64 = pcm.iter().map(|sample| (*sample as f64).powi(2)).sum();
    (total / pcm.len() as f64).sqrt()
}

#[cfg(test)]
mod tests {
    use super::{rms, ImbeVocoder, Vocoder};

    #[test]
    fn raw_ambe2450_round_trip() {
        let encoder = Vocoder::load().unwrap();
        let decoder = Vocoder::load().unwrap();
        let pcm = [0, 5290, 8560, 8560, 5290, 0, -5290, -8560, -8560, -5290];
        let pcm = std::array::from_fn(|i| pcm[i % pcm.len()]);
        let first = encoder.encode_ambe2450(&pcm).unwrap();
        let mut loudest = rms(&decoder.decode_ambe2450(&first).unwrap());
        for _ in 1..12 {
            let bits = encoder.encode_ambe2450(&pcm).unwrap();
            assert!(bits.iter().all(|&bit| bit <= 1));
            loudest = loudest.max(rms(&decoder.decode_ambe2450(&bits).unwrap()));
        }
        assert!(
            loudest > 200.0,
            "raw AMBE2450 round trip RMS was {loudest:.0}"
        );

        encoder.reset();
        assert_eq!(encoder.encode_ambe2450(&pcm).unwrap(), first);
    }

    #[test]
    fn raw_ambe2450_rejects_nonbinary_bits() {
        let decoder = Vocoder::load().unwrap();
        for invalid_bit in [2, 255] {
            let mut bits = [0; 49];
            bits[48] = invalid_bit;
            assert_eq!(decoder.decode_ambe2450(&bits), Err(-2));
        }
    }

    #[test]
    fn imbe_round_trip_and_reset() {
        let mut vocoder = ImbeVocoder::load().unwrap();
        let mut fresh = ImbeVocoder::load().unwrap();
        let mut loudest = 0.0f64;
        for frame in 0..13 {
            let pcm = std::array::from_fn(|index| {
                let angle = (frame * 160 + index) as f64 * std::f64::consts::TAU / 10.0;
                (angle.sin() * 9000.0) as i16
            });
            let imbe = vocoder.encode(&pcm).unwrap();
            // IMBE parameter bit 87 is the alternating sync bit.
            assert_eq!(imbe[10] & 1, (frame & 1) as u8);
            loudest = loudest.max(rms(&vocoder.decode(&imbe).unwrap()));
        }
        assert!(loudest > 200.0, "IMBE round trip RMS was {loudest:.0}");

        vocoder.reset();
        let pcm = [0; 160];
        assert_eq!(vocoder.encode(&pcm).unwrap(), fresh.encode(&pcm).unwrap());
    }
}
