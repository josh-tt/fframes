//! Session history for committed arrangement edits. One entry can affect many regions.
use fframes::{RegionPosition, SampleArrangement, SampleRegion};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Undo,
    Redo,
}

#[derive(Default)]
pub(crate) struct ArrangementEdit {
    grid: Option<(Option<fframes::MusicalGrid>, fframes::MusicalGrid)>,
    metadata: Option<(String, String, String, String)>,
    track_state: Option<(String, fframes::SampleTrackState, fframes::SampleTrackState)>,
    before: Vec<SavedPlacement>,
    after: Vec<SavedPlacement>,
}

struct SavedPlacement {
    track_id: String,
    index: usize,
    region: SampleRegion,
}

impl ArrangementEdit {
    pub fn capture(
        before: &SampleArrangement,
        after: &SampleArrangement,
        selected: &BTreeSet<String>,
    ) -> Self {
        let capture = |project: &SampleArrangement| {
            let mut placements = Vec::with_capacity(selected.len());
            for lane in &project.tracks {
                for (index, region) in lane.regions.iter().enumerate() {
                    if selected.contains(&region.id) {
                        placements.push(SavedPlacement {
                            track_id: lane.id.clone(),
                            index,
                            region: region.clone(),
                        });
                    }
                }
            }
            placements
        };
        Self {
            grid: None,
            metadata: None,
            track_state: None,
            before: capture(before),
            after: capture(after),
        }
    }

    pub fn track_state(
        id: String,
        before: fframes::SampleTrackState,
        after: fframes::SampleTrackState,
    ) -> Self {
        Self {
            grid: None,
            metadata: None,
            track_state: Some((id, before, after)),
            before: Vec::new(),
            after: Vec::new(),
        }
    }

    pub fn grid(before: Option<fframes::MusicalGrid>, after: fframes::MusicalGrid) -> Self {
        Self {
            grid: Some((before, after)),
            ..Self::default()
        }
    }

    pub fn metadata(kind: &str, id: &str, before: String, after: String) -> Self {
        Self {
            grid: None,
            metadata: Some((kind.into(), id.into(), before, after)),
            track_state: None,
            before: Vec::new(),
            after: Vec::new(),
        }
    }

    pub fn apply_metadata(
        project: &mut SampleArrangement,
        kind: &str,
        id: &str,
        value: &str,
    ) -> Result<String, String> {
        if value.trim().is_empty() {
            return Err("Enter a nonempty value".into());
        }
        if kind == "track" {
            let track = project
                .tracks
                .iter_mut()
                .find(|t| t.id == id)
                .ok_or("Unknown track")?;
            return Ok(std::mem::replace(&mut track.name, value.into()));
        }
        let section = project
            .sections
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or("Unknown section")?;
        if kind == "section" {
            return Ok(std::mem::replace(&mut section.name, value.into()));
        }
        let seconds = value.parse().map_err(|_| "Enter seconds")?;
        Ok(std::mem::replace(&mut section.start, seconds).to_string())
    }

    fn replay(
        &self,
        current: &SampleArrangement,
        direction: Direction,
    ) -> (SampleArrangement, Vec<RegionPosition>) {
        let placements = match direction {
            Direction::Undo => &self.before,
            Direction::Redo => &self.after,
        };
        let ids: BTreeSet<_> = placements.iter().map(|p| p.region.id.as_str()).collect();
        let mut project = current.clone();
        if let Some((before, after)) = self.grid {
            project.music = match direction {
                Direction::Undo => before,
                Direction::Redo => Some(after),
            };
            return (project, Vec::new());
        }
        if let Some((kind, id, before, after)) = &self.metadata {
            let value = match direction {
                Direction::Undo => before,
                Direction::Redo => after,
            };
            Self::apply_metadata(&mut project, kind, id, value).expect("committed metadata");
            return (project, Vec::new());
        }
        if let Some((id, before, after)) = &self.track_state {
            if let Some(track) = project.tracks.iter_mut().find(|t| t.id == *id) {
                track.state = match direction {
                    Direction::Undo => *before,
                    Direction::Redo => *after,
                };
            }
            return (project, Vec::new());
        }
        let mut positions = Vec::with_capacity(ids.len());
        for lane in &mut project.tracks {
            lane.regions.retain(|r| !ids.contains(r.id.as_str()));
            for p in placements.iter().filter(|p| p.track_id == lane.id) {
                lane.regions.insert(p.index, p.region.clone());
                positions.push(RegionPosition {
                    id: p.region.id.clone(),
                    start: p.region.start,
                });
            }
        }
        (project, positions)
    }
}

