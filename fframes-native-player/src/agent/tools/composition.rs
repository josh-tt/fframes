//! Draft-local sound handles and compact, editable arrangements.
mod pattern;
use super::*;
use crate::projects::library::Source;
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Sound {
    source: Source,
    bpm: Option<f64>,
    loop_beats: Option<usize>,
    seconds: Option<f64>,
    category: String,
    key: String,
    genre: String,
}

pub(super) fn advertise(v: &mut Vec<Value>, read_only: bool) {
    let id = json!({"type":"integer","minimum":0});
    let ids = json!({"type":"array","items":id,"uniqueItems":true,"maxItems":128});
    let number = json!({"type":"number"});
    let bpm = json!({"type":"number","minimum":1,"maximum":999});
    v.push(json!({
        "name":"find_compatible_sounds",
        "description":"Compact approved library search for any audio, including one-shots, vocals, textures and loops. Omit bpm to include untagged or unmetered audio. For whole-bar 4/4 loops use loops_only=true with bpm. Optional exact key keeps drums/percussion. Rows [source ID, name, loop quarter notes or null, category, key, genre, duration seconds]. IDs last this turn across searches. Supply them to compose_arrangement.",
        "inputSchema":{"type":"object","properties":{"bpm":bpm,"loops_only":{"type":"boolean"},"key":{"type":"string"},"genres":{"type":"array","items":{"type":"string"}},"query":{"type":"string"},"offset":id,"limit":{"type":"integer","minimum":1,"maximum":200}},"required":[],"additionalProperties":false}
    }));
    if read_only {
        return;
    }
    let unit = json!({"enum":["bars","beats","seconds"]});
    let pattern = pattern::schema(&ids, &unit);
    let range = json!({"type":"object","properties":{"start":number,"end":number,"tracks":ids,"unit":unit,"repeat":{"type":"boolean"}},"required":["start","tracks"],"additionalProperties":false});
    v.push(json!({
        "name":"compose_arrangement",
        "description":"Build an editable song on a blank single-track draft. tracks = distinct source IDs in mixer order. Use every slot. blocks accepts arrays of active zero-based track slots for successive block_bars (default 4, fill duration), or freely overlapping {start,end,tracks,unit,repeat} ranges. Can mix both, only arrays advance the regular grid. Fractional bars start at 1, meter beats and seconds at 0. Default unit seconds, override per range. Ranges play once unless repeat=true, end optional (song end). Arrays repeat matched loops and play other sounds once. Each entry retriggers. No stretching. Set bpm and meter or inherit project grid and selected loop tempo. sections maps zero-based block indices to names. Imports, trims, names, balances and measures master. Optional targets_db per slot. Errors roll back.",
        "inputSchema":{"type":"object","properties":{"tracks":ids,"blocks":{"type":"array","items":{"oneOf":[ids,range,pattern]},"minItems":1,"maxItems":1024},"duration_seconds":{"type":"number","exclusiveMinimum":0,"maximum":3600},"block_bars":{"type":"number","exclusiveMinimum":0},"unit":unit,"bpm":bpm,"numerator":{"type":"integer","minimum":1,"maximum":64},"denominator":{"enum":[1,2,4,8,16,32]},"sections":{"type":"object","additionalProperties":{"type":"string"}},"targets_db":{"type":"array","items":{"type":"number","minimum":-60,"maximum":-6}}},"required":["tracks","blocks","duration_seconds"],"additionalProperties":false}
    }));
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Find {
    bpm: Option<f64>,
    #[serde(default)]
    loops_only: bool,
    limit: Option<usize>,
    #[serde(default)]
    key: String,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    query: String,
    #[serde(default)]
    offset: usize,
}
impl Find {
    fn candidate(&self, row: &Value) -> Option<Sound> {
        let meta = &row["metadata"];
        let props = &meta["loop_properties"];
        let tag = |k: &str| {
            props[k]
                .as_str()
                .or_else(|| meta[k].as_str())
                .unwrap_or("")
                .trim()
        };
        let seconds = row["measurements"]["duration_seconds"]
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.);
        let loop_beats = self.bpm.zip(seconds).and_then(|(bpm, secs)| {
            let beats = secs * bpm / 60.;
            let whole = beats.round() as usize;
            (matches!(tag("time_signature"), "" | "4/4")
                && !tag("loop_type").to_lowercase().contains("one")
                && (4..=128).contains(&whole)
                && whole % 4 == 0
                && (beats - whole as f64).abs() <= 0.01)
                .then_some(whole)
        });
        if self.loops_only && loop_beats.is_none() {
            return None;
        }
        let genre = tag("genre");
        if !self.genres.is_empty() && !self.genres.iter().any(|v| v.eq_ignore_ascii_case(genre)) {
            return None;
        }
        let category = match tag("category") {
            "" => tag("instrument"),
            c => c,
        };
        let key = match tag("key_signature") {
            "" => match tag("musical_key") {
                "" => tag("key").to_string(),
                k => k.to_string(),
            },
            k => format!("{} {}", k, tag("key_type")).trim().to_string(),
        };
        if !self.key.trim().is_empty()
            && !matches!(category.to_lowercase().as_str(), "drums" | "percussion")
            && !self.key.trim().eq_ignore_ascii_case(&key)
        {
            return None;
        }
        Some(Sound {
            source: serde_json::from_value(row.clone()).ok()?,
            bpm: self.bpm,
            loop_beats,
            seconds,
            category: category.into(),
            genre: genre.into(),
            key,
        })
    }
}

