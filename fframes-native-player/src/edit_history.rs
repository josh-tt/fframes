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
    sections: Option<(
        Vec<fframes::ArrangementSection>,
        Vec<fframes::ArrangementSection>,
    )>,
    metadata: Option<(String, String, String, String)>,
    track_states: Vec<(String, fframes::SampleTrackState, fframes::SampleTrackState)>,
    before: Vec<SavedPlacement>,
    after: Vec<SavedPlacement>,
}

struct SavedPlacement {
    track_id: String,
    index: usize,
    region: SampleRegion,
}

impl ArrangementEdit {
    pub fn validate_tracks(song: &SampleArrangement, ids: &BTreeSet<String>) -> Result<(), String> {
        if ids.is_empty() {
            return Err("Select at least one track".into());
        }
        if song.tracks.iter().filter(|t| ids.contains(&t.id)).count() != ids.len() {
            return Err("Unknown track ID".into());
        }
        Ok(())
    }

    pub fn delete_tracks(
        song: &mut SampleArrangement,
        ids: &BTreeSet<String>,
        confirm: impl FnOnce(usize) -> Result<bool, String>,
    ) -> Result<Option<BTreeSet<String>>, String> {
        Self::validate_tracks(song, ids)?;
        let mut regions = BTreeSet::new();
        for track in song.tracks.iter().filter(|t| ids.contains(&t.id)) {
            if track.state.locked {
                return Err(format!("Unlock {} before deleting tracks", track.name));
            }
            regions.extend(track.regions.iter().map(|r| r.id.clone()));
        }
        if !regions.is_empty() && !confirm(regions.len())? {
            return Ok(None);
        }
        song.tracks.retain(|t| !ids.contains(&t.id));
        Ok(Some(regions))
    }

    pub fn confirm_track_regions(count: usize, confirmed: Option<usize>) -> Result<bool, String> {
        if confirmed != Some(count) {
            return Err(format!(
                "Deleting these tracks removes {count} regions, including any outside the cycle. Confirm the region count before deleting."
            ));
        }
        Ok(true)
    }

    pub fn can_shift(
        song: &SampleArrangement,
        selected: impl Fn(&str) -> bool,
        direction: crate::session::TrackDirection,
    ) -> Result<(), String> {
        if song
            .tracks
            .iter()
            .any(|t| selected(&t.id) && t.state.locked)
        {
            return Err("Unlock selected tracks before moving them".into());
        }
        let edge = match direction {
            crate::session::TrackDirection::Up => song.tracks.first(),
            crate::session::TrackDirection::Down => song.tracks.last(),
        };
        if edge.is_some_and(|t| selected(&t.id)) {
            return Err("Selected tracks are already at the edge".into());
        }
        Ok(())
    }

    pub fn shift_tracks(
        song: &mut SampleArrangement,
        ids: &BTreeSet<String>,
        direction: crate::session::TrackDirection,
    ) -> Result<(), String> {
        Self::validate_tracks(song, ids)?;
        Self::can_shift(song, |id| ids.contains(id), direction)?;
        // Visit the leading edge first so contiguous runs move exactly once.
        let tracks = &mut song.tracks;
        match direction {
            crate::session::TrackDirection::Up => {
                for i in 1..tracks.len() {
                    if ids.contains(&tracks[i].id) {
                        tracks.swap(i, i - 1);
                    }
                }
            }
            crate::session::TrackDirection::Down => {
                for i in (0..tracks.len() - 1).rev() {
                    if ids.contains(&tracks[i].id) {
                        tracks.swap(i, i + 1);
                    }
                }
            }
        }
        Ok(())
    }

