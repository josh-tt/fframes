//! Compact process-local results. No bank, draft, or rendered samples retained.
use super::*;
use hashlink::LinkedHashMap;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::{Condvar, LazyLock, Mutex};

const BUDGET: usize = 32 * 1024 * 1024;
type Key = [u8; 32];
#[derive(Default)]
struct Cache {
    data: LinkedHashMap<Key, Arc<Vec<u8>>>,
    bytes: usize,
    running: HashSet<Key>,
}
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
static DONE: Condvar = Condvar::new();
struct Request(Key);
impl Drop for Request {
    fn drop(&mut self) {
        CACHE.lock().unwrap().running.remove(&self.0);
        DONE.notify_all();
    }
}

impl Snapshot {
    fn key(&self, args: &Value, kind: &str, revision: u64) -> Result<Key> {
        let mut h = Sha256::new();
        serde_json::to_writer(
            &mut h,
            &(
                1,
                kind,
                revision,
                &self.song,
                self.duration,
                &self.cycle,
                args,
            ),
        )
        .map_err(|e| e.to_string())?;
        // Draft banks are rebuilt for each tool call. Include their actual content.
        let mut staged = self.staged.get_all_audio_data();
        staged.sort_by_key(|x| x.1);
        for (audio, name) in staged {
            h.update(name.len().to_le_bytes());
            h.update(name);
            h.update(audio.sample_rate().to_le_bytes());
            h.update(audio.duration_in_samples().to_le_bytes());
            if let fframes::AudioData::Preloaded(data) = audio {
                h.update([data.is_stereo() as u8]);
                for x in data
                    .samples
                    .iter()
                    .chain(data.right.iter().flat_map(|v| v.iter()))
                {
                    h.update(x.to_le_bytes());
                }
            }
        }
        Ok(h.finalize().into())
    }

    pub(super) fn cached(
        &self,
        args: Value,
        kind: &str,
        stop: &AtomicBool,
        run: impl FnOnce(Value) -> Result<Value>,
    ) -> Result<Value> {
        check(stop)?;
        let revision = self.bank.revision();
        let key = self.key(&args, kind, revision)?;
        let mut c = CACHE.lock().unwrap();
        loop {
            check(stop)?;
            if let Some(bytes) = c.data.to_back(&key).cloned() {
                drop(c);
                let v = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                check(stop)?;
                if revision != self.bank.revision() {
                    return Err("Audio changed during analysis".into());
                }
                return Ok(v);
            }
            if c.running.insert(key) {
                break;
            }
            c = DONE
                .wait_timeout(c, std::time::Duration::from_millis(40))
                .unwrap()
                .0;
        }
        drop(c);
        let _request = Request(key);
        let value = run(args)?;
        check(stop)?;
        let bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        if revision != self.bank.revision() {
            return Err("Audio changed during analysis".into());
        }
        let cost = bytes.capacity() + 128;
        if cost <= BUDGET {
            let mut c = CACHE.lock().unwrap();
            check(stop)?;
            while c.bytes + cost > BUDGET {
                let (_, old) = c.data.pop_front().unwrap();
                c.bytes -= old.capacity() + 128;
            }
            c.bytes += cost;
            c.data.insert(key, Arc::new(bytes));
        }
        Ok(value)
    }
}
