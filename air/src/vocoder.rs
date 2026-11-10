//! Loads `callslot-vocoder.dll`, the mbelib-neo AMBE+2 bridge.

use libloading::{Library, Symbol};
use std::ffi::{c_char, c_void, CStr};
use std::path::PathBuf;

type NewFn = unsafe extern "C" fn() -> *mut c_void;
type FreeFn = unsafe extern "C" fn(*mut c_void);
type ResetFn = unsafe extern "C" fn(*mut c_void);
type EncodeFn = unsafe extern "C" fn(*mut c_void, *const i16, *mut u8) -> i32;
type DecodeFn = unsafe extern "C" fn(*mut c_void, *const u8, *mut i16) -> i32;
type VersionFn = unsafe extern "C" fn() -> *const c_char;

pub struct Vocoder {
    _lib: Library,
    ptr: *mut c_void,
    free: FreeFn,
    reset_fn: ResetFn,
    encode_fn: EncodeFn,
    decode_fn: DecodeFn,
}

impl Vocoder {
    pub fn load() -> Result<Self, String> {
        let path = locate()?;
        let lib = unsafe { Library::new(&path) }
            .map_err(|err| format!("vocoder library {}: {err}", path.display()))?;
        let ptr = unsafe {
            let new: Symbol<NewFn> = lib
                .get(b"cs_vocoder_new")
                .map_err(|err| format!("vocoder symbol: {err}"))?;
            new()
        };
        if ptr.is_null() {
            return Err("vocoder context could not be allocated".into());
        }
        let vocoder = unsafe {
            Self {
                free: *lib
                    .get::<FreeFn>(b"cs_vocoder_free")
                    .map_err(|err| format!("vocoder symbol: {err}"))?,
                reset_fn: *lib
                    .get::<ResetFn>(b"cs_vocoder_reset")
                    .map_err(|err| format!("vocoder symbol: {err}"))?,
                encode_fn: *lib
                    .get::<EncodeFn>(b"cs_encode")
                    .map_err(|err| format!("vocoder symbol: {err}"))?,
                decode_fn: *lib
                    .get::<DecodeFn>(b"cs_decode")
                    .map_err(|err| format!("vocoder symbol: {err}"))?,
                ptr,
                _lib: lib,
            }
        };
        Ok(vocoder)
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
}

impl Drop for Vocoder {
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
