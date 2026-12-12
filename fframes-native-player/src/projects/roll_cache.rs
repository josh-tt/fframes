//! Only immutable measurements are shared. Rankings and eligibility belong to a single Roll.
use super::{
    FileStamp,
    library::{Catalog, Source},
    semantic,
};
use fframes_embeddings::storage::Row;
use hashlink::LinkedHashMap;
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const LIMIT: usize = 512 << 20;
type Key = [u8; 32];

#[derive(Clone, Debug)]
pub(super) enum Measurement {
    Character(Arc<[u8]>),
    Rhythm(Arc<[u8]>),
    Clap(Arc<Row>),
    Text(Arc<Vec<f32>>),
}
impl Measurement {
    fn cost(&self) -> usize {
        // Account for the key, linked hash node, allocation headers and payload.
        256 + match self {
            Self::Character(v) | Self::Rhythm(v) => v.len(),
            Self::Clap(row) => row.vector.capacity() * 4,
            Self::Text(v) => v.capacity() * 4,
        }
    }
}

#[derive(Default, Debug)]
struct Lru {
    rows: LinkedHashMap<Key, Measurement>,
    bytes: usize,
}
impl Lru {
    fn put(&mut self, key: Key, value: Measurement, limit: usize) {
        let size = value.cost();
        if size > limit {
            return;
        }
        if let Some(old) = self.rows.remove(&key) {
            self.bytes -= old.cost()
        }
        while self.bytes + size > limit {
            let Some((_, v)) = self.rows.pop_front() else {
                break;
            };
            self.bytes -= v.cost();
        }
        self.rows.insert(key, value);
        self.bytes += size;
    }
}

#[derive(Default, Clone, Debug)]
pub(super) struct Cache(Arc<Mutex<Lru>>);
pub(super) struct Snapshot {
    cache: Cache,
    analysis: Key,
    rhythm: Key,
    clap: Key,
    hits: AtomicUsize,
    misses: AtomicUsize,
}
fn revision(prefs: &Path, files: &[&str]) -> Key {
    let mut h = Sha256::new();
    for file in files {
        for suffix in [".sqlite", ".sqlite-wal"] {
            let path = prefs.join(format!("audio-file-{file}{suffix}"));
            h.update(serde_json::to_vec(&FileStamp::read(&path)).unwrap());
        }
    }
    h.finalize().into()
}
impl Cache {
    pub fn snapshot(&self, prefs: &Path) -> Snapshot {
        Snapshot {
            cache: self.clone(),
            analysis: revision(prefs, &["analysis"]),
            rhythm: revision(prefs, &["analysis", "metadata"]),
            clap: revision(prefs, &["embeddings"]),
            hits: 0.into(),
            misses: 0.into(),
        }
    }
}
impl Snapshot {
    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"hits":self.hits.load(Ordering::Relaxed),"misses":self.misses.load(Ordering::Relaxed),"bytes":self.cache.0.lock().unwrap().bytes})
    }
    pub fn key(&self, c: &Catalog, s: &Source, kind: &str) -> Option<Key> {
        let rev = match kind {
            "rhythm" => self.rhythm,
            "character" => self.analysis,
            "clap" => self.clap,
            _ => unreachable!(),
        };
        let lib = c.get(&s.library).ok()?;
        let stamp = semantic::catalog_stamp(c, s)?;
        let mut h = Sha256::new();
        h.update(rev);
        h.update(kind);
        h.update(lib.root.as_os_str().as_encoded_bytes());
        h.update([0]);
        h.update(s.library.as_bytes());
        h.update([0]);
        h.update(s.path.as_bytes());
        h.update([0]);
        h.update(stamp);
        Some(h.finalize().into())
    }
    pub fn get(&self, k: Key) -> Option<Measurement> {
        let v = self.cache.0.lock().unwrap().rows.to_back(&k).cloned();
        (if v.is_some() {
            &self.hits
        } else {
            &self.misses
        })
        .fetch_add(1, Ordering::Relaxed);
        v
    }
    pub fn put(&self, k: Key, v: Measurement) {
        self.cache.0.lock().unwrap().put(k, v, LIMIT)
    }
    pub fn text(
        &self,
        prefs: &Path,
        text: &str,
        predicting: bool,
    ) -> Result<Arc<Vec<f32>>, String> {
        let key = Sha256::new()
            .chain_update(fframes_embeddings::pack::REVISION)
            .chain_update(text)
            .finalize()
            .into();
        if let Some(Measurement::Text(v)) = self.get(key) {
            return Ok(v);
        }
        if predicting {
            return Err("Semantic description not cached".into());
        }
        let v = Arc::new(
            fframes_embeddings::Encoder::open(prefs)
                .and_then(|mut e| e.text(text))
                .map_err(|e| e.to_string())?,
        );
        self.put(key, Measurement::Text(v.clone()));
        Ok(v)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roll_cache_evicts_least_recent_and_ignores_stale_index() {
        let mut l = Lru::default();
        let m = Measurement::Rhythm(Arc::from([1u8, 2]));
        let limit = 2 * m.cost();
        for i in 0..2 {
            l.put([i; 32], m.clone(), limit)
        }
        l.rows.to_back(&[0; 32]);
        l.put([2; 32], m, limit);
        assert!(!l.rows.contains_key(&[1; 32]));
        assert!(l.bytes <= limit);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::default();
        let a = cache.snapshot(dir.path());
        std::fs::write(dir.path().join("audio-file-analysis.sqlite-wal"), "changed").unwrap();
        let b = cache.snapshot(dir.path());
        assert_ne!(a.analysis, b.analysis);
        assert_ne!(a.rhythm, b.rhythm);
        assert_eq!(a.clap, b.clap);
        assert!(b.text(dir.path(), "new", true).is_err());
    }
}
