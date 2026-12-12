//! Status is computed on menu open, never on a playback frame.
use super::{MenuAction, Workspace, document::Result, index_control::Mode};
use serde_json::{Value, json};

fn line(name: &str, mode: Mode, on: bool, ready: u64, total: u64, failed: u64) -> String {
    if !on {
        return format!("{name} · Off");
    }
    let state = match mode {
        Mode::Paused => "Paused",
        Mode::Stopped => "Stopped",
        Mode::Enabled if total == 0 => "No audio",
        Mode::Enabled if failed == 0 && ready == total => "Done",
        Mode::Enabled => "On",
    };
    let mut text = format!("{name} · {state} · {ready}/{total}");
    if failed > 0 {
        text.push_str(&format!(" · {failed} failed"));
    }
    let pending = total.saturating_sub(ready + failed);
    if pending > 0 {
        text.push_str(&format!(" · {pending} pending"));
    }
    text
}

impl Workspace {
    /// Include offscreen libraries. Missing results alone do not imply a job.
    pub(crate) fn pausable_libraries(&self) -> Vec<&str> {
        use super::index_control::Group::*;
        let active = |progress: &std::sync::Mutex<super::semantic::progress::Progress>,
                      id: &str| {
            progress
                .lock()
                .unwrap()
                .libraries
                .get(id)
                .and_then(|tree| tree.get(""))
                .is_some_and(|root| root.active_source.is_some())
        };
        self.catalog
            .libraries
            .iter()
            .map(|l| l.id.as_str())
            .filter(|&id| {
                self.pending.get(id).is_some_and(|job| job.running())
                    || (self.metadata.pausable_for(id) && !self.catalog.held(id, Catalog))
                    || (self.analysis.pausable_for(id) && !self.catalog.held(id, Analysis))
                    || (self.semantic.indexing()
                        && active(&self.semantic.folders, id)
                        && !self.catalog.held(id, Semantic))
                    || (self.harmonic.running()
                        && active(&self.harmonic.progress, id)
                        && !self.catalog.held(id, Harmonic))
                    || (self.derived.busy.load(std::sync::atomic::Ordering::Acquire)
                        && active(&self.derived.progress, id)
                        && !self.catalog.held(id, Tags))
            })
            .collect()
    }

