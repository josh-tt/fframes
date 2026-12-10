//! Bound submitted work, not just the worker count. The coordinator alone writes SQLite.
use super::{
    Catalog, Encoder, Ordering, Progress, Result, Row, Source, Store, ancestors, check_current,
    hit_bounds, pcm,
};
use crate::projects::file_metadata::{concurrency, file_workers, lower_priority, pace};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Mutex, atomic::AtomicBool, mpsc},
};

pub(super) struct Budget<'a> {
    pub playback: &'a AtomicBool,
    pub stop: &'a AtomicBool,
    pub check: &'a (dyn Fn() -> Result<()> + Sync),
}

pub(super) struct Batch<'a> {
    pub prefs: &'a Path,
    pub catalog: &'a Catalog,
    pub budget: &'a Budget<'a>,
    pub folders: &'a Mutex<Progress>,
    pub state: &'a Mutex<Value>,
    pub bounds_db: Option<&'a rusqlite::Connection>,
    pub files: bool,
    pub hits: bool,
}

struct Task {
    src: Source,
    stamp: String,
    bounds: Vec<(usize, usize)>,
    rows: Vec<Row>,
    signature: String,
}

impl Task {
    fn measure(
        &mut self,
        catalog: &Catalog,
        engine: &mut Option<Encoder>,
        prefs: &Path,
        folders: &Mutex<Progress>,
        budget: &Budget,
        files: bool,
    ) -> Result<()> {
        let check = budget.check;
        check()?;
        let real = catalog.indexed_path(&self.src)?;
        if !check_current(catalog, &self.src, &real) {
            return Err("Source changed. Refresh its library.".into());
        }
        let need_file = files && self.rows.is_empty();
        if !need_file && self.bounds.is_empty() {
            return Ok(());
        }
        pace(budget.playback, budget.stop);
        check()?;
        let active = |done| {
            folders.lock().unwrap().active(
                &self.src.library,
                &self.src.path,
                done,
                self.bounds.len(),
            )
        };
        active(0);
        let audio = pcm(&real)?;
        check()?;
        if engine.is_none() {
            *engine = Some(Encoder::for_indexing(prefs)?);
        }
        let e = engine.as_mut().unwrap();
        let mut encode = |slice, start, end: usize| -> Result<()> {
            let end = end.min(audio.len());
            let clip = audio.get(start..end).ok_or("Invalid source bounds")?;
            self.rows.push(Row {
                slice,
                start,
                end,
                vector: e.audio(clip, check)?,
            });
            Ok(())
        };
        if need_file {
            encode(-1, 0, audio.len())?;
        }
        for (ix, &(s, end)) in self.bounds.iter().enumerate() {
            encode(ix as i64, s, end)?;
            active(ix + 1);
        }
        Ok(())
    }
}

