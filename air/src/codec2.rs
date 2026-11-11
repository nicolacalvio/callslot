//! Codec2 3200, using the public Codec2 C API.

use libloading::Library;
use std::ffi::{c_int, c_void};
use std::ptr::NonNull;

type Create = unsafe extern "C" fn(c_int) -> *mut c_void;
type Destroy = unsafe extern "C" fn(*mut c_void);
type Size = unsafe extern "C" fn(*mut c_void) -> c_int;
type Encode = unsafe extern "C" fn(*mut c_void, *mut u8, *mut i16);
type Decode = unsafe extern "C" fn(*mut c_void, *mut i16, *const u8);

const MODE_3200: c_int = 0;
pub const SAMPLES: usize = 160;
pub const BYTES: usize = 8;

pub struct Codec2 {
    context: NonNull<c_void>,
    destroy: Destroy,
    encode: Encode,
    decode: Decode,
    _library: Library,
}

impl Codec2 {
    pub fn load() -> Result<Self, String> {
        let library = if let Some(path) = std::env::var_os("CALLSLOT_CODEC2") {
            unsafe { Library::new(path) }.map_err(|err| err.to_string())?
        } else {
            let names: &[&str] = if cfg!(windows) {
                &["codec2.dll", "libcodec2.dll"]
            } else if cfg!(target_os = "macos") {
                &["libcodec2.dylib"]
            } else {
                &["libcodec2.so.1.0", "libcodec2.so.1.2", "libcodec2.so"]
            };
            names
                .iter()
                .find_map(|name| unsafe { Library::new(name).ok() })
                .ok_or("Codec2 library was not found")?
        };
        unsafe {
            let create = *library
                .get::<Create>(b"codec2_create")
                .map_err(|err| err.to_string())?;
            let destroy = *library
                .get::<Destroy>(b"codec2_destroy")
                .map_err(|err| err.to_string())?;
            let samples = *library
                .get::<Size>(b"codec2_samples_per_frame")
                .map_err(|err| err.to_string())?;
            let bits = *library
                .get::<Size>(b"codec2_bits_per_frame")
                .map_err(|err| err.to_string())?;
            let encode = *library
                .get::<Encode>(b"codec2_encode")
                .map_err(|err| err.to_string())?;
            let decode = *library
                .get::<Decode>(b"codec2_decode")
                .map_err(|err| err.to_string())?;
            let context = NonNull::new(create(MODE_3200)).ok_or("Codec2 mode 3200 unavailable")?;
            let codec = Self {
                context,
                destroy,
                encode,
                decode,
                _library: library,
            };
            if samples(context.as_ptr()) as usize != SAMPLES
                || bits(context.as_ptr()) as usize != BYTES * 8
            {
                return Err("Unexpected Codec2 frame size".into());
            }
            Ok(codec)
        }
    }

    pub fn encode(&mut self, mut pcm: [i16; SAMPLES]) -> [u8; BYTES] {
        let mut encoded = [0; BYTES];
        unsafe {
            (self.encode)(
                self.context.as_ptr(),
                encoded.as_mut_ptr(),
                pcm.as_mut_ptr(),
            )
        };
        encoded
    }

    pub fn decode(&mut self, encoded: &[u8; BYTES]) -> [i16; SAMPLES] {
        let mut pcm = [0; SAMPLES];
        unsafe { (self.decode)(self.context.as_ptr(), pcm.as_mut_ptr(), encoded.as_ptr()) };
        pcm
    }
}

impl Drop for Codec2 {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.context.as_ptr()) };
    }
}

pub fn self_test() -> Result<(), String> {
    let mut encoder = Codec2::load()?;
    let mut decoder = Codec2::load()?;
    let samples = std::array::from_fn(|n| (f32::sin(n as f32 * 0.37) * 8000.0) as i16);
    let mut peak = 0;
    for _ in 0..8 {
        let decoded = decoder.decode(&encoder.encode(samples));
        peak = peak.max(
            decoded
                .iter()
                .copied()
                .map(i16::unsigned_abs)
                .max()
                .unwrap_or(0),
        );
    }
    if peak < 100 {
        return Err("Codec2 3200 decoded no voice".into());
    }
    Ok(())
}
