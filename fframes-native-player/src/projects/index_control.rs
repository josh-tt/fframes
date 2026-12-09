//! Machine-local library maintenance. No song edit or cache deletion is involved.
use super::{
    Workspace,
    document::{self, Result},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    Enabled,
    Paused,
    Stopped,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Operation {
    Pause,
    Resume,
    Stop,
    Start,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Group {
    All,
    Catalog,
    Analysis,
    Semantic,
    Harmonic,
    Tags,
}
pub(crate) const GROUPS: [(Group, &str); 6] = [
    (Group::All, "All indexing"),
    (Group::Catalog, "Folders and metadata"),
    (Group::Analysis, "Audio analysis and rhythm"),
    (Group::Semantic, "Semantic indexing"),
    (Group::Tags, "Tagging"),
    (Group::Harmonic, "Harmonic analysis"),
];
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Controls {
    pub catalog: Mode,
    pub analysis: Mode,
    pub semantic: Mode,
    pub tags: Mode,
    pub harmonic: Mode,
}
impl Controls {
    pub fn load(p: &Path) -> Result<Self> {
        match std::fs::read(p.join("library-indexing.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn change(&mut self, g: Group, op: Operation) {
        for (group, mode) in [
            (Group::Catalog, &mut self.catalog),
            (Group::Analysis, &mut self.analysis),
            (Group::Tags, &mut self.tags),
            (Group::Harmonic, &mut self.harmonic),
            (Group::Semantic, &mut self.semantic),
        ] {
            if g != Group::All && g != group {
                continue;
            }
            *mode = match (op, *mode) {
                (Operation::Pause, Mode::Enabled) => Mode::Paused,
                (Operation::Stop, _) => Mode::Stopped,
                (Operation::Resume, Mode::Paused) | (Operation::Start, Mode::Stopped) => {
                    Mode::Enabled
                }
                _ => *mode,
            };
        }
    }
    pub fn available(self, g: Group, op: Operation) -> bool {
        let mut next = self;
        next.change(g, op);
        next != self
    }
}

#[derive(Debug, Default)]
pub(super) struct Scans {
    pub paused: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
}
impl Drop for Scans {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
pub(super) fn wait(paused: &AtomicBool, stop: &AtomicBool) -> bool {
    while paused.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    !stop.load(Ordering::Acquire)
}
impl Workspace {
    pub(crate) fn indexing_status(&self) -> Value {
        json!({"controls":self.indexing,"active":{
          "catalog":self.indexing.catalog==Mode::Enabled && (!self.pending.is_empty()||self.metadata.jobs_pending>0),
          "analysis":self.indexing.analysis==Mode::Enabled && self.analysis.jobs_pending>0,
          "semantic":self.indexing.semantic==Mode::Enabled && self.semantic.busy(),
          "harmonic":self.harmonic.busy(),"tags":self.indexing.tags==Mode::Enabled && self.derived.busy.load(Ordering::Acquire)
        }})
    }
    pub(crate) fn control_indexing(&mut self, group: Group, op: Operation) -> Result<Value> {
        let old = self.indexing;
        let mut next = old;
        next.change(group, op);
        if next == old {
            return Ok(self.indexing_status());
        }
        document::atomic(
            &self.prefs.join("library-indexing.json"),
            &serde_json::to_vec(&next).unwrap(),
        )?;
        self.indexing = next;
        if old.catalog != next.catalog {
            if next.catalog == Mode::Stopped {
                self.scans = Scans::default();
                for key in self.pending.keys() {
                    self.scan_status
                        .insert(key.clone(), json!({"state":"stopped"}));
                }
                self.pending.clear();
            }
            self.scans
                .paused
                .store(next.catalog == Mode::Paused, Ordering::Release);
            for key in self.pending.keys() {
                self.scan_status.entry(key.clone()).or_default()["state"] =
                    json!(if next.catalog == Mode::Paused {
                        "paused"
                    } else {
                        "scanning"
                    });
            }
            self.metadata.suspend(next.catalog);
        }
        if old.analysis != next.analysis {
            self.analysis.suspend(next.analysis);
        }
        if old.semantic != next.semantic {
            self.semantic.set_mode(next.semantic);
        }
        if old.harmonic != next.harmonic {
            self.harmonic.shutdown();
            self.harmonic.schedule(
                &self.prefs,
                &self.catalog,
                self.semantic.playback.clone(),
                next.harmonic,
            );
        }
        if old.tags != next.tags {
            self.derived.set_mode(next.tags);
        }
        let c = self.catalog.clone();
        for l in &c.libraries {
            if old.catalog != next.catalog && next.catalog == Mode::Enabled {
                if l.file_stamps.is_none() && l.root.is_dir() {
                    let _ = self.refresh_library(&l.id);
                } else {
                    self.metadata.schedule(c.clone(), l.id.clone(), false);
                }
            }
            if old.analysis != next.analysis && next.analysis == Mode::Enabled {
                self.analysis.schedule(c.clone(), l.id.clone(), false);
            }
        }
        if let Some(b) = self.browser.as_mut() {
            b.indexing = next;
            b.folder_generation = None;
        }
        let _ = self.refresh_browser();
        Ok(self.indexing_status())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resume_never_restarts_stopped_jobs() {
        let mut c = Controls::default();
        c.change(Group::Semantic, Operation::Stop);
        c.change(Group::All, Operation::Pause);
        assert_eq!(c.tags, Mode::Paused);
        c.change(Group::All, Operation::Resume);
        assert_eq!(c.semantic, Mode::Stopped);
        assert_eq!(c.catalog, Mode::Enabled);
        assert_eq!(c.analysis, Mode::Enabled);
        c.change(Group::Semantic, Operation::Start);
        assert_eq!(c, Controls::default());
    }
    #[test]
    fn restart_and_agent_requests_respect_holds() {
        let d = tempfile::tempdir().unwrap();
        let open = || Workspace::new(d.path().into()).unwrap();
        let mut w = open();
        w.control_indexing(Group::All, Operation::Pause).unwrap();
        w.control_indexing(Group::Semantic, Operation::Stop)
            .unwrap();
        let expected = w.indexing;
        drop(w);
        let mut w = open();
        assert_eq!(w.indexing, expected);
        assert!(
            w.semantic
                .start(
                    w.prefs.clone(),
                    w.catalog.clone(),
                    super::super::semantic::Action::Refresh
                )
                .is_err()
        );
        assert!(
            w.derived
                .start(
                    w.prefs.clone(),
                    w.catalog.clone(),
                    Default::default(),
                    super::super::derived_tags::Action::Refresh
                )
                .is_err()
        );
        w.finish_scans();
        assert_eq!(w.semantic.status()["status"], "stopped");
        assert_eq!(w.derived.status()["status"], "paused");
        assert!(w.start_scan(d.path()).is_err());
        w.control_indexing(Group::All, Operation::Resume).unwrap();
        assert_eq!(w.indexing.semantic, Mode::Stopped);
        w.control_indexing(Group::All, Operation::Start).unwrap();
        assert_eq!(w.indexing, Default::default());
    }
    #[test]
    fn stop_discards_an_unpublished_scan() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::new(dir.path().join("profile")).unwrap();
        let samples = dir.path().join("samples");
        std::fs::create_dir(&samples).unwrap();
        let id = w.start_scan(&samples).unwrap();
        w.control_indexing(Group::Catalog, Operation::Pause)
            .unwrap();
        w.finish_scans();
        assert!(w.pending.contains_key(&id));
        w.control_indexing(Group::Catalog, Operation::Stop).unwrap();
        w.finish_scans();
        assert!(w.pending.is_empty());
        assert!(w.catalog.get(&id).is_err());
    }
}
