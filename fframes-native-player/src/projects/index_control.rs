//! Machine-local library maintenance. No song edit or cache deletion is involved.
use super::{
    Workspace,
    document::{self, Result},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    Enabled,
    Paused,
    Stopped,
}
impl Mode {
    /// Pause keeps the current job alive. Stop cancels it, including a parked job.
    pub(super) fn apply(self, paused: &AtomicBool, cancelled: &AtomicBool) {
        if self == Self::Stopped {
            cancelled.store(true, Ordering::Release);
        }
        paused.store(self == Self::Paused, Ordering::Release);
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Operation {
    Pause,
    Resume,
    Stop,
    Start,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Group {
    All,
    Catalog,
    Analysis,
    Semantic,
    Harmonic,
    Tags,
}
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
    #[cfg(test)]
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
}

/// A parent hold overlays the more specific choices, which survive a resume.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Holds {
    pub global: bool,
    pub libraries: std::collections::BTreeMap<String, std::collections::BTreeSet<Group>>,
}
impl Holds {
    pub fn held(&self, id: &str, group: Group) -> bool {
        self.global
            || self
                .libraries
                .get(id)
                .is_some_and(|g| g.contains(&Group::All) || g.contains(&group))
    }
    fn set(&mut self, id: Option<&str>, group: Group, on: bool) -> Result<()> {
        if let Some(id) = id {
            let groups = self.libraries.entry(id.into()).or_default();
            if on {
                groups.insert(group);
            } else {
                groups.remove(&group);
            }
            if groups.is_empty() {
                self.libraries.remove(id);
            }
        } else if group == Group::All {
            self.global = on;
        } else {
            return Err("Select a library for a stage control".into());
        }
        Ok(())
    }
    pub(super) fn load(p: &Path, c: &super::library::Catalog, old: Controls) -> Result<Self> {
        let path = p.join("library-index-scopes.json");
        match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut h = Self::default();
                for l in &c.libraries {
                    for (g, m) in [
                        (Group::Catalog, old.catalog),
                        (Group::Analysis, old.analysis),
                        (Group::Semantic, old.semantic),
                        (Group::Harmonic, old.harmonic),
                        (Group::Tags, old.tags),
                    ] {
                        if m == Mode::Stopped
                            || m == Mode::Paused
                                && [
                                    old.catalog,
                                    old.analysis,
                                    old.semantic,
                                    old.harmonic,
                                    old.tags,
                                ]
                                .contains(&Mode::Enabled)
                        {
                            h.set(Some(&l.id), g, true)?;
                        }
                    }
                }
                h.global = [
                    old.catalog,
                    old.analysis,
                    old.semantic,
                    old.harmonic,
                    old.tags,
                ]
                .iter()
                .all(|m| *m != Mode::Enabled);
                document::atomic(&path, &serde_json::to_vec(&h).unwrap())?;
                Ok(h)
            }
            Err(e) => Err(e.to_string()),
        }
    }
}
impl super::library::Catalog {
    pub(super) fn held(&self, id: &str, g: Group) -> bool {
        self.holds.read().unwrap().held(id, g)
    }
}
impl Workspace {
    pub(crate) fn scoped_indexing(
        &mut self,
        id: Option<&str>,
        group: Group,
        op: Operation,
    ) -> Result<Value> {
        if let Some(id) = id {
            self.catalog.get(id)?;
        }
        let pause = match op {
            Operation::Pause => true,
            Operation::Resume => false,
            _ => return Err("Use pause or resume".into()),
        };
        let old = self.catalog.holds.read().unwrap().clone();
        let mut next = old.clone();
        next.set(id, group, pause)?;
        if next != old {
            document::atomic(
                &self.prefs.join("library-index-scopes.json"),
                &serde_json::to_vec(&next).unwrap(),
            )?;
            *self.catalog.holds.write().unwrap() = next.clone();
            self.dispatch_scans();
            let (mut sem, mut harmony) = (false, false);
            for l in &self.catalog.libraries {
                let resumed = |g| old.held(&l.id, g) && !next.held(&l.id, g);
                if resumed(Group::Catalog) {
                    self.metadata
                        .schedule(self.catalog.clone(), l.id.clone(), false);
                }
                if resumed(Group::Analysis) {
                    self.analysis
                        .schedule(self.catalog.clone(), l.id.clone(), false);
                }
                sem |= resumed(Group::Semantic);
                if resumed(Group::Tags) {
                    self.derived.request_remaining(&l.id);
                }
                harmony |= resumed(Group::Harmonic);
            }
            if sem {
                self.semantic.request_remaining();
            }

            if harmony {
                self.harmonic.request_remaining();
            }
        }
        Ok(self.indexing_status())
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
        let scopes = self.catalog.holds.read().unwrap().clone();
        let mut working = serde_json::Map::new();
        for l in &self.catalog.libraries {
            let id = &l.id;
            let file = |pg: &super::semantic::progress::Progress| {
                pg.libraries
                    .get(id)
                    .and_then(|t| t.get(""))
                    .and_then(|f| f.active_source.clone())
            };
            working.insert(id.clone(),json!({"discovery":self.pending.get(id).is_some_and(|job| job.running()),
                "catalog":self.metadata.active_file(id,""),"analysis":self.analysis.active_file(id,""),
                "semantic":file(&self.semantic.folders.lock().unwrap()),"harmonic":file(&self.harmonic.progress.lock().unwrap()),"tags":file(&self.derived.progress.lock().unwrap())}));
        }
        let mut active = serde_json::Map::new();
        for k in ["catalog", "analysis", "semantic", "harmonic", "tags"] {
            active.insert(
                k.into(),
                json!(
                    working
                        .values()
                        .any(|v| v[k].is_string() || (k == "catalog" && v["discovery"] == true))
                ),
            );
        }
        json!({"scopes":scopes,"active":active,"working":working})
    }
    #[cfg(test)]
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
        let mut refill_metadata = false;
        if old.catalog != next.catalog {
            if next.catalog == Mode::Stopped {
                for key in self.pending.keys() {
                    self.scan_status
                        .insert(key.clone(), json!({"state":"stopped"}));
                }
                self.pending.clear();
            }
            self.dispatch_scans();
            refill_metadata = self.metadata.suspend(next.catalog);
        }
        let refill_analysis = old.analysis != next.analysis && self.analysis.suspend(next.analysis);
        if old.semantic != next.semantic {
            self.semantic.set_mode(next.semantic);
        }
        if old.harmonic != next.harmonic {
            self.harmonic.set_mode(next.harmonic);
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
                if l.file_stamps.is_none() && l.root.is_dir() && !self.pending.contains_key(&l.id) {
                    let _ = self.refresh_library(&l.id);
                } else if refill_metadata && l.file_stamps.is_some() {
                    self.metadata.schedule(c.clone(), l.id.clone(), false);
                }
            }
            if refill_analysis {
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
    fn parent_resume_preserves_local_choices_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = Holds::default();
        h.set(Some("A"), Group::Semantic, true).unwrap();
        h.set(Some("B"), Group::All, true).unwrap();
        h.set(None, Group::All, true).unwrap();
        h.set(Some("B"), Group::Analysis, true).unwrap();
        h.set(None, Group::All, false).unwrap();
        assert!(h.held("A", Group::Semantic) && !h.held("A", Group::Catalog));
        assert!(h.held("B", Group::Tags));
        h.set(Some("B"), Group::All, false).unwrap();
        assert!(h.held("B", Group::Analysis) && !h.held("B", Group::Catalog));
        assert!(h.set(None, Group::Tags, true).is_err());
        document::atomic(
            &dir.path().join("library-index-scopes.json"),
            &serde_json::to_vec(&h).unwrap(),
        )
        .unwrap();
        assert_eq!(
            Holds::load(dir.path(), &Default::default(), Controls::default()).unwrap(),
            h
        );
    }
    #[test]
    fn file_workers_only_refill_after_skipping_work() {
        let jobs = super::super::file_metadata::FileCache::idle();
        assert!(!jobs.suspend(Mode::Paused));
        assert!(!jobs.suspend(Mode::Enabled));
        jobs.set_mode(Mode::Paused); // reopened with a persisted hold
        assert!(jobs.suspend(Mode::Enabled));
        jobs.suspend(Mode::Paused);
        jobs.suspend(Mode::Stopped);
        assert!(jobs.suspend(Mode::Enabled));
    }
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
        w.scoped_indexing(None, Group::All, Operation::Pause)
            .unwrap();
        drop(w);
        let mut w = open();
        assert!(w.indexing_status()["scopes"]["global"] == true);
        assert!(
            w.scoped_indexing(Some("missing"), Group::All, Operation::Resume)
                .is_err()
        );
        w.scoped_indexing(None, Group::All, Operation::Resume)
            .unwrap();
        assert_eq!(w.indexing_status()["scopes"]["global"], false);
    }
    #[test]
    fn refresh_all_serializes_walks_and_preserves_holds() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::new(dir.path().join("profile")).unwrap();
        let [a, b, c, d] = ["first", "offline", "third", "fourth"].map(|name| {
            let path = dir.path().join(name);
            std::fs::create_dir(&path).unwrap();
            w.register_library(&path).unwrap()
        });
        std::fs::remove_dir(dir.path().join("offline")).unwrap();
        std::fs::create_dir(dir.path().join("third/new")).unwrap();
        w.scoped_indexing(Some(&a), Group::All, Operation::Pause)
            .unwrap();
        w.scoped_indexing(Some(&c), Group::Analysis, Operation::Pause)
            .unwrap();
        w.scoped_indexing(Some(&d), Group::Catalog, Operation::Pause)
            .unwrap();
        w.scoped_indexing(None, Group::All, Operation::Pause)
            .unwrap();
        w.refresh_all_libraries().unwrap();
        w.refresh_all_libraries().unwrap();
        assert_eq!(w.pending.len(), 4);
        assert!(w.pending.values().all(|job| !job.running()));
        w.scoped_indexing(None, Group::All, Operation::Resume)
            .unwrap();
        assert_eq!(w.scan_status[&a]["state"], "paused");
        assert_eq!(w.scan_status[&b]["state"], "scanning");
        assert_eq!(w.scan_status[&c]["state"], "queued");
        assert_eq!(w.scan_status[&d]["state"], "paused");
        w.refresh_library(&c).unwrap();
        let drain = |w: &mut Workspace| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while w.pending.values().any(|job| job.running()) {
                assert!(std::time::Instant::now() < end);
                assert_eq!(w.pending.values().filter(|job| job.running()).count(), 1);
                w.finish_scans();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        drain(&mut w);
        assert_eq!(w.scan_status[&b]["state"], "failed");
        assert_eq!(w.scan_status[&c]["state"], "ready");
        assert!(
            w.catalog
                .get(&c)
                .unwrap()
                .folders
                .contains(&"new".to_string())
        );
        assert!(w.catalog.held(&c, Group::Analysis));
        w.scoped_indexing(Some(&a), Group::All, Operation::Resume)
            .unwrap();
        w.scoped_indexing(Some(&d), Group::Catalog, Operation::Resume)
            .unwrap();
        w.scoped_indexing(Some(&a), Group::All, Operation::Pause)
            .unwrap();
        assert_eq!(w.scan_status[&d]["state"], "scanning");
        drain(&mut w);
        assert_eq!(w.pending.len(), 1);
        w.scoped_indexing(Some(&a), Group::All, Operation::Resume)
            .unwrap();
        drain(&mut w);
        assert!(w.pending.is_empty());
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