#[derive(Default)]
pub(crate) struct EditHistory {
    entries: Vec<ArrangementEdit>,
    applied: usize,
}

impl EditHistory {
    pub fn record(&mut self, edit: ArrangementEdit) {
        self.entries.truncate(self.applied);
        self.entries.push(edit);
        self.applied += 1;
    }

    fn next_cursor(&self, direction: Direction) -> Option<usize> {
        match direction {
            Direction::Undo => self.applied.checked_sub(1),
            Direction::Redo => (self.applied < self.entries.len()).then_some(self.applied + 1),
        }
    }

    pub fn available(&self, direction: Direction) -> bool {
        self.next_cursor(direction).is_some()
    }

    pub fn prepare(
        &self,
        project: &SampleArrangement,
        direction: Direction,
    ) -> Option<(SampleArrangement, Vec<RegionPosition>)> {
        let next = self.next_cursor(direction)?;
        Some(self.entries[self.applied.min(next)].replay(project, direction))
    }

    pub fn did_apply(&mut self, direction: Direction) {
        self.applied = self.next_cursor(direction).expect("prepared history entry");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fframes::{SampleLane, TrackMix};

    #[test]
    fn cross_track_move_preserves_effective_sound_and_undo_restores_inheritance_and_order() {
        let kick_mix = TrackMix {
            gain_db: -6.,
            offset: 0.12,
            pan: -0.3,
            fade_out: 0.02,
            rate: 1.25,
            ..Default::default()
        };
        let lane = |id: &str| SampleLane {
            id: id.into(),
            name: id.into(),
            state: Default::default(),
            regions: vec![],
        };
        let mut before = SampleArrangement {
            sections: Vec::new(),
            music: None,
            tracks: vec![lane("kick"), lane("hat"), lane("snare")],
        };
        for (lane, id, start) in [(0, "a", 1.), (0, "b", 1.5), (1, "c", 2.)] {
            before.tracks[lane].regions.push(SampleRegion {
                id: id.into(),
                start,
                duration: 0.25,
                sample: if lane == 0 { "kick.wav" } else { "hat.wav" }.into(),
                mix: if lane == 0 {
                    kick_mix.clone()
                } else {
                    Default::default()
                },
            });
        }
        let selection = ["a".into(), "c".into()].into();
        let mut after = before.clone();
        after.move_selected_across(&selection, 0.375, 4., 2);
        let kick = &after.tracks[1].regions[0];
        assert_eq!(
            (
                kick.id.as_str(),
                kick.start,
                kick.sample.as_str(),
                &kick.mix
            ),
            ("a", 1.375, "kick.wav", &kick_mix)
        );
        assert_eq!(after.tracks[2].regions[0].sample.as_str(), "hat.wav");
        let edit = ArrangementEdit::capture(&before, &after, &selection);
        let (restored, _) = edit.replay(&after, Direction::Undo);
        let kick = &restored.tracks[0].regions[0];
        assert_eq!(
            (
                kick.id.as_str(),
                kick.start,
                kick.sample.as_str(),
                &kick.mix
            ),
            ("a", 1., "kick.wav", &kick_mix)
        );
        assert_eq!(restored.tracks[0].regions[1].id, "b");
        assert_eq!(restored.tracks[1].regions[0].start, 2.);
        let (redone, _) = edit.replay(&restored, Direction::Redo);
        assert_eq!(redone.tracks[1].regions[0].mix, kick_mix);
        assert_eq!(redone.tracks[1].regions[0].start, 1.375);
    }
}
