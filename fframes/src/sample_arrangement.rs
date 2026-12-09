//! Project-owned, nondestructive sample placements shared by preview, export and edit tools.
use crate::{AudioMap, AudioTimestamp, AudioTrack, TrackMix};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SampleArrangement {
    #[serde(default)]
    pub timing: crate::TimelineSettings,
    /// Runtime project master. Portable documents persist this at their top level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master_gain_db: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<crate::MusicalGrid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<ArrangementSection>,
    pub tracks: Vec<SampleLane>,
}

/// A song section spans from its start to the next section or the song end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArrangementSection {
    pub id: String,
    pub name: String,
    pub start: f64,
}

/// Persistent controls on the arrangement track, independent of region processing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SampleTrackState {
    pub gain_db: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    pub locked: bool,
}

impl SampleTrackState {
    pub fn set_mix(&mut self, gain_db: Option<f32>, pan: Option<f32>) -> Result<bool, String> {
        if gain_db.is_none() && pan.is_none() {
            return Err("Supply gain_db or pan".into());
        }
        if gain_db.is_some_and(|v| !(-96.0..=24.0).contains(&v))
            || pan.is_some_and(|v| !(-1.0..=1.0).contains(&v))
        {
            return Err("Gain must be -96 to +24 dB and pan -1 to +1".into());
        }
        let old = *self;
        self.gain_db = gain_db.unwrap_or(self.gain_db);
        self.pan = pan.unwrap_or(self.pan);
        Ok(*self != old)
    }
    pub fn audible(self, any_solo: bool) -> bool {
        !self.muted && (!any_solo || self.solo)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(try_from = "StoredLane")]
pub struct SampleLane {
    pub id: String,
    pub name: String,
    pub state: SampleTrackState,
    pub regions: Vec<SampleRegion>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SampleRegion {
    /// Unique across the project, unchanged by moving or swapping the sample.
    pub id: String,
    pub start: f64,
    pub duration: f64,
    /// Media-provider key for this placement.
    pub sample: String,
    #[serde(default)]
    pub mix: TrackMix,
}

// Older arrangements stored a shared sample and mix on each lane.
#[derive(Deserialize)]
struct StoredLane {
    id: String,
    name: String,
    sample: Option<String>,
    #[serde(default)]
    mix: TrackMix,
    #[serde(default)]
    state: SampleTrackState,
    regions: Vec<StoredRegion>,
}

#[derive(Deserialize)]
struct StoredRegion {
    id: String,
    start: f64,
    duration: f64,
    sample: Option<String>,
    mix: Option<TrackMix>,
}

impl TryFrom<StoredLane> for SampleLane {
    type Error = String;

