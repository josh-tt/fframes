//! Project-owned, nondestructive sample placements shared by preview, export and edit tools.
use crate::{AudioMap, AudioTimestamp, AudioTrack, TrackMix};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SampleArrangement {
    pub tracks: Vec<SampleLane>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SampleLane {
    pub id: String,
    pub name: String,
    /// Media-provider key. A host can resolve this through its own library.
    pub sample: String,
    #[serde(default)]
    pub mix: TrackMix,
    pub regions: Vec<SampleRegion>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SampleRegion {
    /// Unique across the project, unchanged by moving or swapping the sample.
    pub id: String,
    pub start: f64,
    pub duration: f64,
    /// Overrides the lane's source for this hit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
    /// Complete per-hit mix override. Omit it to inherit the lane mix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<TrackMix>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RegionPosition {
    pub id: String,
    pub start: f64,
}

impl SampleArrangement {
    pub fn validate(&self) -> Result<(), String> {
        let mut lanes = HashSet::new();
        let mut ids = HashSet::new();
        for track in &self.tracks {
            if track.id.is_empty() || !lanes.insert(&track.id) {
                return Err(format!("invalid or duplicate track ID {:?}", track.id));
            }
            for region in &track.regions {
                if region.id.is_empty() || !ids.insert(&region.id) {
                    return Err(format!("invalid or duplicate region ID {:?}", region.id));
                }
                let source = region.sample.as_ref().unwrap_or(&track.sample);
                let mix = region.mix.as_ref().unwrap_or(&track.mix);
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

    pub fn append_to<'a>(&'a self, mut audio: AudioMap<'a>) -> AudioMap<'a> {
        for lane in &self.tracks {
            for region in &lane.regions {
                let mut placement = AudioTrack::new(
                    region.sample.as_deref().unwrap_or(&lane.sample),
                    AudioTimestamp::ExactSecond(region.start)
                        ..AudioTimestamp::ExactSecond(region.start + region.duration),
                );
                placement.mix = region.mix.as_ref().unwrap_or(&lane.mix).clone();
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

    /// Move selected hits in time and between tracks as one edit. An inherited source
    /// or mix becomes explicit if the destination's default would change its sound.
    pub fn move_selected_across(
        &mut self,
        selected: &BTreeSet<String>,
        delta: f64,
        duration: f64,
        track_shift: isize,
    ) -> Vec<RegionPosition> {
        let shift = self.track_shift(selected, track_shift);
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
                    let sample = lane.sample.clone();
                    let mix = lane.mix.clone();
                    transfers.push((index.saturating_add_signed(shift), region, sample, mix));
                } else {
                    lane.regions.push(region);
                }
            }
        }
        for (index, mut region, sample, mix) in transfers {
            let lane = &mut self.tracks[index];
            if region.sample.is_none() && sample != lane.sample {
                region.sample = Some(sample);
            }
            if region.mix.is_none() && mix != lane.mix {
                region.mix = Some(mix);
            }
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
    #[test]
    fn group_moves_preserve_spacing_and_reject_stale_targets() {
        let mut p = SampleArrangement {
            tracks: vec![SampleLane {
                id: "track".into(),
                name: "Track".into(),
                sample: "one.wav".into(),
                mix: Default::default(),
                regions: [("a", 0.5), ("b", 1.5)]
                    .map(|(id, start)| SampleRegion {
                        id: id.into(),
                        start,
                        duration: 0.25,
                        sample: None,
                        mix: None,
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