impl Draft {
    pub(super) fn find_sounds(&mut self, a: &Value, stop: &AtomicBool) -> Result<Value, String> {
        let f: Find = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
        let limit = f.limit.unwrap_or(200);
        if !(1..=200).contains(&limit)
            || f.bpm.is_some_and(|b| !(1.0..=999.).contains(&b))
            || (f.loops_only && f.bpm.is_none())
        {
            return Err("Expected 1–200 results and 1–999 BPM. loops_only requires bpm.".into());
        }
        let media = self.media.as_ref().ok_or("Open a project")?;
        let query = match f.bpm {
            Some(bpm) => format!("bpm:{bpm} {}", f.query),
            None => f.query.clone(),
        };
        let mut results = vec![];
        let mut offset = 0;
        let mut matched = 0;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let page = media.search(None, &query, offset, 200)?;
            let rows = page["results"].as_array().ok_or("Missing search results")?;
            for row in rows {
                let Some(sound) = f.candidate(row) else {
                    continue;
                };
                matched += 1;
                if matched <= f.offset {
                    continue;
                }
                if results.len() == limit {
                    return Ok(json!({"bpm":f.bpm,"results":results,"next_offset":matched-1}));
                }
                let id = if let Some(i) = self
                    .sounds
                    .iter()
                    .position(|s| s.source == sound.source && s.bpm == sound.bpm)
                {
                    i
                } else {
                    self.sounds.push(sound);
                    self.sounds.len() - 1
                };
                let s = &self.sounds[id];
                let name = std::path::Path::new(&s.source.path)
                    .file_stem()
                    .and_then(|n| n.to_str());
                results.push(json!([
                    id,
                    name,
                    s.loop_beats,
                    s.category,
                    s.key,
                    s.genre,
                    s.seconds
                ]));
            }
            offset += rows.len();
            if rows.is_empty() || offset >= page["total"].as_u64().unwrap_or(0) as usize {
                break;
            }
        }
        Ok(json!({"bpm":f.bpm,"results":results,"total":matched}))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Score {
    tracks: Vec<usize>,
    blocks: Vec<Block>,
    duration_seconds: f64,
    block_bars: Option<f64>,
    bpm: Option<f64>,
    numerator: Option<u8>,
    denominator: Option<u8>,
    #[serde(default)]
    unit: Unit,
    #[serde(default)]
    sections: std::collections::BTreeMap<usize, String>,
    targets_db: Option<Vec<f64>>,
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Unit {
    Bars,
    Beats,
    #[default]
    Seconds,
}
impl Unit {
    fn seconds(self, n: f64, grid: fframes::MusicalGrid) -> f64 {
        let position = if matches!(self, Self::Bars) {
            n - 1.
        } else {
            n
        };
        position * self.seconds_per_unit(grid)
    }

    fn seconds_per_unit(self, grid: fframes::MusicalGrid) -> f64 {
        match self {
            Self::Bars => grid.bar(),
            Self::Beats => grid.beat(),
            Self::Seconds => 1.,
        }
    }
}
#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum Block {
    Regular(Vec<usize>),
    Range(RangeBlock),
    Pattern(pattern::Pattern),
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct RangeBlock {
    start: f64,
    end: Option<f64>,
    unit: Option<Unit>,
    tracks: Vec<usize>,
    #[serde(default)]
    repeat: bool,
}
struct Window<'a> {
    start: f64,
    end: f64,
    slots: &'a [usize],
    repeat: Option<bool>,
    triggers: Option<Vec<pattern::Trigger>>,
}

impl Score {
    fn validate(
        &self,
        sounds: &[Sound],
        mut grid: fframes::MusicalGrid,
    ) -> Result<(fframes::MusicalGrid, Vec<Window<'_>>), String> {
        let count = self.tracks.len();
        if !(1..=128).contains(&count)
            || !(1..=1024).contains(&self.blocks.len())
            || !(0. < self.duration_seconds && self.duration_seconds <= 3600.)
        {
            return Err("Expected 1–128 sources, 1–1024 blocks and up to 3600 seconds".into());
        }
        let mut sources = BTreeSet::new();
        let mut tempo = None;
        for &i in &self.tracks {
            let s = sounds
                .get(i)
                .ok_or("Use source IDs from find_compatible_sounds in this turn")?;
            if !sources.insert(&s.source) {
                return Err("Choose distinct sources".into());
            }
            if let Some(bpm) = s.bpm {
                if tempo.is_some_and(|t| t != bpm) {
                    return Err(
                        "Choose one source tempo. Omit bpm when searching for free-time sounds."
                            .into(),
                    );
                }
                tempo = Some(bpm);
            }
        }
        if self.bpm.zip(tempo).is_some_and(|(a, b)| a != b) {
            return Err(
                "Source tempo differs from requested BPM. Stretching is unavailable.".into(),
            );
        }
        grid.bpm = self.bpm.or(tempo).unwrap_or(grid.bpm);
        match (self.numerator, self.denominator) {
            (Some(n), Some(d)) => {
                grid.numerator = n;
                grid.denominator = d;
            }
            (None, None) => (),
            _ => return Err("Specify both meter fields".into()),
        }
        grid.validate()?;
        let span = self.block_bars.unwrap_or(4.) * grid.bar();
        if !span.is_finite() || span <= 0. {
            return Err("Expected a positive block_bars".into());
        }
        if self
            .targets_db
            .as_ref()
            .is_some_and(|v| v.len() != count || v.iter().any(|x| !(-60.0..=-6.0).contains(x)))
        {
            return Err("Supply one RMS target from -60 to -6 dB per slot".into());
        }
        let mut used = BTreeSet::new();
        let mut regular = 0;
        let mut windows = Vec::new();
        let mut budget = 262144;
        let mut remaining = 16384;
        for (b, block) in self.blocks.iter().enumerate() {
            let mut window = match block {
                Block::Regular(slots) => {
                    let start = regular as f64 * span;
                    regular += 1;
                    Window {
                        start,
                        end: (regular as f64 * span).min(self.duration_seconds),
                        slots,
                        repeat: None,
                        triggers: None,
                    }
                }
                Block::Range(r) => {
                    let unit = r.unit.unwrap_or(self.unit);
                    Window {
                        start: unit.seconds(r.start, grid),
                        end: r
                            .end
                            .map(|e| unit.seconds(e, grid))
                            .unwrap_or(self.duration_seconds),
                        slots: &r.tracks,
                        repeat: Some(r.repeat),
                        triggers: None,
                    }
                }
                Block::Pattern(p) => {
                    let unit = p.unit.unwrap_or(self.unit);
                    Window {
                        start: unit.seconds(p.start, grid),
                        end: p
                            .end
                            .map(|e| unit.seconds(e, grid))
                            .unwrap_or(self.duration_seconds),
                        slots: &p.tracks,
                        repeat: None,
                        triggers: None,
                    }
                }
            };
            if !window.start.is_finite()
                || !window.end.is_finite()
                || window.start < 0.
                || window.end - window.start < 0.0001
                || window.end > self.duration_seconds + 1e-8
            {
                return Err(format!(
                    "Invalid range in block {b}. Bars start at 1, beats and seconds at 0. Stay within the song."
                ));
            }
            let mut seen = BTreeSet::new();
            for &i in window.slots {
                if i >= count || !seen.insert(i) {
                    return Err(format!("Invalid or duplicate track slot {i} in block {b}"));
                }
                used.insert(i);
            }
            if let Block::Pattern(p) = block {
                window.triggers = Some(
                    p.expand(
                        window.start,
                        window.end.min(self.duration_seconds),
                        grid,
                        &mut budget,
                        &mut remaining,
                    )
                    .map_err(|e| format!("Block {b}: {e}"))?,
                );
            }
            windows.push(window);
        }
        if regular == self.blocks.len() && regular as f64 * span + 1e-8 < self.duration_seconds {
            return Err(format!(
                "Expected {} regular blocks",
                (self.duration_seconds / span).ceil()
            ));
        }
        let missing = (0..count).filter(|i| !used.contains(i)).collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(format!("Unused track slots {missing:?}"));
        }
        if self.sections.keys().any(|&i| i >= windows.len()) {
            return Err("Section starts outside song".into());
        }
        Ok((grid, windows))
    }
}

