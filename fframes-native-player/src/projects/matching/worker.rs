use super::{
    search::{Input, run},
    *,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
#[derive(Debug, Default)]
struct Queue {
    items: VecDeque<(String, Input, bool)>,
    closed: bool,
}
#[derive(Debug)]
struct Job {
    flag: Arc<AtomicBool>,
    count: Arc<AtomicUsize>,
    state: Value,
    browser: bool,
}
#[derive(Debug, Default)]
pub struct Jobs {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    jobs: Arc<Mutex<BTreeMap<String, Job>>>,
    started: bool,
}
impl Jobs {
    pub(super) fn submit(&mut self, input: Input, browser: bool) -> Result<String> {
        let id = super::super::document::id();
        let mut q = self.queue.0.lock().unwrap();
        let mut jobs = self.jobs.lock().unwrap();
        if browser {
            for j in jobs.values().filter(|j| j.browser) {
                j.flag.store(true, Ordering::Relaxed)
            }
            q.items.retain(|(_, _, b)| !*b);
            jobs.retain(|_, j| !j.browser)
        }
        if q.items.len() >= MAX_QUEUED {
            return Err("Search queue is full".into());
        }
        if jobs.len() >= 32 {
            let victim = jobs
                .iter()
                .filter(|(_, j)| {
                    !j.browser && j.state["status"] != "running" && j.state["status"] != "queued"
                })
                .map(|(k, _)| k.clone())
                .next()
                .ok_or("Search queue is full")?;
            jobs.remove(&victim);
        }
        jobs.insert(
            id.clone(),
            Job {
                flag: Default::default(),
                count: Default::default(),
                state: json!({"id":id,"status":"queued"}),
                browser,
            },
        );
        q.items.push_back((id.clone(), input, browser));
        drop(jobs);
        drop(q);
        if !self.started {
            let queue = self.queue.clone();
            let jobs = self.jobs.clone();
            std::thread::Builder::new()
                .name("library-match-search".into())
                .spawn(move || {
                    let mut cache = super::search::Cache::default();
                    loop {
                        let (id, input, _) = {
                            let mut q = queue.0.lock().unwrap();
                            while q.items.is_empty() && !q.closed {
                                q = queue.1.wait(q).unwrap()
                            }
                            if q.closed {
                                return;
                            }
                            q.items.pop_front().unwrap()
                        };
                        let (flag, count) = {
                            let mut j = jobs.lock().unwrap();
                            let Some(s) = j.get_mut(&id) else { continue };
                            if s.flag.load(Ordering::Relaxed) {
                                s.state["status"] = json!("cancelled");
                                continue;
                            }
                            s.state["status"] = json!("running");
                            (s.flag.clone(), s.count.clone())
                        };
                        let out = run(input, &mut cache, &flag, &count);
                        if let Some(j) = jobs.lock().unwrap().get_mut(&id) {
                            j.state = if flag.load(Ordering::Relaxed) {
                                json!({"status":"cancelled"})
                            } else {
                                match out {
                                    Ok(v) => v,
                                    Err(e) => json!({"status":"failed","error":e}),
                                }
                            };
                            j.state["id"] = json!(id);
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            self.started = true
        }
        self.queue.1.notify_one();
        Ok(id)
    }
    pub fn status(&self, id: &str) -> Result<Value> {
        let jobs = self.jobs.lock().unwrap();
        let j = jobs.get(id).ok_or("Unknown or expired search")?;
        let mut v = j.state.clone();
        if v["status"] == "running" && j.flag.load(Ordering::Relaxed) {
            v["status"] = json!("cancelling");
        }
        v["processed"] = json!(j.count.load(Ordering::Relaxed));
        Ok(v)
    }
    pub fn cancel(&self, id: &str) -> Result<()> {
        let mut q = self.queue.0.lock().unwrap();
        let mut jobs = self.jobs.lock().unwrap();
        let job = jobs.get_mut(id).ok_or("Unknown search")?;
        if job.state["status"] == "running" || job.state["status"] == "queued" {
            job.flag.store(true, Ordering::Relaxed);
            if job.state["status"] == "queued" {
                q.items.retain(|(key, _, _)| key != id);
                job.state["status"] = json!("cancelled");
            }
        }
        Ok(())
    }
}
impl Drop for Jobs {
    fn drop(&mut self) {
        let mut q = self.queue.0.lock().unwrap();
        q.closed = true;
        for j in self.jobs.lock().unwrap().values() {
            j.flag.store(true, Ordering::Relaxed)
        }
        self.queue.1.notify_one()
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;
    #[test]
    fn cancellation_readback_distinguishes_queued_running_and_finished() {
        let jobs = Jobs::default();
        for (state, expected) in [
            ("queued", "cancelled"),
            ("running", "cancelling"),
            ("complete", "complete"),
        ] {
            jobs.jobs.lock().unwrap().insert(
                state.into(),
                Job {
                    flag: Default::default(),
                    count: Default::default(),
                    state: json!({"id":state,"status":state}),
                    browser: false,
                },
            );
            jobs.cancel(state).unwrap();
            assert_eq!(jobs.status(state).unwrap()["status"], expected);
        }
    }
}