    /// Coverage and worker activity for exactly one displayed folder. No filesystem access.
    pub(crate) fn stage_report(
        &self,
        b: &super::library::Browser,
        r: &super::library::BrowserEntry,
    ) -> Value {
        use super::index_control::Group::*;
        let Some(p) = r.folder_progress.as_ref() else {
            return Value::Null;
        };
        let id = &r.source.library;
        let path = &r.source.path;
        let holds = self.catalog.holds.read().unwrap();
        let root = path.is_empty();
        let sem = &b.semantic_state["libraries"][id];
        let h = &b.harmonic_state;
        let t = &b.tag_state["libraries"][id];
        let scan = self.scan_status.get(id).unwrap_or(&Value::Null);
        let shared = holds.held(id, Catalog);
        let scan_state = if r.library_offline {
            "Offline"
        } else if root && scan["state"] == "scanning" {
            if shared { "Paused" } else { "Running" }
        } else if root && scan["state"] == "queued" {
            "Queued"
        } else if root && scan["state"] == "paused" {
            "Paused"
        } else if root && scan["state"] == "failed" {
            "Failed"
        } else {
            "Catalog available"
        };
        let mut stages = vec![
            json!({"name":"File discovery","lastScan":self.catalog.last_scan.get(id),"status":scan_state,"error":if root{scan["error"].clone()}else{Value::Null}}),
        ];
        for (name, group, mode, enabled, model, f, base, error) in [
            (
                "Metadata",
                Catalog,
                "catalog",
                true,
                true,
                None,
                Some((
                    p.metadata,
                    p.metadata_failed,
                    self.metadata.active_file(id, path),
                )),
                p.metadata_error.as_ref(),
            ),
            (
                "Audio analysis",
                Analysis,
                "analysis",
                true,
                true,
                None,
                Some((
                    p.analyzed,
                    p.analysis_failed,
                    self.analysis.active_file(id, path),
                )),
                p.analysis_error.as_ref(),
            ),
            (
                "CLAP embeddings",
                Semantic,
                "semantic",
                sem["files"] == true || sem["hits"] == true,
                b.semantic_state["installed"] != false,
                p.semantic.as_ref(),
                None,
                None,
            ),
            (
                "Harmony",
                Harmonic,
                "harmonic",
                h["libraries"][id]["enabled"] == true,
                h["installed"] != false,
                p.harmonic.as_ref(),
                None,
                None,
            ),
            (
                "Derived tags",
                Tags,
                "tags",
                t["acoustic"] == true
                    || t["experimental"] == true
                    || t["models"].as_array().is_some_and(|v| !v.is_empty()),
                true,
                p.derived.as_ref(),
                None,
                None,
            ),
        ] {
            let mut data = f.map(|f| json!(f)).unwrap_or(Value::Null);
            if let Some((n, e, current)) = base {
                let cache = if group == Catalog {
                    &self.metadata
                } else {
                    &self.analysis
                };
                if let Some((n, e)) = cache.display_counts(id, path, n, e, p.total) {
                    data = json!({"total":p.total,"ready":n,"failed":e,"active_source":current});
                }
            }
            if group == Semantic && data.is_null() {
                if root
                    && let (Some(n), Some(e), Some(k)) = (
                        sem["indexed"].as_u64(),
                        sem["errors"].as_u64(),
                        sem["pending"].as_u64(),
                    )
                {
                    data = json!({"total":n+e+k,"ready":n,"failed":e,"awaiting_hits":sem["hit_files_without_bounds"]});
                } else if !enabled
                    && b.semantic_state["libraries"].is_object()
                    && (sem.is_null() || sem["vectors"] == 0)
                {
                    data = json!({"total":p.total,"ready":0});
                }
            }
            let total = data["total"].as_u64();
            let ready = data["ready"].as_u64().unwrap_or(0);
            let failed = data["failed"].as_u64().unwrap_or(0);
            let waiting = total
                .unwrap_or(0)
                .saturating_sub(ready + failed + data["without_evidence"].as_u64().unwrap_or(0));
            let active = data["active_source"].is_string();
            let held = holds.held(id, group);
            let local = holds.libraries.get(id).is_some_and(|g| g.contains(&group));
            let checking = match group {
                Semantic => !b.semantic_state["libraries"].is_object(),
                Tags => !b.tag_state["libraries"].is_object(),
                _ => false,
            };
            let status = if checking {
                "Checking saved results"
            } else if r.library_offline {
                "Offline"
            } else if !enabled {
                "Off for library"
            } else if !model {
                "Model unavailable"
            } else if held && active {
                "Pausing"
            } else if active {
                "Running"
            } else if total.is_some() && waiting == 0 {
                if failed > 0 {
                    "Finished with errors"
                } else if data["without_evidence"].as_u64().unwrap_or(0) > 0 {
                    "Finished without evidence"
                } else if total == Some(0) {
                    "No eligible files"
                } else {
                    "Up to date"
                }
            } else if total.is_none() {
                "Checking saved results"
            } else if local {
                "Paused"
            } else if holds.global {
                "Waiting for global resume"
            } else if held {
                "Library paused"
            } else if error.is_some() && failed == 0 {
                "Worker error"
            } else if data["awaiting_hits"].as_u64().unwrap_or(0) > 0 {
                "Waiting for hit detection"
            } else if group == Tags
                && t["acoustic"] == true
                && p.analyzed + p.analysis_failed < p.total
            {
                "Waiting for audio analysis"
            } else if group == Tags
                && t["experimental"] == true
                && sem["pending"].as_u64().unwrap_or(0) > 0
            {
                "Waiting for embeddings"
            } else if group == Tags && t["pass_complete"] == true && b.tag_state["status"] == "idle"
            {
                "Finished without evidence"
            } else if group == Catalog && self.metadata.queued_for(id)
                || group == Analysis && self.analysis.queued_for(id)
            {
                "Queued"
            } else {
                "Remaining"
            };
            // A completed pass may lack usable inputs, e.g. a failed embedding.
            // Preserve the saved evidence count separately from unavailable inputs.
            let unavailable = if status == "Finished without evidence" {
                waiting
            } else {
                0
            };
            let waiting = waiting - unavailable;
            let note = if group == Semantic && !root && total.is_none() {
                sem["indexed"]
                    .as_u64()
                    .map(|n| format!("Library total · {n} ready"))
            } else {
                None
            };
            stages.push(json!({"name":name,"mode":mode,"enabled":enabled,"status":status,"ready":ready,"total":total,"failed":failed,"waiting":waiting,"unavailable":unavailable,"data":data,"error":error,"note":note,"held":held,"localPause":local}));
        }
        json!(stages)
    }
    pub(crate) fn library_status_menu(&self, id: &str) -> Vec<(MenuAction, String)> {
        let Ok(l) = self.catalog.get(id) else {
            return Vec::new();
        };
        let info = MenuAction::MatchLabel;
        let mut rows = vec![(info, l.name.clone())];
        if !l.root.is_dir() {
            rows.push((info, "Offline · Use Locate folder…".into()));
            return rows;
        }
        let a = self.analysis.progress(&self.catalog, l);
        let m = self.metadata.progress(&self.catalog, l);
        let sem = self.semantic.status();
        let s = &sem["libraries"][id];
        let tags = self.derived.status();
        let t = &tags["libraries"][id];
        let harmony = self.harmonic.status();
        let h = &harmony["libraries"][id];
        let n = |v: &Value| v.as_u64().unwrap_or_default();
        let total = n(&a["total"]);
        use super::index_control::Group;
        let mode = |group| {
            if self.catalog.held(id, group) {
                Mode::Paused
            } else {
                Mode::Enabled
            }
        };
        let mut retries = Vec::new();
        for (name, action, mode, on, ready, count, failed) in [
            (
                "Audio",
                "retry-audio",
                mode(Group::Analysis),
                true,
                n(&a["ready"]),
                total,
                n(&a["failed"]),
            ),
            (
                "Metadata",
                "retry-metadata",
                mode(Group::Catalog),
                true,
                n(&m["ready"]),
                n(&m["total"]),
                n(&m["failed"]),
            ),
            (
                "CLAP",
                "retry-semantic",
                mode(Group::Semantic),
                s["files"] == true || s["hits"] == true,
                n(&s["indexed"]),
                n(&s["indexed"]) + n(&s["pending"]) + n(&s["errors"]),
                n(&s["errors"]),
            ),
            (
                "Auto tags",
                "",
                mode(Group::Tags),
                t["experimental"] == true && (t["files"] == true || t["hits"] == true),
                n(&t["indexed"]),
                n(&t["total"]),
                0,
            ),
            (
                "Harmony (JIT)",
                "retry-harmonic",
                mode(Group::Harmonic),
                h["enabled"] == true,
                n(&h["coverage"]["ready"]),
                h["coverage"]["total"].as_u64().unwrap_or(total),
                n(&h["coverage"]["failed"]),
            ),
        ] {
            rows.push((info, line(name, mode, on, ready, count, failed)));
            if on && failed > 0 && mode == Mode::Enabled {
                retries.push((
                    MenuAction::SemanticAction(action),
                    format!("Retry failed {name} files ({failed})"),
                ));
            }
        }
        if n(&a["rhythm_backfill_pending"]) > 0 {
            rows.push((
                info,
                format!("Rhythm · {} pending", a["rhythm_backfill_pending"]),
            ));
        }
        if n(&t["pending"]) > 0 && n(&s["errors"]) > 0 && t["experimental"] == true {
            rows.push((info, "Retry CLAP failures before refreshing tags".into()));
        }
        for (name, v) in [("Audio", &a), ("Metadata", &m)] {
            if let Some(error) = v["worker_error"].as_str() {
                rows.push((info, format!("{name} · {error}")));
            }
        }
        for (name, cache, v) in [
            ("Audio", &self.analysis, &a),
            ("Metadata", &self.metadata, &m),
        ] {
            if n(&v["failed"]) > 0
                && let Some((path, error)) = l
                    .files
                    .iter()
                    .filter(|p| self.catalog.owns(l, p))
                    .find_map(|p| Some((p, cache.get(l, p)?.error.as_ref()?)))
            {
                let file = path.rsplit('/').next().unwrap_or(path);
                rows.push((info, format!("{name} · {file:.42} · {error:.64}")));
            }
        }
        if t["acoustic"] == true {
            rows.push((
                info,
                line(
                    "Acoustic tags",
                    mode(Group::Tags),
                    true,
                    n(&t["indexed"]),
                    n(&t["total"]),
                    0,
                ),
            ));
        }
        if let Some(error) = tags["error"].as_str().filter(|_| !t.is_null()) {
            rows.push((info, format!("Tag worker · {error:.72}")));
        }
        rows.extend(retries);
        rows
    }

