//! Worker-owned folder counts. Readers copy only the folders displayed in Libraries.
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Folder {
    pub cached_only: bool,
    pub total: usize,
    pub ready: usize,
    pub failed: usize,
    pub without_evidence: usize,
    pub awaiting_hits: usize,
    pub active_source: Option<String>,
    pub hits_done: usize,
    pub hits_total: usize,
    pub paused: bool,
    #[serde(skip)]
    running: BTreeMap<String, (usize, usize)>,
}

impl Folder {
    pub(crate) fn completed(&mut self, path: &str) {
        self.running.remove(path);
        if self.active_source.as_deref() == Some(path) {
            self.active_source = self.running.keys().next().cloned();
            (self.hits_done, self.hits_total) =
                self.running.values().next().copied().unwrap_or_default();
        }
    }

    pub fn label(&self) -> String {
        let mut label = format!("Semantic {}/{} files", self.ready, self.total);
        if self.active_source.is_some() && self.hits_total > 0 {
            label.push_str(&format!(
                " · current file {}/{} hits",
                self.hits_done, self.hits_total
            ));
        } else if self.paused && self.ready + self.failed < self.total {
            label.push_str(" · paused");
        }
        if self.failed > 0 {
            label.push_str(&format!(" · {} failed", self.failed));
        }
        if self.awaiting_hits > 0 {
            label.push_str(&format!(" · {} awaiting hit detection", self.awaiting_hits));
        }
        label
    }
}

pub(crate) type Tree = BTreeMap<String, Folder>;
pub(crate) fn ancestors(tree: &mut Tree, path: &str, mut update: impl FnMut(&mut Folder)) {
    let mut child = path;
    while let Some((parent, _)) = child.rsplit_once('/') {
        update(tree.entry(parent.into()).or_default());
        child = parent;
    }
    update(tree.entry(String::new()).or_default());
}

#[derive(Debug, Default)]
pub(crate) struct Progress {
    pub generation: u64,
    pub libraries: BTreeMap<String, Tree>,
}
impl Progress {
    pub(crate) fn active(&mut self, lib: &str, path: &str, done: usize, total: usize) {
        if let Some(tree) = self.libraries.get_mut(lib) {
            ancestors(tree, path, |f| {
                f.running.insert(path.into(), (done, total));
                if f.active_source.is_none() {
                    f.active_source = Some(path.into());
                }
                if f.active_source.as_deref() == Some(path) {
                    f.hits_done = done;
                    f.hits_total = total;
                }
            });
            self.generation += 1;
        }
    }
    pub(crate) fn finish(&mut self, paused: bool) {
        for tree in self.libraries.values_mut() {
            for f in tree.values_mut() {
                f.running.clear();
                f.active_source = None;
                f.hits_done = 0;
                f.hits_total = 0;
                f.paused = paused && f.ready + f.failed < f.total;
            }
        }
        self.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_sources_keep_parent_active_until_last_commit() {
        let mut progress = Progress::default();
        progress.libraries.insert("pack".into(), Tree::new());
        progress.active("pack", "Drums/a.wav", 1, 4);
        progress.active("pack", "Drums/b.wav", 2, 8);
        let tree = progress.libraries.get_mut("pack").unwrap();
        assert_eq!(tree["Drums"].active_source.as_deref(), Some("Drums/a.wav"));
        ancestors(tree, "Drums/a.wav", |f| f.completed("Drums/a.wav"));
        assert_eq!(tree[""].active_source.as_deref(), Some("Drums/b.wav"));
        assert_eq!((tree[""].hits_done, tree[""].hits_total), (2, 8));
        ancestors(tree, "Drums/b.wav", |f| f.completed("Drums/b.wav"));
        assert!(tree["Drums"].active_source.is_none());
        assert_eq!((tree[""].hits_done, tree[""].hits_total), (0, 0));
    }

    #[test]
    fn active_hits_follow_only_source_ancestors() {
        let mut tree = Tree::new();
        ancestors(&mut tree, "Drums/Kicks/a.wav", |f| f.total += 1);
        ancestors(&mut tree, "Drums/Snares/b.wav", |f| {
            f.total += 1;
            f.ready += 1;
        });
        let mut progress = Progress::default();
        progress.libraries.insert("pack".into(), tree);
        progress.active("pack", "Drums/Kicks/a.wav", 2, 8);
        let tree = &progress.libraries["pack"];
        for parent in ["", "Drums", "Drums/Kicks"] {
            assert_eq!(
                tree[parent].active_source.as_deref(),
                Some("Drums/Kicks/a.wav")
            );
            assert!(tree[parent].label().contains("current file 2/8 hits"));
        }
        assert_eq!(tree[""].ready, 1);
        assert_eq!(tree[""].total, 2);
        assert!(tree["Drums/Snares"].active_source.is_none());
        progress.finish(true);
        let tree = &progress.libraries["pack"];
        assert!(tree["Drums/Kicks"].active_source.is_none());
        assert_eq!(tree["Drums/Kicks"].label(), "Semantic 0/1 files · paused");
        assert!(!tree["Drums/Snares"].paused);
    }
}
