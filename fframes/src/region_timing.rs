//! Authoritative musical coordinates and source-time mapping shared by all editors.
use crate::{MusicalGrid, SampleArrangement, SampleRegion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineSettings {
    pub beats: bool,
    pub auto_match: bool,
    pub end_beats: bool,
    pub section_beats: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegionTiming {
    pub start_quarters: Option<f64>,
    pub source_bpm: Option<f64>,
    pub follow_tempo: bool,
    /// Independent pitch in cents. None uses tape-style rate.
    pub pitch_cents: Option<f64>,
    /// Musical target for an explicitly fitted slice.
    pub fit_quarters: Option<f64>,
    pub source_seconds: Option<f64>,
}
impl RegionTiming {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
impl SampleRegion {
    pub fn anchor(&mut self, beats: bool, grid: Option<MusicalGrid>) -> Result<(), String> {
        self.mix.timing.start_quarters = if beats {
            Some(self.start / grid.ok_or("Set the musical grid first")?.quarter())
        } else {
            None
        };
        Ok(())
    }
    pub fn source_span(&self) -> f64 {
        self.mix
            .timing
            .source_seconds
            .unwrap_or(self.duration * f64::from(self.mix.rate))
    }
    pub fn sync_slice(&mut self) {
        let t = &mut self.mix.timing;
        if let Some(length) = t.source_seconds {
            let new = self.duration * f64::from(self.mix.rate);
            if (length - new).abs() > length * 1e-7 {
                if let Some(q) = &mut t.fit_quarters {
                    *q *= new / length;
                }
                t.source_seconds = Some(new);
            }
        }
    }
    pub fn follow(&mut self, on: bool, grid: Option<MusicalGrid>) -> Result<(), String> {
        if !on {
            self.mix.timing.follow_tempo = false;
            self.mix.timing.fit_quarters = None;
            if self.mix.timing.pitch_cents.is_none() {
                self.mix.timing.source_seconds = None;
            }
            return Ok(());
        }
        let g = grid.ok_or("Set the musical grid first")?;
        let span = self.source_span();
        let t = &mut self.mix.timing;
        let length = if let Some(q) = t.fit_quarters {
            q * g.quarter()
        } else {
            span * t.source_bpm.ok_or("Enter Source BPM or use Fit to bars")? / g.bpm
        };
        let speed = span / length;
        if !(0.01..=64.).contains(&speed) || !length.is_finite() || length < 0.0001 {
            return Err("Tempo match exceeds playback limits".into());
        }
        t.source_seconds = Some(span);
        t.follow_tempo = true;
        self.duration = length;
        self.mix.rate = speed as f32;
        Ok(())
    }
    pub fn set_stretch(&mut self, on: bool) {
        if on {
            let span = self.source_span();
            self.mix.timing.source_seconds = Some(span);
            self.mix.timing.pitch_cents.get_or_insert(0.);
        } else {
            self.mix.timing.pitch_cents = None;
            if !self.mix.timing.follow_tempo {
                self.mix.timing.source_seconds = None;
            }
        }
    }
    pub fn resize_stretched(
        &mut self,
        seconds: f64,
        grid: Option<MusicalGrid>,
    ) -> Result<(), String> {
        let span = self.source_span();
        let speed = span / seconds;
        if !(0.01..=64.).contains(&speed) {
            return Err("Duration exceeds playback limits".into());
        }
        if self.mix.timing.follow_tempo {
            self.mix.timing.fit_quarters =
                Some(seconds / grid.ok_or("Set the musical grid first")?.quarter());
        }
        self.mix.timing.source_seconds = Some(span);
        self.mix.rate = speed as f32;
        self.duration = seconds;
        Ok(())
    }
}
impl SampleArrangement {
    pub fn sync_positions(&mut self) {
        for r in self.tracks.iter_mut().flat_map(|t| &mut t.regions) {
            if let (Some(g), Some(q)) = (self.music, &mut r.mix.timing.start_quarters) {
                if (*q * g.quarter() - r.start).abs() > 1e-12 {
                    *q = r.start / g.quarter();
                }
            }
            r.sync_slice();
        }
    }
    /// Stage the entire change so validation, locks and song-end conflicts are atomic.
    pub fn retime(
        &self,
        grid: MusicalGrid,
        duration: f64,
        extend: bool,
    ) -> Result<(Self, f64), String> {
        grid.validate()?;
        let mut next = self.clone();
        next.sync_positions();
        let scale = self.music.map_or(1., |old| old.bpm / grid.bpm);
        let mut end = if self.timing.end_beats {
            duration * scale
        } else {
            duration
        };
        next.music = Some(grid);
        if scale == 1. {
            return Ok((next, duration));
        }
        for s in &mut next.sections {
            if next
                .timing
                .section_beats
                .get(&s.id)
                .copied()
                .unwrap_or(next.timing.beats)
            {
                s.start *= scale;
            }
        }
        let mut required: f64 = 0.;
        for lane in &mut next.tracks {
            for r in &mut lane.regions {
                let old = (r.start, r.duration);
                if let Some(q) = r.mix.timing.start_quarters {
                    r.start = q * grid.quarter();
                }
                if r.mix.timing.follow_tempo {
                    r.follow(true, Some(grid))?;
                }
                if lane.state.locked && old != (r.start, r.duration) {
                    return Err(format!("Track {} is locked", lane.name));
                }
                required = required.max(r.start + r.duration);
            }
        }
        if required > end + 1e-8 {
            if !extend {
                return Err(format!(
                    "Extend song to {required:.6} seconds to keep all audio"
                ));
            }
            end = required;
        }
        next.validate()?;
        if next.sections.last().is_some_and(|s| s.start >= end) {
            return Err("Section outside the new song length".into());
        }
        Ok((next, end))
    }
}

impl SampleArrangement {
    /// Change one placement preference without moving existing audio.
    pub fn set_timeline(
        &mut self,
        setting: &str,
        value: &str,
        section: Option<&str>,
    ) -> Result<(), String> {
        let on = match (setting, value) {
            ("auto_match", "on") => true,
            ("auto_match", "off") => false,
            ("auto_match", _) => return Err("Use on or off".into()),
            (_, "beats") => true,
            (_, "time") => false,
            _ => return Err("Use beats or time".into()),
        };
        if on && self.music.is_none() {
            return Err("Set the musical grid first".into());
        }
        match setting {
            "default_anchor" => {
                for s in &self.sections {
                    self.timing
                        .section_beats
                        .entry(s.id.clone())
                        .or_insert(self.timing.beats);
                }
                self.timing.beats = on;
            }
            "auto_match" => self.timing.auto_match = on,
            "end_anchor" => self.timing.end_beats = on,
            "section_anchor" => {
                let id = section
                    .filter(|id| self.sections.iter().any(|s| s.id == *id))
                    .ok_or("Select a section")?;
                self.timing.section_beats.insert(id.into(), on);
            }
            _ => return Err("Unknown timeline setting".into()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grid(bpm: f64) -> MusicalGrid {
        MusicalGrid {
            bpm,
            ..Default::default()
        }
    }
    #[test]
    fn retime_mixed_anchors_and_lock_conflicts() {
        let region = |id: &str, duration| SampleRegion {
            id: id.into(),
            sample: id.into(),
            start: 8.,
            duration,
            mix: Default::default(),
        };
        let mut song = SampleArrangement {
            tracks: vec![crate::SampleLane {
                id: "lane".into(),
                name: "Loop".into(),
                state: Default::default(),
                regions: vec![region("a", 7.68), region("b", 1.)],
            }],
            ..Default::default()
        };
        song.music = Some(grid(120.));
        let r = &mut song.tracks[0].regions[0];
        r.anchor(true, song.music).unwrap();
        r.mix.timing.source_bpm = Some(125.);
        r.follow(true, song.music).unwrap();
        assert_eq!((r.duration, r.mix.rate), (8., 0.96));
        r.set_stretch(true);
        assert!(song.retime(grid(100.), 16., false).is_err());
        let (mut next, end) = song.retime(grid(100.), 16., true).unwrap();
        assert_eq!(end, 19.2);
        assert_eq!(next.tracks[0].regions[1].start, 8.);
        next.tracks[0].state.locked = true;
        assert!(next.retime(grid(120.), end, true).is_err());
        next.tracks[0].state.locked = false;
        next.tracks[0].regions[0].start += 0.001234567;
        next.sync_positions();
        let orig = next.tracks[0].regions[0].start;
        for _ in 0..100 {
            for numerator in [6, 7] {
                next = next
                    .retime(
                        MusicalGrid {
                            bpm: 123.456,
                            numerator,
                            denominator: 8,
                        },
                        32.,
                        false,
                    )
                    .unwrap()
                    .0;
                next = next.retime(grid(100.), 32., false).unwrap().0;
            }
        }
        assert!((next.tracks[0].regions[0].start - orig).abs() < 1e-12);
        assert_eq!(next.tracks[0].regions[0].source_span(), 7.68);
    }
}