    pub(crate) fn retry_library_failed(&mut self, id: &str, group: &str) -> Result<Value> {
        let l = self.catalog.get(id)?;
        if !l.root.is_dir() {
            return Err("Library offline. Use Locate folder… first.".into());
        }
        let mode = match group {
            "audio" => self.indexing.analysis,
            "metadata" => self.indexing.catalog,
            "semantic" => self.indexing.semantic,
            "harmonic" => self.indexing.harmonic,
            _ => return Err("Unknown analysis group".into()),
        };
        use super::index_control::Group;
        let g = match group {
            "audio" => Group::Analysis,
            "metadata" => Group::Catalog,
            "harmonic" => Group::Harmonic,
            _ => Group::Semantic,
        };
        if mode != Mode::Enabled || self.catalog.held(id, g) {
            return Err("Resume or start indexing for this group first.".into());
        }
        let c = self.catalog.clone();
        let count = match group {
            "audio" => self.analysis.retry_failed(c, id)?,
            "metadata" => self.metadata.retry_failed(c, id)?,
            "harmonic" => {
                self.harmonic
                    .retry_failed(&self.prefs, &c, self.semantic.playback.clone(), id)?
            }
            _ => {
                let status = self.semantic.status();
                let s = &status["libraries"][id];
                if status["installed"] != true || !(s["files"] == true || s["hits"] == true) {
                    return Err("Enable CLAP for this library first.".into());
                }
                let count = s["errors"].as_u64().unwrap_or_default() as usize;
                if count > 0 {
                    self.semantic.start(
                        self.prefs.clone(),
                        c,
                        super::semantic::Action::RetryLibrary { library: id.into() },
                    )?;
                }
                count
            }
        };
        Ok(json!({"library":id,"group":group,"queued":count}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_off_paused_pending_and_failed_files() {
        assert_eq!(line("CLAP", Mode::Enabled, false, 0, 0, 0), "CLAP · Off");
        assert_eq!(
            line("Audio", Mode::Enabled, true, 10, 10, 0),
            "Audio · Done · 10/10"
        );
        assert_eq!(
            line("Audio", Mode::Paused, true, 7, 10, 1),
            "Audio · Paused · 7/10 · 1 failed · 2 pending"
        );
        assert_eq!(
            line("Audio", Mode::Enabled, true, 9, 10, 1),
            "Audio · On · 9/10 · 1 failed"
        );
    }
}
