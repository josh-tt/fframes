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
        let controls = self.indexing;
        let mut retries = Vec::new();
        for (name, action, mode, on, ready, count, failed) in [
            (
                "Audio",
                "retry-audio",
                controls.analysis,
                true,
                n(&a["ready"]),
                total,
                n(&a["failed"]),
            ),
            (
                "Metadata",
                "retry-metadata",
                controls.catalog,
                true,
                n(&m["ready"]),
                n(&m["total"]),
                n(&m["failed"]),
            ),
            (
                "CLAP",
                "retry-semantic",
                controls.semantic,
                s["files"] == true || s["hits"] == true,
                n(&s["indexed"]),
                n(&s["indexed"]) + n(&s["pending"]) + n(&s["errors"]),
                n(&s["errors"]),
            ),
            (
                "Auto tags",
                "",
                controls.tags,
                t["experimental"] == true && (t["files"] == true || t["hits"] == true),
                n(&t["indexed"]),
                n(&t["total"]),
                0,
            ),
            (
                "Harmony (JIT)",
                "retry-harmonic",
                controls.harmonic,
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
                    controls.tags,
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
        if mode != Mode::Enabled {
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
