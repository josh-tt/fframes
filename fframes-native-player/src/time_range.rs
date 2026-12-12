//! Editable placements captured relative to the start of a marked interval.
use fframes::{SampleArrangement, SampleRegion};
use std::ops::Range;

pub(crate) fn all_region_ids(song: &SampleArrangement) -> std::collections::BTreeSet<String> {
    song.tracks
        .iter()
        .flat_map(|track| track.regions.iter().map(|r| r.id.clone()))
        .collect()
}

#[derive(Clone, Debug)]
pub(crate) struct TimeRangeCopy {
    pub range: Range<f64>,
    tracks: Vec<(String, Vec<SampleRegion>)>,
}
impl TimeRangeCopy {
    pub(crate) fn uses_sample(&self, key: &str) -> bool {
        self.tracks
            .iter()
            .any(|(_, regions)| regions.iter().any(|r| r.sample == key))
    }

    pub fn capture(
        song: &SampleArrangement,
        range: Range<f64>,
        duration: f64,
    ) -> Result<Self, String> {
        if !range.start.is_finite()
            || !range.end.is_finite()
            || range.start < 0.
            || range.end <= range.start
            || range.end > duration + 1e-8
        {
            return Err("Source range must be inside the song".into());
        }
        let mut tracks = Vec::new();
        for t in &song.tracks {
            let mut regions = Vec::new();
            for r in &t.regions {
                let left = range.start.max(r.start);
                let right = range.end.min(r.start + r.duration);
                if right - left <= 1e-8 {
                    continue;
                }
                let mut c = r.clone();
                c.start = left - range.start;
                c.duration = right - left;
                c.sync_slice();
                let skipped = if r.mix.reverse {
                    r.start + r.duration - right
                } else {
                    left - r.start
                };
                c.mix.offset += skipped as f32 * r.mix.rate;
                regions.push(c);
            }
            if !regions.is_empty() {
                tracks.push((t.id.clone(), regions));
            }
        }
        if tracks.is_empty() {
            return Err("No regions overlap the source range".into());
        }
        Ok(Self { range, tracks })
    }
    /// Copy entire placements relative to the earliest selected start.
    pub fn selected(
        song: &SampleArrangement,
        ids: &std::collections::BTreeSet<String>,
    ) -> Result<Self, String> {
        let mut range = f64::INFINITY..0.0_f64;
        let mut tracks = Vec::new();
        let mut count = 0;
        for track in &song.tracks {
            let regions: Vec<_> = track
                .regions
                .iter()
                .filter(|r| ids.contains(&r.id))
                .cloned()
                .collect();
            for r in &regions {
                range.start = range.start.min(r.start);
                range.end = range.end.max(r.start + r.duration);
            }
            count += regions.len();
            if !regions.is_empty() {
                tracks.push((track.id.clone(), regions));
            }
        }
        if count == 0 || count != ids.len() {
            return Err("Select existing regions to copy".into());
        }
        for (_, regions) in &mut tracks {
            for r in regions {
                r.start -= range.start;
            }
        }
        Ok(Self { range, tracks })
    }
    pub fn duplicate_after(
        song: &mut SampleArrangement,
        ids: &std::collections::BTreeSet<String>,
    ) -> Result<(Vec<String>, f64), String> {
        let copy = Self::selected(song, ids)?;
        copy.paste(song, copy.range.end)
    }
    pub fn duplicate(
        song: &mut SampleArrangement,
        ids: &std::collections::BTreeSet<String>,
        delta: f64,
        shift: isize,
        duration: f64,
    ) -> Result<Vec<String>, String> {
        let mut copy = Self::selected(song, ids)?;
        let shift = song.track_shift(ids, shift);
        if song.selection_locked(ids, shift)
            || !delta.is_finite()
            || duration < copy.range.end - copy.range.start
        {
            return Err("Cannot duplicate to this destination".into());
        }
        let at = copy.range.start + delta.clamp(-copy.range.start, duration - copy.range.end);
        for (id, _) in &mut copy.tracks {
            let row = song.tracks.iter().position(|t| t.id == *id).unwrap();
            *id = song.tracks[row.saturating_add_signed(shift)].id.clone();
        }
        Ok(copy.paste(song, at.max(0.))?.0)
    }
    pub fn intersecting(
        song: &SampleArrangement,
        range: &Range<f64>,
    ) -> std::collections::BTreeSet<String> {
        song.tracks
            .iter()
            .flat_map(|t| &t.regions)
            .filter(|r| r.start < range.end && r.start + r.duration > range.start)
            .map(|r| r.id.clone())
            .collect()
    }
    pub fn count(&self) -> usize {
        self.tracks.iter().map(|(_, r)| r.len()).sum()
    }
    pub fn paste(
        &self,
        song: &mut SampleArrangement,
        at: f64,
    ) -> Result<(Vec<String>, f64), String> {
        let end = at + (self.range.end - self.range.start);
        if !at.is_finite() || at < 0. || !end.is_finite() {
            return Err("Invalid paste position".into());
        }
        let mut targets = Vec::new();
        for (id, _) in &self.tracks {
            let i = song
                .tracks
                .iter()
                .position(|t| t.id == *id)
                .ok_or("Original track no longer exists")?;
            if song.tracks[i].state.locked {
                return Err(format!("Track {} is locked", song.tracks[i].name));
            }
            targets.push(i);
        }
        let mut ids = Vec::new();
        for (i, (_, regions)) in targets.into_iter().zip(&self.tracks) {
            for src in regions {
                let mut r = src.clone();
                r.id = crate::projects::document::id();
                r.start += at;
                ids.push(r.id.clone());
                song.tracks[i].regions.push(r);
            }
        }
        Ok((ids, end))
    }
}
