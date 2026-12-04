//! Fixed-size ABI for the three upstream descriptor clients. Each handle belongs to one worker.
use std::{ffi::c_void, ptr::NonNull};

unsafe extern "C" {
    fn ff_fluid_create(sr: f64) -> *mut c_void;
    fn ff_fluid_frames(
        p: *mut c_void,
        pcm: *const f32,
        n: usize,
        out: *mut f64,
        count: usize,
    ) -> bool;
    fn ff_fluid_gate(pcm: *const f32, n: usize, out: *mut f32, db: f64) -> bool;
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

impl Clients {
    pub(super) fn frames(&mut self, pcm: &[f32]) -> Result<Vec<[f64; 32]>, String> {
        let mut out = vec![[0.; 32]; 1 + pcm.len() / 256];
        if unsafe {
            ff_fluid_frames(
                self.0.as_ptr(),
                pcm.as_ptr(),
                pcm.len(),
                out.as_mut_ptr().cast(),
                out.len(),
            )
        } {
            Ok(out)
        } else {
            Err("FluCoMa trajectory failed".into())
        }
    }
}
pub(super) fn gate(pcm: &[f32], db: f64) -> Result<Vec<f32>, String> {
    let mut out = vec![0.; pcm.len()];
    if unsafe { ff_fluid_gate(pcm.as_ptr(), pcm.len(), out.as_mut_ptr(), db) } {
        Ok(out)
    } else {
        Err("FluCoMa AmpGate failed".into())
    }
}
pub(super) fn stats(mut x: Vec<f64>) -> Option<[f64; 7]> {
    unsafe extern "C" {
        fn ff_fluid_stats(x: *mut f64, n: usize, out: *mut f64) -> bool;
    }
    let mut out = [0.; 7];
    unsafe { ff_fluid_stats(x.as_mut_ptr(), x.len(), out.as_mut_ptr()) }.then_some(out)
}
pub(super) fn spikes(pcm: &[f32], scale: f64, novelty: bool) -> Result<Vec<f32>, String> {
    unsafe extern "C" {
        fn ff_fluid_spikes(
            x: *const f32,
            n: usize,
            out: *mut f32,
            scale: f64,
            novelty: bool,
        ) -> bool;
    }
    let mut out = vec![0.; pcm.len()];
    unsafe { ff_fluid_spikes(pcm.as_ptr(), pcm.len(), out.as_mut_ptr(), scale, novelty) }
        .then_some(out)
        .ok_or_else(|| "FluCoMa RT slice client failed".into())
}