    /// Move the entire track to its final one-based position, keeping every track ID stable.
    pub fn move_track(
        song: &mut SampleArrangement,
        id: &str,
        position: usize,
    ) -> Result<bool, String> {
        let index = song
            .tracks
            .iter()
            .position(|t| t.id == id)
            .ok_or("Unknown track")?;
        if !(1..=song.tracks.len()).contains(&position) {
            return Err(format!(
                "Enter a track position from 1 to {}",
                song.tracks.len()
            ));
        }
        if song.tracks[index].state.locked {
            return Err("Track is locked".into());
        }
        if index == position - 1 {
            return Ok(false);
        }
        let track = song.tracks.remove(index);
        song.tracks.insert(position - 1, track);
        Ok(true)
    }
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
            sections: None,
            grid: None,
            metadata: None,
            track_states: Vec::new(),
            before: capture(before),
            after: capture(after),
        }
    }

    pub fn patch_tracks(
        song: &mut SampleArrangement,
        ids: &BTreeSet<String>,
        patch: crate::session::TrackPatch,
    ) -> Result<Option<Self>, String> {
        if ids.is_empty() {
            return Err("Choose at least one track".into());
        }
        if patch.muted.is_none() && patch.solo.is_none() && patch.locked.is_none() {
            return Err("Specify muted, solo, or locked".into());
        }
        let mut tracks: Vec<_> = song
            .tracks
            .iter_mut()
            .filter(|t| ids.contains(&t.id))
            .collect();
        if tracks.len() != ids.len() {
            return Err("Unknown track ID".into());
        }
        let mut edit = Self::default();
        for track in &mut tracks {
            let before = track.state;
            let after = fframes::SampleTrackState {
                muted: patch.muted.unwrap_or(before.muted),
                solo: patch.solo.unwrap_or(before.solo),
                locked: patch.locked.unwrap_or(before.locked),
                ..before
            };
            if before != after {
                edit.track_states.push((track.id.clone(), before, after));
                track.state = after;
            }
        }
        Ok((!edit.track_states.is_empty()).then_some(edit))
    }

    pub fn grid(before: Option<fframes::MusicalGrid>, after: fframes::MusicalGrid) -> Self {
        Self {
            grid: Some((before, after)),
            ..Self::default()
        }
    }

    pub fn sections(
        before: Vec<fframes::ArrangementSection>,
        after: Vec<fframes::ArrangementSection>,
    ) -> Self {
        Self {
            sections: Some((before, after)),
            ..Self::default()
        }
    }
    pub fn create_arrangement_section(
        song: &mut SampleArrangement,
        name: &str,
        bar: Option<u32>,
        seconds: Option<f64>,
        duration: f64,
    ) -> Result<String, String> {
        let start = match (bar, seconds) {
            (Some(b), None) if b > 0 => {
                f64::from(b - 1) * song.music.ok_or("Bars require a musical grid")?.bar()
            }
            (None, Some(s)) => s,
            _ => return Err("Specify either a positive start bar or start seconds".into()),
        };
        if name.trim().is_empty() {
            return Err("Enter a section name".into());
        }
        if !start.is_finite() || !(0.0..duration).contains(&start) {
            return Err("Section must start within the song".into());
        }
        let i = song.sections.partition_point(|s| s.start < start);
        if song.sections.get(i).is_some_and(|s| s.start == start) {
            return Err("An arrangement section already starts here".into());
        }
        let make = |name: &str, start| fframes::ArrangementSection {
            id: crate::projects::document::id(),
            name: name.into(),
            start,
        };
        let section = make(name.trim(), start);
        let id = section.id.clone();
        if song.sections.is_empty() && start > 0. {
            song.sections.push(make("Opening", 0.));
            song.sections.push(section)
        } else {
            song.sections.insert(i, section)
        }
        Ok(id)
    }
    pub fn metadata(kind: &str, id: &str, before: String, after: String) -> Self {
        Self {
            sections: None,
            grid: None,
            metadata: Some((kind.into(), id.into(), before, after)),
            track_states: Vec::new(),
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
        if let Some((before, after)) = &self.sections {
            project.sections = match direction {
                Direction::Undo => before,
                Direction::Redo => after,
            }
            .clone();
            return (project, Vec::new());
        }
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
        if !self.track_states.is_empty() {
            for (id, before, after) in &self.track_states {
                if let Some(track) = project.tracks.iter_mut().find(|t| t.id == *id) {
                    track.state = match direction {
                        Direction::Undo => *before,
                        Direction::Redo => *after,
                    };
                }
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
            timing: Default::default(),
            master_gain_db: None,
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
