//! Fixed-size ABI for the three upstream descriptor clients. Each handle belongs to one worker.
use std::{ffi::c_void, ptr::NonNull};

unsafe extern "C" {
    fn ff_fluid_create(sr: f64) -> *mut c_void;
    fn ff_fluid_destroy(handle: *mut c_void);
    fn ff_fluid_means(handle: *mut c_void, pcm: *const f32, n: usize, out: *mut f64) -> bool;
}
pub(super) struct Clients(NonNull<c_void>);
impl Clients {
    pub(super) fn new(sr: f64) -> Result<Self, String> {
        // The constructor returns null on C++ exceptions.
        NonNull::new(unsafe { ff_fluid_create(sr) })
            .map(Self)
            .ok_or_else(|| "FluCoMa client initialization failed".into())
    }
    pub(super) fn means(&mut self, pcm: &[f32]) -> Result<[f64; 32], String> {
        let mut out = [0.; 32];
        // Both buffers live for the call. The bridge synchronously writes 13+12+7 doubles.
        if unsafe { ff_fluid_means(self.0.as_ptr(), pcm.as_ptr(), pcm.len(), out.as_mut_ptr()) }
            && out.iter().all(|v| v.is_finite())
        {
            Ok(out)
        } else {
            Err("FluCoMa descriptor processing failed or returned non-finite data".into())
        }
    }
}
impl Drop for Clients {
    fn drop(&mut self) {
        unsafe { ff_fluid_destroy(self.0.as_ptr()) }
    }
}