impl Batch<'_> {
    pub(super) fn process(
        &self,
        db: &mut Store,
        library: &str,
        paths: Vec<(Source, String, bool)>,
        written: &mut std::collections::BTreeSet<String>,
    ) -> Result<()> {
        let Self {
            prefs,
            catalog,
            budget,
            folders,
            files,
            hits,
            ..
        } = *self;
        let workers = file_workers(4).min(paths.len());
        let check = budget.check;
        let l = catalog.get(library)?;
        {
            let mut s = self.state.lock().unwrap();
            s["status"] = json!("indexing");
            s["library"] = json!(library);
            s["processed"] = json!(0);
            s["total"] = json!(paths.len());
            s["libraries"][library]["files"] = json!(files);
            s["libraries"][library]["hits"] = json!(hits);
        }
        std::thread::scope(|scope| -> Result<()> {
            let (done, results) = mpsc::channel();
            let mut senders = Vec::new();
            let mut idle = Vec::new();
            for index in 0..workers {
                let (tx, rx) = mpsc::channel::<Task>();
                let reply = done.clone();
                std::thread::Builder::new()
                    .name(format!("semantic-audio-{index}"))
                    .spawn_scoped(scope, move || {
                        lower_priority();
                        let mut engine = None;
                        while let Ok(mut task) = rx.recv() {
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    task.measure(
                                        catalog,
                                        &mut engine,
                                        prefs,
                                        folders,
                                        budget,
                                        files,
                                    )
                                }))
                                .unwrap_or_else(|_| Err("Semantic analysis panicked".into()));
                            if reply.send((index, task, result)).is_err() {
                                break;
                            }
                        }
                    })?;
                senders.push(tx);
                idle.push(index);
            }
            drop(done);
            let mut pending = paths.into_iter().peekable();
            let mut exclusive = false;
            let mut processed = 0;
            while pending.peek().is_some() || idle.len() < workers {
                check()?;
                if catalog.held(library, crate::projects::index_control::Group::Semantic) {
                    if idle.len() == workers {
                        break;
                    }
                } else if let Some((src, _, _)) = pending.peek() {
                    let stamp = l
                        .file_stamps
                        .as_ref()
                        .and_then(|m| m.get(&src.path))
                        .copied();
                    let limit =
                        concurrency(workers, budget.playback.load(Ordering::Relaxed), stamp);
                    if !exclusive && workers - idle.len() < limit {
                        let (src, stamp, was_waiting) = pending.next().unwrap();
                        let bounds = if hits {
                            hit_bounds(self.bounds_db, &src, &stamp)?
                        } else {
                            vec![]
                        };
                        let waiting = hits && bounds.is_empty();
                        if was_waiting != waiting {
                            let mut f = folders.lock().unwrap();
                            if let Some(tree) = f.libraries.get_mut(library) {
                                ancestors(tree, &src.path, |v| {
                                    if waiting {
                                        v.awaiting_hits += 1
                                    } else {
                                        v.awaiting_hits -= 1
                                    }
                                });
                            }
                            f.generation += 1;
                        }
                        let signature = serde_json::to_string(&(files, hits, &bounds))?;
                        if !files && bounds.is_empty() {
                            db.replace(library, &src.path, &stamp, &signature, &[], None)?;
                            written.insert(src.path.clone());
                            processed += 1;
                            self.state.lock().unwrap()["processed"] = json!(processed);
                            continue;
                        }
                        let rows = if files {
                            db.rows(library, &src.path, &stamp, false)?
                        } else {
                            vec![]
                        };
                        let index = idle.pop().unwrap();
                        senders[index]
                            .send(Task {
                                src,
                                stamp,
                                bounds,
                                rows,
                                signature,
                            })
                            .map_err(|_| "Semantic worker stopped")?;
                        exclusive = limit == 1;
                        continue;
                    }
                }
                let (index, task, result) = results.recv()?;
                idle.push(index);
                exclusive = false;
                check()?;
                let result = result.and_then(|()| {
                    let path = catalog.indexed_path(&task.src)?;
                    if !check_current(catalog, &task.src, &path) {
                        return Err("Source changed during indexing".into());
                    }
                    Ok(())
                });
                let error = result.err().map(|err| err.to_string());
                let path = &task.src.path;
                db.replace(
                    library,
                    path,
                    &task.stamp,
                    &task.signature,
                    if error.is_some() { &[] } else { &task.rows },
                    error.as_deref(),
                )?;
                written.insert(path.clone());
                processed += 1;
                self.state.lock().unwrap()["processed"] = json!(processed);
                let waiting = hits && task.bounds.is_empty();
                let mut f = folders.lock().unwrap();
                if let Some(tree) = f.libraries.get_mut(library) {
                    ancestors(tree, path, |v| {
                        v.completed(path);
                        if error.is_some() {
                            v.failed += 1;
                            if waiting {
                                v.awaiting_hits -= 1;
                            }
                        } else if !waiting {
                            v.ready += 1;
                        }
                    });
                    f.generation += 1;
                }
            }
            Ok(())
        })
    }
}