/// Count active lanes, including gaps and simultaneous ranges on the same lane.
fn active_slots(song: &SampleArrangement, duration: f64) -> (usize, usize) {
    let mut events = Vec::new();
    for lane in &song.tracks {
        let mut until = 0_f64;
        for r in &lane.regions {
            let end = r.start + r.duration;
            if end <= until {
                continue;
            }
            events.push((r.start.max(until), 1_i32));
            events.push((end, -1));
            until = end;
        }
    }
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut last, mut current, mut min, mut max) = (0., 0_i32, song.tracks.len(), 0);
    for (at, change) in events.into_iter().chain([(duration, 0)]) {
        if at - last > 1e-8 {
            min = min.min(current as usize);
            max = max.max(current as usize);
        }
        last = at;
        current += change;
    }
    (min, max)
}

impl Draft {
    pub(super) fn compose(&mut self, a: &Value, stop: &AtomicBool) -> Result<Value, String> {
        let score: Score = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
        if self.song.tracks.len() != 1
            || !self.song.tracks[0].regions.is_empty()
            || !self.song.sections.is_empty()
            || self.song.tracks[0].state.locked
            || self.song.tracks[0].state.muted
            || self.song.tracks[0].state.solo
        {
            return Err("Requires one empty unlocked, unmuted, unsoloed track and no sections. Use detailed tools for an existing song.".into());
        }
        let (grid, windows) = score.validate(&self.sounds, self.song.music.unwrap_or_default())?;
        let bpm = grid.bpm;
        let mut song = self.song.clone();
        song.music = Some(grid);
        song.master_gain_db = Some(-3.);
        if score.tracks.len() > 1 {
            crate::projects::append_audio_tracks(&mut song, score.tracks.len() - 1, None)?;
        }
        let duration = score.duration_seconds;
        for (&index, name) in &score.sections {
            crate::edit_history::ArrangementEdit::create_arrangement_section(
                &mut song,
                name,
                None,
                Some(windows[index].start),
                duration,
            )?;
        }
        let media = self.media.as_mut().ok_or("Open a project")?;
        let mark = media.import_checkpoint();
        let build = (|| -> Result<Value, String> {
            let mut regions = 0;
            let mut pattern_regions = 0;
            for (slot, &id) in score.tracks.iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let sound = &self.sounds[id];
                let asset = media
                    .import(sound.source.clone(), None)
                    .map_err(|e| format!("Source {id}: {e}"))?;
                let name = asset["name"].as_str().ok_or("Missing asset name")?;
                let label = std::path::Path::new(name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(name);
                let track = song.tracks[slot].id.clone();
                crate::edit_history::ArrangementEdit::apply_metadata(
                    &mut song, "track", &track, label,
                )?;
                let (rms, peak) = media.source_levels(name)?;
                let target = score
                    .targets_db
                    .as_ref()
                    .map(|v| v[slot])
                    .unwrap_or_else(|| match sound.category.to_lowercase().as_str() {
                        "drums"
                            if label.to_lowercase().contains("beat")
                                || label.to_lowercase().contains("kick") =>
                        {
                            -17.
                        }
                        "drums" | "percussion" => -26.,
                        "bass" => -20.,
                        "texture/atmosphere" | "fx" => -28.,
                        _ => -24.,
                    });
                let gain = (target - 20. * rms.log10())
                    .min(20. * (0.85 / peak).log10())
                    .clamp(-96., 12.) as f32;
                let seconds = media
                    .source_seconds(name)
                    .filter(|s| s.is_finite() && *s > 0.)
                    .ok_or("Invalid source duration")?;
                for window in &windows {
                    if !window.slots.contains(&slot) {
                        continue;
                    }
                    let mut place = |start: f64, len: f64, delta: f32| -> Result<(), String> {
                        if regions >= 16384 {
                            return Err("Maximum 16384 regions".into());
                        }
                        if stop.load(Ordering::Relaxed) {
                            return Err("Cancelled".into());
                        }
                        let mut scratch_duration = duration;
                        media.place(
                            &mut song,
                            &mut scratch_duration,
                            &track,
                            asset["asset_id"].as_str().ok_or("Missing asset")?,
                            &[start],
                            Some(len),
                        )?;
                        let region = song.tracks[slot]
                            .regions
                            .last_mut()
                            .ok_or("Placement failed")?;
                        region.mix.gain_db = (gain + delta).clamp(-96., 24.);
                        region.mix.fade_in = 0.002_f32.min(len as f32 / 2.);
                        region.mix.fade_out = if start + len >= duration - 1e-8 {
                            1.5
                        } else {
                            0.006_f32
                        }
                        .min(len as f32 / 2.);
                        regions += 1;
                        Ok(())
                    };
                    if let Some(hits) = &window.triggers {
                        for hit in hits {
                            place(hit.start, seconds.min(hit.max_seconds), hit.gain_db)?;
                            pattern_regions += 1;
                        }
                        continue;
                    }
                    let repeat = window.repeat.unwrap_or(sound.loop_beats.is_some());
                    // Use exact grid periods for tempo-matched loops. Free audio plays at its decoded length.
                    let period = if repeat {
                        sound
                            .loop_beats
                            .map(|beats| beats as f64 * grid.quarter())
                            .unwrap_or(seconds)
                    } else {
                        seconds
                    };
                    let end = window.end.min(duration);
                    for step in 0.. {
                        let start = window.start + step as f64 * period;
                        if start >= end - 1e-9 {
                            break;
                        }
                        place(start, (end - start).min(period), 0.)?;
                        if !repeat {
                            break;
                        }
                    }
                }
                if song.tracks[slot].regions.is_empty() {
                    return Err(format!(
                        "Track slot {slot} produced no hits. Check pattern timing, rests and probability."
                    ));
                }
                song.tracks[slot]
                    .regions
                    .sort_by(|a, b| a.start.total_cmp(&b.start));
            }
            let (min_slots, max_slots) = active_slots(&song, duration);
            let mix = media.measure(&song, duration, None, "analyze_mix", &json!({}), stop)?;
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            Ok(
                json!({"tracks":song.tracks.len(),"distinct_sources":score.tracks.len(),"regions":regions,"pattern_regions":pattern_regions,"sections":song.sections.len(),"duration_seconds":duration,"bpm":bpm,"all_sources_non_silent":true,"active_slots_min":min_slots,"active_slots_max":max_slots,"master":mix}),
            )
        })();
        match build {
            Err(e) => {
                media.restore_imports(mark);
                Err(e)
            }
            Ok(result) => {
                self.affected.extend(
                    song.tracks
                        .iter()
                        .flat_map(|t| t.regions.iter().map(|r| r.id.clone())),
                );
                self.song = song;
                self.duration = duration;
                self.media_edit = true;
                self.metadata_changed = true;
                self.structural_edit = true;
                self.mixer_changed = true;
                Ok(result)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_selection_respects_meter_tempo_and_tonal_key() {
        let f: Find = serde_json::from_value(
            json!({"bpm":120,"loops_only":true,"key":"A minor","genres":["HOUSE"]}),
        )
        .unwrap();
        let mut row = json!({"library":"lib","path":"beat.wav","metadata":{"loop_properties":{"category":"Drums","genre":"House","time_signature":"4/4"}},"measurements":{"duration_seconds":2.}});
        assert_eq!(f.candidate(&row).unwrap().loop_beats, Some(4));
        row["metadata"]["loop_properties"]["category"] = json!("Bass");
        assert!(f.candidate(&row).is_none());
        row["metadata"]["loop_properties"]["key_signature"] = json!("A");
        row["metadata"]["loop_properties"]["key_type"] = json!("minor");
        assert!(f.candidate(&row).is_some());
        row["measurements"]["duration_seconds"] = json!(1.75);
        assert!(f.candidate(&row).is_none());
        row["measurements"]["duration_seconds"] = json!(2.);
        row["metadata"]["loop_properties"]["time_signature"] = json!("3/4");
        assert!(f.candidate(&row).is_none());
        let any: Find = serde_json::from_value(json!({})).unwrap();
        row["measurements"]["duration_seconds"] = json!(0.173);
        row["metadata"]["loop_properties"]["loop_type"] = json!("one shot");
        assert_eq!(any.candidate(&row).unwrap().loop_beats, None);
    }
    #[test]
    fn compact_score_validates_slots_and_trims_last_block() {
        let sounds: Vec<_> = (0..3)
            .map(|i| Sound {
                source: Source {
                    library: "id".into(),
                    path: i.to_string(),
                },
                bpm: Some(if i == 2 { 120. } else { 124. }),
                loop_beats: Some(4),
                seconds: Some(2.),
                category: String::new(),
                genre: String::new(),
                key: String::new(),
            })
            .collect();
        let mut s:Score=serde_json::from_value(json!({"tracks":[0,1],"duration_seconds":360,"blocks":vec![vec![0,1];47],"sections":{"0":"Intro"}})).unwrap();
        let (_, windows) = s.validate(&sounds, Default::default()).unwrap();
        let span = windows[0].end;
        assert!((360. - 46. * span - span / 2.).abs() < 1e-8);
        for invalid in [vec![0, 0], vec![1, 2], vec![0, 3]] {
            s.tracks = invalid;
            assert!(s.validate(&sounds, Default::default()).is_err());
        }
        s.tracks = vec![0, 1];
        s.blocks = vec![Block::Regular(vec![0]); 47];
        assert!(s.validate(&sounds, Default::default()).is_err());
        s.blocks[1] = Block::Regular(vec![1, 1]);
        assert!(s.validate(&sounds, Default::default()).is_err());
        s.blocks[1] = Block::Regular(vec![1]);
        s.blocks.pop();
        assert!(s.validate(&sounds, Default::default()).is_err());
        let mixed:Score=serde_json::from_value(json!({"tracks":[0,1],"duration_seconds":8,"unit":"bars","block_bars":0.5,"numerator":7,"denominator":8,"blocks":[[0],{"start":1.5,"end":2.25,"tracks":[1]},{"start":0.58,"unit":"beats","tracks":[0]},{"start":0.312,"end":0.45,"unit":"seconds","tracks":[1],"repeat":true},[1]]})).unwrap();
        let (grid, w) = mixed.validate(&sounds, Default::default()).unwrap();
        assert_eq!(w[0].end, grid.bar() * 0.5);
        assert_eq!(w[1].start, w[4].start);
        assert_eq!(w[1].end, grid.bar() * 1.25);
        assert_eq!(w[2].start, grid.beat() * 0.58);
        assert_eq!(w[2].end, 8.);
        assert_eq!(w[3].start, 0.312);
        assert_eq!(w[3].repeat, Some(true));

        // At 124 BPM in 7/8 a bar contains seven eighth-note meter beats.
        let patterns: Score = serde_json::from_value(json!({
            "tracks":[0],"duration_seconds":8,"unit":"bars","numerator":7,"denominator":8,
            "blocks":[
                {"start":2,"end":3,"tracks":[0],"pattern_unit":"seconds","repeat_every":1.5,
                 "pattern":[0,{"offset":0.125,"duration":0.25}]},
                {"unit":"seconds","start":1.25,"end":4,"tracks":[0],"pattern_unit":"bars",
                 "repeat_every":0.5,"pattern":[{"offset":0.25,"duration":0.125}]},
                {"unit":"seconds","start":1.25,"end":4,"tracks":[0],"pattern_unit":"beats",
                 "repeat_every":3.5,"pattern":[{"offset":1.75,"duration":0.875}]}
            ]
        }))
        .unwrap();
        let (grid, windows) = patterns.validate(&sounds, Default::default()).unwrap();
        let timed = windows[0].triggers.as_ref().unwrap();
        assert_eq!(timed[0].start, grid.bar());
        assert_eq!(timed[1].start, grid.bar() + 0.125);
        assert_eq!(timed[1].max_seconds, 0.25);
        assert_eq!(timed[2].start, grid.bar() + 1.5);
        let bars = windows[1].triggers.as_ref().unwrap();
        assert_eq!(bars[0].start, 1.25 + grid.bar() * 0.25);
        assert_eq!(bars[0].max_seconds, grid.bar() * 0.125);
        assert_eq!(bars.len(), 3);
        for (a, b) in bars.iter().zip(windows[2].triggers.as_ref().unwrap()) {
            assert!((a.start - b.start).abs() < 1e-12);
            assert!((a.max_seconds - b.max_seconds).abs() < 1e-12);
        }
        for range in [
            json!({"start":0,"unit":"bars","tracks":[0]}),
            json!({"start":1.5,"end":1.25,"tracks":[0]}),
            json!({"start":0,"end":9,"tracks":[0]}),
        ] {
            let bad: Score =
                serde_json::from_value(json!({"tracks":[0],"duration_seconds":8,"blocks":[range]}))
                    .unwrap();
            assert!(bad.validate(&sounds, Default::default()).is_err());
        }
    }
}

#[cfg(test)]
#[test]
fn compact_draft_imports_roll_back_and_commit_as_one_revision() {
    use crate::projects::{Workspace, agent_media::MediaDraft, document};
    use std::sync::{Arc, Mutex};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let pack = root.join("Pack");
    std::fs::create_dir_all(pack.join("Allowed")).unwrap();
    let samples: Vec<_> = (0..88200).map(|i| (i as f32 * 0.06).sin() * 0.25).collect();
    let wav = fframes::encode_wav(&samples, &samples, 44100, false);
    for p in ["Allowed/Beat.wav", "Allowed/Bass.wav", "Excluded.wav"] {
        std::fs::write(pack.join(p), &wav).unwrap();
    }
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    w.open(document::new_project(&root.join("Song")).unwrap())
        .unwrap();
    let lib = w.register_library(&pack).unwrap();
    w.set_pool(
        None,
        Some(vec![Source {
            library: lib.clone(),
            path: "Allowed".into(),
        }]),
    )
    .unwrap();
    let start = std::time::Instant::now();
    while w.library_work_pending() {
        w.finish_scans();
        assert!(start.elapsed().as_secs() < 30);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    w.begin_generation();
    let song = w.song().unwrap().doc.arrangement.clone();
    let shared = Arc::new(Mutex::new(w));
    // Untagged, irregular material can be found without a BPM or a loop classification.
    let mut free = Draft::new(song.clone(), 32., false);
    free.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
    let found = free
        .call("find_compatible_sounds", &json!({"limit":5}))
        .unwrap();
    assert_eq!(found["results"].as_array().unwrap().len(), 2);
    let report = free
        .call(
            "compose_arrangement",
            &json!({
                "duration_seconds":5,"bpm":120,"tracks":[0,1],
                "blocks":[{"start":1.125,"unit":"bars","tracks":[0]},
                          {"start":0.58,"unit":"beats","tracks":[1]},
                          {"start":2.312,"end":4.711,"unit":"seconds","tracks":[0],"repeat":true}]
            }),
        )
        .unwrap();
    assert_eq!(report["regions"], 4);
    assert_eq!(report["active_slots_min"], 0);
    assert_eq!(report["active_slots_max"], 2);
    let lane = &free.song.tracks[0].regions;
    assert_eq!(lane[0].start, 0.25);
    assert_eq!(lane[0].duration, 2.);
    assert_eq!(free.song.tracks[1].regions[0].start, 0.29);
    assert_eq!(lane[1].start, 2.312);
    assert!((lane[2].start + lane[2].duration - 4.711).abs() < 1e-9);
    drop(free);
    let mut draft = Draft::new(song.clone(), 32., true);
    draft.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
    for p in ["Allowed/Beat.wav", "Excluded.wav", "Allowed/Bass.wav"] {
        draft.sounds.push(Sound {
            source: Source {
                library: lib.clone(),
                path: p.into(),
            },
            bpm: Some(120.),
            loop_beats: Some(4),
            seconds: Some(2.),
            category: "Drums".into(),
            key: String::new(),
            genre: String::new(),
        });
    }
    let mut args = json!({"duration_seconds":9,"blocks":[[0],[0,1]],"tracks":[0,1],"sections":{"0":"Intro","1":"Return"}});
    assert!(draft.call("compose_arrangement", &args).is_err());
    draft.plan = false;
    assert!(
        draft
            .call("compose_arrangement", &args)
            .unwrap_err()
            .contains("outside")
    );
    assert_eq!(draft.media.as_ref().unwrap().import_checkpoint(), (0, 0, 0));
    assert_eq!(json!(draft.song), json!(song));
    args["tracks"] = json!([0, 2]);
    // A silent probabilistic lane must release imports and leave the draft retryable.
    let silent = json!({"tracks":[0,2],"duration_seconds":4,"blocks":[[0],
        {"tracks":[1],"start":0,"repeat_every_beats":1,"pattern_beats":[{"beat":0,"probability":0}]}]});
    assert!(
        draft
            .call("compose_arrangement", &silent)
            .unwrap_err()
            .contains("produced no hits")
    );
    assert_eq!(draft.media.as_ref().unwrap().import_checkpoint(), (0, 0, 0));
    assert_eq!(json!(draft.song), json!(song));
    args["blocks"][1] = json!({"unit":"bars","start":5,"tracks":[0,1],"pattern_unit":"seconds","repeat_every":1,"pattern":[0,{"offset":0.29,"duration":0.125,"gain_db":-3}]});
    let r = draft.call("compose_arrangement", &args).unwrap();
    assert_eq!(r["regions"], 8);
    assert_eq!(r["pattern_regions"], 4);
    let hits = &draft.song.tracks[1].regions;
    assert!((hits[1].start - 8.29).abs() < 1e-9);
    assert_eq!(hits[1].duration, 0.125);
    assert!((hits[1].mix.gain_db - hits[0].mix.gain_db + 3.).abs() < 1e-5);
    assert_eq!(draft.song.tracks[0].regions[4].duration, 1.);
    assert_eq!(draft.affected.len(), 8);
    let edited = hits[1].id.clone();
    draft
        .call(
            "set_region_property",
            &json!({"regions":[edited],"property":"pan","value":0.375}),
        )
        .unwrap();
    assert_eq!(draft.song.tracks[1].regions[1].mix.pan, 0.375);
    assert_eq!(draft.song.tracks[1].regions[0].mix.pan, 0.);
    assert!(draft.call("compose_arrangement", &args).is_err());
    let mut w = shared.lock().unwrap();
    draft
        .media
        .as_mut()
        .unwrap()
        .commit(&mut w, &draft.song, draft.duration)
        .unwrap();
    assert_eq!(w.song().unwrap().doc.assets.len(), 2);
    w.replay(false).unwrap();
    assert!(w.song().unwrap().doc.assets.is_empty());
    assert_eq!(w.song().unwrap().doc.arrangement.tracks.len(), 1);
}

#[test]
#[cfg(test)]
fn feature_switches_control_both_schema_and_execution() {
    let mut d = Draft::new(Default::default(), 32., false);
    let tools = d.catalog();
    let has = |name: &str| tools.iter().any(|t| t["name"] == name);
    assert_eq!(has("compose_arrangement"), compact_enabled());
    assert_eq!(has("find_compatible_sounds"), compact_enabled());
    let regions = tools.iter().find(|t| t["name"] == "list_regions").unwrap();
    assert_eq!(
        regions["inputSchema"]["properties"]["requests"].is_object(),
        batching_enabled()
    );
    assert_eq!(
        d.call("list_regions", &json!({"requests":[{}]})).is_ok(),
        batching_enabled()
    );
    assert!(d.call("list_regions", &json!({})).is_ok());
    assert!(has("batch_edit_regions"));
    assert!(
        !Draft::new(Default::default(), 32., true)
            .catalog()
            .iter()
            .any(|t| t["name"] == "compose_arrangement")
    );
}