    fn try_from(lane: StoredLane) -> Result<Self, Self::Error> {
        let mut regions = Vec::with_capacity(lane.regions.len());
        for stored in lane.regions {
            let sample = stored
                .sample
                .or_else(|| lane.sample.clone())
                .ok_or_else(|| format!("missing sample for region {}", stored.id))?;
            regions.push(SampleRegion {
                id: stored.id,
                start: stored.start,
                duration: stored.duration,
                sample,
                mix: stored.mix.unwrap_or_else(|| lane.mix.clone()),
            });
        }
        Ok(Self {
            id: lane.id,
            name: lane.name,
            state: lane.state,
            regions,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct RegionPosition {
    pub id: String,
    pub start: f64,
}

impl SampleArrangement {
    pub fn validate(&self) -> Result<(), String> {
        let mut section_ids = HashSet::new();
        for (i, section) in self.sections.iter().enumerate() {
            if section.id.trim().is_empty()
                || section.name.trim().is_empty()
                || !section_ids.insert(&section.id)
                || !section.start.is_finite()
                || (i == 0 && section.start != 0.)
                || (i > 0 && section.start <= self.sections[i - 1].start)
            {
                return Err("Invalid arrangement section or boundary".into());
            }
        }
        if let Some(grid) = self.music {
            grid.validate()?;
        }
        let mut lanes = HashSet::new();
        let mut ids = HashSet::new();
        for track in &self.tracks {
            let mut state = track.state;
            state.set_mix(Some(state.gain_db), Some(state.pan))?;
            if track.id.is_empty() || !lanes.insert(&track.id) {
                return Err(format!("invalid or duplicate track ID {:?}", track.id));
            }
            for region in &track.regions {
                if region.id.is_empty() || !ids.insert(&region.id) {
                    return Err(format!("invalid or duplicate region ID {:?}", region.id));
                }
                let source = &region.sample;
                let mix = &region.mix;
                let timing = &mix.timing;
                if timing
                    .start_quarters
                    .is_some_and(|q| self.music.is_none() || !q.is_finite() || q < 0.)
                    || timing
                        .source_bpm
                        .is_some_and(|v| !(1. ..=999.).contains(&v))
                    || timing
                        .source_seconds
                        .is_some_and(|v| !v.is_finite() || v <= 0.)
                    || timing
                        .fit_quarters
                        .is_some_and(|v| !v.is_finite() || v <= 0.)
                    || timing
                        .pitch_cents
                        .is_some_and(|v| !(-8000. ..=7200.).contains(&v))
                    || (timing.follow_tempo
                        && (self.music.is_none()
                            || (timing.source_bpm.is_none() && timing.fit_quarters.is_none())))
                {
                    return Err(format!("Invalid tempo settings for {}", region.id));
                }
                if timing.pitch_cents.is_some() && region.duration.max(region.source_span()) > 600.
                {
                    return Err("Stretch supports up to ten minutes per region. Trim the source or use Repitch.".into());
                }
                if source.is_empty()
                    || !mix.rate.is_finite()
                    || mix.rate <= 0.
                    || !mix.offset.is_finite()
                    || mix.offset < 0.
                {
                    return Err(format!(
                        "invalid sample source, rate or offset for region {}",
                        region.id
                    ));
                }
                if !(region.start + region.duration).is_finite()
                    || !region.start.is_finite()
                    || region.start < 0.
                    || !region.duration.is_finite()
                    || region.duration <= 0.
                {
                    return Err(format!("invalid timing for region {}", region.id));
                }
            }
        }
        Ok(())
    }

    /// Editing a group is atomic, including when any source or destination track is locked.
    pub fn selection_locked(&self, selected: &BTreeSet<String>, shift: isize) -> bool {
        self.tracks.iter().enumerate().any(|(i, lane)| {
            (lane.state.locked
                || self
                    .tracks
                    .get(i.saturating_add_signed(shift))
                    .is_some_and(|t| t.state.locked))
                && lane.regions.iter().any(|r| selected.contains(&r.id))
        })
    }

    /// Remove whole placements atomically. Tracks, media and surviving placement order are unchanged.
    pub fn delete_selected_regions(&mut self, ids: &BTreeSet<String>) -> Result<(), String> {
        if ids.is_empty() {
            return Err("Select regions to delete".into());
        }
        if self.selection_locked(ids, 0) {
            return Err("Selection includes a locked track".into());
        }
        if self
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .filter(|r| ids.contains(&r.id))
            .count()
            != ids.len()
        {
            return Err("Selection includes an unknown region".into());
        }
        for track in &mut self.tracks {
            track.regions.retain(|r| !ids.contains(&r.id));
        }
        Ok(())
    }

    /// Placement IDs gated by track mute or solo. Each placement also retains its own mix mute.
    pub fn muted_regions(&self) -> HashSet<String> {
        let any_solo = self.tracks.iter().any(|t| t.state.solo);
        self.tracks
            .iter()
            .filter(|t| !t.state.audible(any_solo))
            .flat_map(|t| t.regions.iter().map(|r| r.id.clone()))
            .collect()
    }

    pub fn append_to<'a>(&'a self, mut audio: AudioMap<'a>) -> AudioMap<'a> {
        let any_solo = self.tracks.iter().any(|t| t.state.solo);
        for lane in &self.tracks {
            for region in &lane.regions {
                let mut placement = AudioTrack::new(
                    &region.sample,
                    AudioTimestamp::ExactSecond(region.start)
                        ..AudioTimestamp::ExactSecond(region.start + region.duration),
                );
                placement.bus = Some((&lane.id, lane.state.gain_db, lane.state.pan));
                placement.muted = !lane.state.audible(any_solo);
                placement.mix = region.mix.clone();
                placement.region_id = Some(&region.id);
                audio.0.get_or_insert_with(Vec::new).push(placement);
            }
        }
        audio
    }

    /// Clamp a group drag to the first and last editable tracks, preserving track spacing.
    pub fn track_shift(&self, selected: &BTreeSet<String>, requested: isize) -> isize {
        if requested == 0 {
            return 0;
        }
        let mut occupied = self.tracks.iter().enumerate().filter_map(|(index, lane)| {
            lane.regions
                .iter()
                .any(|r| selected.contains(&r.id))
                .then_some(index)
        });
        let Some(first) = occupied.next() else {
            return 0;
        };
        let last = occupied.next_back().unwrap_or(first);
        requested.clamp(-(first as isize), (self.tracks.len() - 1 - last) as isize)
    }

    /// Adjust each selected region relative to its own gain. Reject stale selections atomically.
    pub fn adjust_selected_gain(
        &mut self,
        selected: &BTreeSet<String>,
        db: f32,
    ) -> Vec<RegionPosition> {
        self.update_selected_gain(selected, |gain| gain + db)
    }

    /// Set one absolute gain for all selected hits in a single edit.
    pub fn set_selected_gain(
        &mut self,
        selected: &BTreeSet<String>,
        db: f32,
    ) -> Vec<RegionPosition> {
        self.update_selected_gain(selected, |_| db)
    }

    fn update_selected_gain(
        &mut self,
        selected: &BTreeSet<String>,
        update: impl Fn(f32) -> f32,
    ) -> Vec<RegionPosition> {
        if self.selection_locked(selected, 0) {
            return Vec::new();
        }
        let regions: Vec<_> = self
            .tracks
            .iter_mut()
            .flat_map(|lane| &mut lane.regions)
            .filter(|r| selected.contains(&r.id))
            .collect();
        if regions.len() != selected.len()
            || regions
                .iter()
                .all(|r| update(r.mix.gain_db) == r.mix.gain_db)
            || regions.iter().any(|r| !update(r.mix.gain_db).is_finite())
        {
            return Vec::new();
        }
        regions
            .into_iter()
            .map(|region| {
                region.mix.gain_db = update(region.mix.gain_db);
                RegionPosition {
                    id: region.id.clone(),
                    start: region.start,
                }
            })
            .collect()
    }

    /// Move selected hits in time and between tracks as one edit.
    pub fn move_selected_across(
        &mut self,
        selected: &BTreeSet<String>,
        delta: f64,
        duration: f64,
        track_shift: isize,
    ) -> Vec<RegionPosition> {
        let shift = self.track_shift(selected, track_shift);
        if self.selection_locked(selected, shift) {
            return Vec::new();
        }
        let regions: Vec<_> = self
            .tracks
            .iter()
            .flat_map(|lane| &lane.regions)
            .filter(|region| selected.contains(&region.id))
            .collect();
        let start = regions
            .iter()
            .map(|r| r.start)
            .fold(f64::INFINITY, f64::min);
        let end = regions
            .iter()
            .map(|r| r.start + r.duration)
            .fold(0., f64::max);
        if regions.len() != selected.len()
            || regions.is_empty()
            || !delta.is_finite()
            || !duration.is_finite()
            || end - start > duration
        {
            return Vec::new();
        }
        let delta = delta.clamp(-start, duration - end);
        if shift == 0 && delta == 0. {
            return Vec::new();
        }
        let mut positions = Vec::with_capacity(selected.len());
        if shift == 0 {
            for region in self
                .tracks
                .iter_mut()
                .flat_map(|t| &mut t.regions)
                .filter(|r| selected.contains(&r.id))
            {
                region.start += delta;
                positions.push(RegionPosition {
                    id: region.id.clone(),
                    start: region.start,
                });
            }
            return positions;
        }
        let mut transfers = Vec::with_capacity(selected.len());
        for (index, lane) in self.tracks.iter_mut().enumerate() {
            for mut region in std::mem::take(&mut lane.regions) {
                if selected.contains(&region.id) {
                    region.start += delta;
                    transfers.push((index.saturating_add_signed(shift), region));
                } else {
                    lane.regions.push(region);
                }
            }
        }
        for (index, region) in transfers {
            let lane = &mut self.tracks[index];
            positions.push(RegionPosition {
                id: region.id.clone(),
                start: region.start,
            });
            lane.regions.push(region);
        }
        positions
    }

    /// Move a selection together, retaining inter-hit timing and clamping at song boundaries.
    pub fn move_selected(
        &mut self,
        selected: &std::collections::BTreeSet<String>,
        delta: f64,
        duration: f64,
    ) -> Vec<RegionPosition> {
        self.move_selected_across(selected, delta, duration, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "cli")]
    #[test]
    fn legacy_defaults_become_independent_region_properties() {
        let json = r#"{"tracks":[
            {"id":"drums","name":"Drums","sample":"kick","mix":{"gain_db":-6,"pan":0.5},"regions":[
                {"id":"a","start":0,"duration":1},
                {"id":"b","start":1,"duration":1,"sample":"hat","mix":{"gain_db":-3}}]},
            {"id":"bass","name":"Bass","regions":[
                {"id":"c","start":0,"duration":1,"sample":"bass"}]}]}"#;
        let mut project: SampleArrangement = serde_json::from_str(json).unwrap();
        assert_eq!(project.tracks[0].regions[0].sample, "kick");
        assert_eq!(project.tracks[0].regions[0].mix.pan, 0.5);
        assert_eq!(project.tracks[0].regions[1].mix.pan, 0.);
        let ids = ["a".into(), "c".into()].into();
        assert_eq!(project.adjust_selected_gain(&ids, -2.).len(), 2);
        assert!(
            project
                .adjust_selected_gain(&["a".into(), "missing".into()].into(), 10.)
                .is_empty()
        );
        let saved = serde_json::to_value(&project).unwrap();
        for lane in saved["tracks"].as_array().unwrap() {
            assert!(lane.get("sample").is_none() && lane.get("mix").is_none());
        }
        let restored: SampleArrangement = serde_json::from_value(saved).unwrap();
        let gains: Vec<_> = restored
            .tracks
            .iter()
            .flat_map(|lane| &lane.regions)
            .map(|r| r.mix.gain_db)
            .collect();
        assert_eq!(gains, [-8., -3., -2.]);
    }

    #[test]
    fn group_moves_preserve_spacing_and_reject_stale_targets() {
        let mut p = SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            sections: Vec::new(),
            music: None,
            tracks: vec![SampleLane {
                id: "track".into(),
                name: "Track".into(),
                state: Default::default(),
                regions: [("a", 0.5), ("b", 1.5)]
                    .map(|(id, start)| SampleRegion {
                        id: id.into(),
                        start,
                        duration: 0.25,
                        sample: "one.wav".into(),
                        mix: Default::default(),
                    })
                    .to_vec(),
            }],
        };
        let both = ["a".to_string(), "b".to_string()].into();
        assert_eq!(p.move_selected(&both, 10., 2.)[0].start, 0.75);
        assert_eq!(p.move_selected(&both, -10., 2.)[1].start, 1.);
        assert!(
            p.move_selected(&["a".into(), "stale".into()].into(), 0.5, 2.)
                .is_empty()
        );
        assert_eq!(p.tracks[0].regions[0].start, 0.);
        p.tracks[0].regions[1].id = "a".into();
        assert!(p.validate().is_err());
    }
}
