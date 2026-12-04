//! Each upstream handle is confined to the corpus worker. No pointers outlive their Rust buffers.
use super::R;
use std::{ffi::c_void, ptr::NonNull};
unsafe extern "C" {
    fn ff_corpus_fit(
        x: *const f64,
        n: i32,
        d: i32,
        mu: *mut f64,
        sd: *mut f64,
        z: *mut f64,
        restore: bool,
    ) -> *mut c_void;
    fn ff_corpus_flatten(
        x: *const f64,
        rows: i32,
        cols: i32,
        by_column: bool,
        out: *mut f32,
    ) -> bool;
    fn ff_corpus_free(h: *mut c_void);
    fn ff_corpus_knn(h: *mut c_void, row: i32, k: i32, ids: *mut i32, dist: *mut f64) -> bool;
    fn ff_corpus_filter(h: *mut c_void, col: i32, op: i32, value: f64, ids: *mut i32) -> i32;
    fn ff_corpus_predict(
        h: *mut c_void,
        method: i32,
        k: i32,
        rows: *const i32,
        targets: *const f64,
        count: i32,
        x: *const f64,
        n: i32,
        width: i32,
        out: *mut f64,
    ) -> bool;
}
pub(super) struct Engine {
    h: NonNull<c_void>,
    pub n: usize,
    pub d: usize,
    pub z: Vec<f64>,
    pub mean: Vec<f64>,
    pub scale: Vec<f64>,
}
impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { ff_corpus_free(self.h.as_ptr()) }
    }
}
impl Engine {
    pub fn fit(x: &[f64], d: usize) -> R<Self> {
        Self::build(x, d, None)
    }
    pub fn restore(x: &[f64], d: usize, mu: &[f64], sd: &[f64]) -> R<Self> {
        if mu.len() != d
            || sd.len() != d
            || mu.iter().any(|x| !x.is_finite())
            || sd.iter().any(|x| !x.is_finite() || *x <= 0.)
        {
            return Err("Invalid saved scaler".into());
        }
        Self::build(x, d, Some((mu, sd)))
    }
    fn build(x: &[f64], d: usize, saved: Option<(&[f64], &[f64])>) -> R<Self> {
        if d == 0
            || x.is_empty()
            || x.len() % d != 0
            || x.len() > 8_000_000
            || !x.iter().all(|v| v.is_finite())
        {
            return Err("Invalid corpus matrix or more than 8 million feature values".into());
        }
        let n = x.len() / d;
        let (mut mean, mut scale, mut z) = (vec![0.; d], vec![0.; d], vec![0.; x.len()]);
        if let Some((mu, sd)) = saved {
            mean.copy_from_slice(mu);
            scale.copy_from_slice(sd);
        }
        let h = NonNull::new(unsafe {
            ff_corpus_fit(
                x.as_ptr(),
                n as i32,
                d as i32,
                mean.as_mut_ptr(),
                scale.as_mut_ptr(),
                z.as_mut_ptr(),
                saved.is_some(),
            )
        })
        .ok_or("FluCoMa dataset fit failed")?;
        Ok(Self {
            h,
            n,
            d,
            z,
            mean,
            scale,
        })
    }
    pub fn neighbors(&self, row: usize, k: usize) -> R<Vec<(usize, f64)>> {
        if row >= self.n || k == 0 || k > self.n {
            return Err("Invalid neighbor count or row".into());
        }
        let (mut ids, mut d) = (vec![0; k], vec![0.; k]);
        if !unsafe {
            ff_corpus_knn(
                self.h.as_ptr(),
                row as i32,
                k as i32,
                ids.as_mut_ptr(),
                d.as_mut_ptr(),
            )
        } {
            return Err("KDTree query failed".into());
        }
        Ok(ids
            .into_iter()
            .zip(d)
            .map(|(i, d)| (i as usize, d))
            .collect())
    }
    pub fn filter(&self, col: usize, op: &str, v: f64) -> R<Vec<usize>> {
        let i = ["==", "!=", "<", "<=", ">", ">="]
            .iter()
            .position(|x| *x == op)
            .ok_or("Unknown comparison")?;
        if col >= self.d || !v.is_finite() {
            return Err("Invalid column or value".into());
        }
        let mut ids = vec![0; self.n];
        let n =
            unsafe { ff_corpus_filter(self.h.as_ptr(), col as i32, i as i32, v, ids.as_mut_ptr()) };
        if n < 0 {
            return Err("DataSetQuery failed".into());
        }
        Ok(ids[..n as usize].iter().map(|i| *i as usize).collect())
    }
    pub fn predict(
        &self,
        m: i32,
        k: usize,
        rows: &[i32],
        ys: &[f64],
        query: &[f64],
    ) -> R<Vec<f64>> {
        if query.is_empty()
            || query.len() % self.d != 0
            || query.len() > 8_000_000
            || !query.iter().all(|x| x.is_finite())
            || rows.len() != ys.len()
            || rows.iter().any(|&i| i < 0 || i as usize >= self.n)
            || !ys.iter().all(|v| v.is_finite())
            || k == 0
        {
            return Err("Invalid prediction input".into());
        }
        match m {
            0 if k <= self.n.min(128) && self.n * k <= 8_000_000 => (),
            1 if self.n >= 2 && k <= self.n.min(self.d) => (),
            2 if k == 1 && !ys.is_empty() => (),
            3 if k <= ys.len() => (),
            _ => return Err("Too few training rows or invalid model dimension".into()),
        }
        let width = if m == 1 { k } else { 1 };
        let n = query.len() / self.d;
        let mut out = vec![0.; n * width];
        if unsafe {
            ff_corpus_predict(
                self.h.as_ptr(),
                m,
                k as i32,
                rows.as_ptr(),
                ys.as_ptr(),
                ys.len() as i32,
                query.as_ptr(),
                n as i32,
                width as i32,
                out.as_mut_ptr(),
            )
        } && out.iter().all(|x| x.is_finite())
        {
            Ok(out)
        } else {
            Err("FluCoMa prediction failed".into())
        }
    }
}

pub(super) fn flatten(x: &[f64], d: usize, by_column: bool) -> R<Vec<f32>> {
    if d == 0 || x.len() % d != 0 || x.len() > 8_000_000 {
        return Err("Invalid buffer dimensions".into());
    }
    let mut out = vec![0.; x.len()];
    if x.is_empty()
        || unsafe {
            ff_corpus_flatten(
                x.as_ptr(),
                (x.len() / d) as i32,
                d as i32,
                by_column,
                out.as_mut_ptr(),
            )
        }
    {
        Ok(out)
    } else {
        Err("BufFlatten failed".into())
    }
}
