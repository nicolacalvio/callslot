// SPDX-License-Identifier: GPL-2.0-or-later

use libloading::Library;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::NonNull;

type New = unsafe extern "C" fn() -> *mut c_void;
type Free = unsafe extern "C" fn(*mut c_void);
type Reset = unsafe extern "C" fn(*mut c_void);
type Encode = unsafe extern "C" fn(*mut c_void, *const i16, *mut u8) -> i32;
type Decode = unsafe extern "C" fn(*mut c_void, *const u8, *mut i16) -> i32;

pub(super) struct Codec {
    ptr: NonNull<c_void>,
    free: Free,
    reset: Reset,
    encode: Encode,
    decode: Decode,
    _library: Library,
}

impl Codec {
    pub(super) fn load() -> Result<Self, ()> {
        let library_name = if cfg!(windows) {
            "callslot-vocoder.dll"
        } else {
            "libcallslot-vocoder.so"
        };
        let paths = [
            std::env::var_os("CALLSLOT_VOCODER").map(PathBuf::from),
            Some(PathBuf::from(env!("CS_VOCODER_DLL"))),
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join(library_name))),
            Some(PathBuf::from(library_name)),
        ];
        let path = paths
            .into_iter()
            .flatten()
            .find(|path| path.is_file())
            .ok_or(())?;
        // The Callslot bridge exports these signatures. Keep the library
        // loaded until the codec state has been freed.
        unsafe {
            let library = Library::new(path).map_err(|_| ())?;
            let new = *library.get::<New>(b"cs_dstar_new").map_err(|_| ())?;
            let free = *library.get::<Free>(b"cs_dstar_free").map_err(|_| ())?;
            let reset = *library.get::<Reset>(b"cs_dstar_reset").map_err(|_| ())?;
            let encode = *library.get::<Encode>(b"cs_dstar_encode").map_err(|_| ())?;
            let decode = *library.get::<Decode>(b"cs_dstar_decode").map_err(|_| ())?;
            let ptr = NonNull::new(new()).ok_or(())?;
            Ok(Self {
                ptr,
                free,
                reset,
                encode,
                decode,
                _library: library,
            })
        }
    }

    pub(super) fn reset(&mut self) {
        unsafe { (self.reset)(self.ptr.as_ptr()) };
    }

    pub(super) fn encode(&mut self, pcm: &[i16; 160]) -> Result<[u8; 9], i32> {
        let mut bytes = [0; 9];
        let result = unsafe { (self.encode)(self.ptr.as_ptr(), pcm.as_ptr(), bytes.as_mut_ptr()) };
        if result < 0 {
            return Err(result);
        }
        Ok(bytes)
    }

    pub(super) fn decode(&mut self, bytes: &[u8; 9]) -> Result<[i16; 160], i32> {
        let mut pcm = [0; 160];
        let result = unsafe { (self.decode)(self.ptr.as_ptr(), bytes.as_ptr(), pcm.as_mut_ptr()) };
        if result < 0 {
            return Err(result);
        }
        Ok(pcm)
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        unsafe { (self.free)(self.ptr.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::Codec;

    #[test]
    fn dstar_ambe_preserves_a_tone() {
        let mut encoder = Codec::load().unwrap();
        let mut decoder = Codec::load().unwrap();
        let input = std::array::from_fn(|i| {
            (9000.0 * (std::f32::consts::TAU * i as f32 / 10.0).sin()) as i16
        });
        let mut output = [0; 160];
        for _ in 0..12 {
            output = decoder.decode(&encoder.encode(&input).unwrap()).unwrap();
        }
        let rms = (output
            .iter()
            .map(|&value| f64::from(value).powi(2))
            .sum::<f64>()
            / output.len() as f64)
            .sqrt();
        assert!(rms > 1000.0, "decoded RMS {rms}");
    }
}
