//! Draft-local sound handles and compact, editable arrangements.
mod pattern;
mod update;
use super::*;
use crate::projects::library::{SearchPage, Source};
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Sound {
    source: Source,
    preferred_bpm: Option<f64>,
    bpm: Option<f64>,
    loop_beats: Option<usize>,
    seconds: Option<f64>,
    category: String,
    key: String,
    genre: String,
}

pub(super) fn advertise(v: &mut Vec<Value>, read_only: bool, settings: AgentSettings) {
    let id = json!({"type":"integer","minimum":0});
    let ids = json!({"type":"array","items":id,"uniqueItems":true,"maxItems":128});
    let number = json!({"type":"number"});
    let bpm = json!({"type":"number","minimum":1,"maximum":999});
    v.push(json!({
        "name":"find_compatible_sounds",
        "description":format!("Compact approved library search for any audio, including one-shots, vocals, textures and loops. Use pack separately from query. Query matches contiguous text. Batch focused role searches with small limits instead of paging through entire packs. Omit bpm to include untagged or unmetered audio. For whole-bar 4/4 loops use loops_only=true with bpm. With Match loops enabled, set bpm_tolerance (e.g. 8 for ±8 BPM) to include nearby tempos, closest first. Zero or omitted is exact. Optional exact key keeps drums/percussion. Rows [source ID, name, loop quarter notes or null, category, key, genre, duration seconds, source BPM when tolerance > 0, optional analysis]. {SUMMARY_FIELDS} sources maps IDs to pack and citation. Cite selected sounds in plans for reuse via source_ref. Numeric IDs last this turn across searches. Use these IDs in create_arrangement or as source_id in update_arrangement."),
        "inputSchema":{"type":"object","properties":{"pack":{"type":"string","description":"Exact top-level folder path from list_library_folders, including Library suffix. Use alongside a short query like kick."},"library_id":{"type":"string","description":"Exact approved library name or ID. Omit to search the effective pool."},"bpm":bpm,"bpm_tolerance":{"type":"number","minimum":0,"maximum":998},"loops_only":{"type":"boolean"},"key":{"type":"string"},"genres":{"type":"array","items":{"type":"string"}},"query":{"type":"string"},"offset":id,"limit":{"type":"integer","minimum":1,"maximum":200}},"required":[],"additionalProperties":false}
    }));
    if read_only {
        return;
    }
    let unit = json!({"enum":["bars","beats","seconds"]});
    let pattern = pattern::schema(&ids, &unit, settings.variations);
    let range = json!({"type":"object","properties":{"start":number,"end":number,"tracks":ids,"unit":unit,"repeat":{"type":"boolean"}},"required":["start","tracks"],"additionalProperties":false});
    let mut description = String::from(
        "Combine placement methods in blocks. Regular blocks are arrays of active zero-based track slots. Each advances the grid by block_bars (default 4), repeating matched loops and playing other sources once. Time ranges {start,end,tracks,unit,repeat} play once or repeat the whole sample end to end with repeat=true.",
    );
    if settings.patterns {
        description.push_str(" Rhythmic patterns repeat a sequence of hits at offsets you choose, independent of sample length. Use pattern and repeat_every with pattern_unit in bars, beats or seconds. Each hit can have its own fractional offset, duration, gain_db and probability.");
        if settings.variations {
            description.push_str(" Pattern variations replace the sequence every Nth cycle. An empty sequence rests for that cycle. The last matching rule wins.");
        }
    }
    description.push_str(" Ranges can overlap and do not advance the grid. Range start and end use unit (default seconds, overridable per range). Bars start at 1, meter beats and seconds at 0. Fractional times allowed. Omit end for song end. Each entry retriggers. With Match loops enabled, recognized whole loops follow tempo in Stretch mode, including sources found by name. Pattern hits retain their original speed. sections maps zero-based block indices to names. Imports, trims and names. Errors roll back.");
    if settings.balance {
        description.push_str(" Balances levels. Optional targets_db per slot.");
    }
    if settings.mix_check {
        description.push_str(" Measures master.");
    }
    v.push(json!({
        "name":"create_arrangement",
        "description":format!("Build an editable song on a blank single-track draft. tracks lists distinct sounds in mixer order. Prefer {{source_ref,name}} using a planned sample citation or {{source_id,name}} for current searches. Numeric IDs alone default to file names. Set musical names here to avoid separate renames. Use every slot. If all blocks are regular, cover the full duration. Set bpm and meter or inherit project grid and selected loop tempo. Match loops uses Stretch for recognized loops across tempos. {description}"),
        "inputSchema":{"type":"object","properties":{"tracks":ids,"blocks":{"type":"array","items":{"oneOf":[ids,range,pattern]},"minItems":1,"maxItems":1024},"duration_seconds":{"type":"number","exclusiveMinimum":0,"maximum":3600},"block_bars":{"type":"number","exclusiveMinimum":0},"unit":unit,"bpm":bpm,"numerator":{"type":"integer","minimum":1,"maximum":64},"denominator":{"enum":[1,2,4,8,16,32]},"sections":{"type":"object","additionalProperties":{"type":"string"}},"targets_db":{"type":"array","items":{"type":"number","minimum":-60,"maximum":-6}}},"required":["tracks","blocks","duration_seconds"],"additionalProperties":false}
    }));
    let entry = v.last_mut().unwrap();
    let props = &mut entry["inputSchema"]["properties"];
    props["tracks"]["items"] = json!({"oneOf":[id,{"type":"object","additionalProperties":false,"properties":{"name":{"type":"string","minLength":1},"source_id":id,"source_ref":{"type":"string","minLength":1}},"oneOf":[{"required":["source_id"]},{"required":["source_ref"]}]}]});
    if !settings.patterns {
        props["blocks"]["items"]["oneOf"]
            .as_array_mut()
            .unwrap()
            .pop();
    }
    if !settings.balance {
        props.as_object_mut().unwrap().remove("targets_db");
    }
    let update = update::schema(entry, &description);
    v.push(update);
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Find {
    pack: Option<String>,
    library_id: Option<String>,
    #[serde(default)]
    bpm_tolerance: f64,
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
        let source_bpm = if self.bpm_tolerance > 0. {
            Some(row["source_bpm"].as_f64()?)
        } else {
            self.bpm
        };
        let loop_beats = source_bpm.zip(seconds).and_then(|(bpm, secs)| {
            let beats = secs * bpm / 60.;
            let whole = beats.round() as usize;
            (matches!(tag("time_signature"), "" | "4/4")
                && !tag("loop_type").to_lowercase().contains("one")
                && !row["path"].as_str().unwrap_or("").split('/').any(|part| {
                    matches!(
                        part.to_ascii_lowercase()
                            .replace([' ', '-', '_'], "")
                            .as_str(),
                        "oneshot" | "oneshots"
                    )
                })
                && !meta["tag_groups"]["Content Type"]
                    .as_array()
                    .is_some_and(|tags| {
                        tags.iter().filter_map(Value::as_str).any(|t| {
                            t.to_ascii_lowercase()
                                .replace([' ', '-'], "")
                                .starts_with("oneshot")
                        })
                    })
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
            bpm: source_bpm,
            preferred_bpm: self.bpm,
            loop_beats,
            seconds,
            category: category.into(),
            genre: genre.into(),
            key,
        })
    }
}

impl Find {
    fn direct_page(&self) -> bool {
        !self.loops_only && self.key.trim().is_empty() && self.genres.is_empty()
    }
    fn search_spec(&self) -> Result<SearchPage, String> {
        if self
            .pack
            .as_ref()
            .is_some_and(|v| v.trim().is_empty() || v.contains('/') || v == "." || v == "..")
        {
            return Err("Use a top-level pack name from list_library_folders".into());
        }
        let f = self;
        let limit = f.limit.unwrap_or(200);
        if !(1..=200).contains(&limit)
            || f.bpm.is_some_and(|b| !(1.0..=999.).contains(&b))
            || (f.loops_only && f.bpm.is_none())
        {
            return Err("Expected 1–200 results and 1–999 BPM. loops_only requires bpm.".into());
        }
        if !(0.0..=998.).contains(&f.bpm_tolerance) || (f.bpm_tolerance > 0. && f.bpm.is_none()) {
            return Err("Use bpm_tolerance between 0 and 998 with a preferred bpm".into());
        }
        let preferred = f
            .bpm
            .filter(|_| f.bpm_tolerance > 0.)
            .map(|b| (b, f.bpm_tolerance));

        let query = match f.bpm {
            Some(_) if preferred.is_some() => f.query.clone(),
            Some(bpm) => format!("bpm:{bpm} {}", f.query),
            None => f.query.clone(),
        };
        Ok(SearchPage {
            query,
            preferred,
            pack: self.pack.clone(),
            offset: if self.direct_page() { self.offset } else { 0 },
            limit: if self.direct_page() { limit } else { 200 },
        })
    }
}
impl Draft {
    pub(super) fn find_roles(
        &mut self,
        rows: &[Value],
        stop: &AtomicBool,
    ) -> Result<Value, String> {
        let mut results = Vec::new();
        // Bound the number of simultaneous tempo sorts and release the workspace between chunks.
        for chunk in rows.chunks(8) {
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let mut groups = std::collections::BTreeMap::new();
            let mut pages = vec![None; chunk.len()];
            for (i, row) in chunk.iter().enumerate() {
                if let Ok(f) = serde_json::from_value::<Find>(row.clone())
                    && let Ok(spec) = f.search_spec()
                {
                    groups
                        .entry(f.library_id)
                        .or_insert_with(Vec::new)
                        .push((i, spec));
                }
            }
            for (lib, items) in groups {
                let (indices, requests): (Vec<_>, Vec<_>) = items.into_iter().unzip();
                // A malformed filter must not invalidate its siblings. Fall back to isolated calls.
                if let Ok(found) = self.media.as_ref().ok_or("Open a project")?.sound_pages(
                    lib.as_deref(),
                    &requests,
                    stop,
                ) {
                    for (i, page) in indices.into_iter().zip(found) {
                        pages[i] = Some(page)
                    }
                }
            }
            for (row, page) in chunk.iter().zip(pages) {
                if stop.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                results.push(
                    self.find_sounds(row, stop, page)
                        .unwrap_or_else(|error| json!({"error":error})),
                );
            }
        }
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        Ok(json!({"batched":true,"results":results}))
    }
    pub(super) fn find_sounds(
        &mut self,
        a: &Value,
        stop: &AtomicBool,
        mut first: Option<Value>,
    ) -> Result<Value, String> {
        let f: Find = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
        let mut spec = f.search_spec()?;
        let preferred = spec.preferred;
        let limit = f.limit.unwrap_or(200);
        let media = self.media.as_ref().ok_or("Open a project")?;
        let mut results = vec![];
        let mut matched = spec.offset;
        let readers = media.summary_reader();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let page = if let Some(page) = first.take() {
                page
            } else {
                media
                    .sound_pages(f.library_id.as_deref(), std::slice::from_ref(&spec), stop)?
                    .remove(0)
            };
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
                let id = if let Some(i) = self.sounds.iter().position(|s| {
                    s.source == sound.source
                        && s.bpm == sound.bpm
                        && s.preferred_bpm == sound.preferred_bpm
                }) {
                    i
                } else {
                    self.sounds.push(sound);
                    self.sounds.len() - 1
                };
                let s = &self.sounds[id];
                let name = std::path::Path::new(&s.source.path)
                    .file_stem()
                    .and_then(|n| n.to_str());
                let mut candidate = json!([
                    id,
                    name,
                    s.loop_beats,
                    s.category,
                    s.key,
                    s.genre,
                    s.seconds
                ]);
                if preferred.is_some() {
                    candidate.as_array_mut().unwrap().push(json!(s.bpm));
                }
                if let Some(summary) = media.sound_summary(row, &s.source, readers.as_ref()) {
                    candidate.as_array_mut().unwrap().push(summary);
                }
                results.push(candidate);
            }
            spec.offset = spec.offset.saturating_add(rows.len());
            let total = page["total"].as_u64().unwrap_or(0) as usize;
            if f.direct_page() {
                if spec.offset < total {
                    return Ok(json!({"bpm":f.bpm,"results":results,"next_offset":spec.offset}));
                }
                matched = total;
                break;
            }
            if rows.is_empty() || spec.offset >= total {
                break;
            }
        }
        let mut page = json!({"bpm":f.bpm,"results":results,"total":matched});
        if matched == 0 && f.loops_only && f.bpm_tolerance == 0. {
            page["hint"] = json!(
                "No matches with the exact BPM and current filters. Try bpm_tolerance for nearby tempos, or omit bpm and loops_only to include unmetered sounds."
            );
        }
        Ok(page)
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
        if !(1..=128).contains(&self.tracks.len())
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
            if let Some(bpm) = s.preferred_bpm {
                tempo = Some(tempo.map_or(bpm, |old| if old == bpm { bpm } else { grid.bpm }));
            }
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
        Ok((grid, self.windows(grid, false)?))
    }
    fn windows(&self, grid: fframes::MusicalGrid, update: bool) -> Result<Vec<Window<'_>>, String> {
        let count = self.tracks.len();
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
        if !update
            && regular == self.blocks.len()
            && regular as f64 * span + 1e-8 < self.duration_seconds
        {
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
        Ok(windows)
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
    pub(in crate::agent) fn sound_identity(
        &self,
        id: usize,
    ) -> Option<(Source, Option<f64>, Option<f64>)> {
        let s = self.sounds.get(id)?;
        Some((s.source.clone(), s.bpm, s.preferred_bpm))
    }

    fn resolve_selection(&mut self, reference: &str, track: Option<&str>) -> Result<usize, String> {
        let key = reference
            .strip_prefix("{{ref:")
            .and_then(|s| s.strip_suffix("}}"))
            .unwrap_or(reference);
        let (source, selection) = self
            .citations
            .get(key)
            .and_then(|c| Some((c.source.as_ref()?, c.planned.as_ref()?)))
            .ok_or_else(|| format!("Unknown or expired sample reference {key}. Search again."))?;
        let row = self
            .media
            .as_ref()
            .ok_or("Open a project")?
            .planned_sample(source, selection.stamp, track)
            .map_err(|e| format!("{key}: {e}"))?;
        let find = Find {
            bpm: selection.bpm,
            ..Default::default()
        };
        let mut sound = find.candidate(&row).ok_or("Invalid selected sample")?;
        sound.preferred_bpm = selection.preferred_bpm;
        self.sounds.push(sound);
        Ok(self.sounds.len() - 1)
    }

    // Resolve citations only for this operation. Never expose synthetic numeric IDs across calls.
    pub(super) fn compose(
        &mut self,
        a: &Value,
        stop: &AtomicBool,
        updating: bool,
    ) -> Result<Value, String> {
        let mark = self.sounds.len();
        let result = self.compose_selected(a, stop, updating);
        self.sounds.truncate(mark);
        result
    }
    fn compose_selected(
        &mut self,
        a: &Value,
        stop: &AtomicBool,
        updating: bool,
    ) -> Result<Value, String> {
        if !self.settings.balance && a.get("targets_db").is_some() {
            return Err("Level balancing is disabled".into());
        }
        if let Some(blocks) = a["blocks"].as_array() {
            for block in blocks {
                if !self.settings.patterns
                    && [
                        "pattern",
                        "pattern_beats",
                        "pattern_unit",
                        "repeat_every",
                        "repeat_every_beats",
                        "seed",
                    ]
                    .iter()
                    .any(|k| block.get(*k).is_some())
                {
                    return Err("Patterns are disabled".into());
                }
                if !self.settings.variations && block.get("variations").is_some() {
                    return Err("Pattern variations are disabled".into());
                }
            }
        }
        let original_ids = self.sounds.len();
        let mut input = a.clone();
        let mut names = Vec::new();
        if let Some(tracks) = input.get_mut("tracks").and_then(Value::as_array_mut) {
            if tracks.len() > 128 {
                return Err("Expected at most 128 slots".into());
            }
            for slot in tracks {
                if stop.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                if let Some(obj) = slot.as_object_mut() {
                    if let Some(reference) = obj.remove("source_ref") {
                        if obj.contains_key("source_id") || obj.contains_key("asset_id") {
                            return Err("Specify exactly one source per slot".into());
                        }
                        let id = self.resolve_selection(
                            reference.as_str().ok_or("Invalid source_ref")?,
                            obj.get("track_id").and_then(Value::as_str),
                        )?;
                        obj.insert("source_id".into(), json!(id));
                    } else if obj
                        .get("source_id")
                        .and_then(Value::as_u64)
                        .is_some_and(|id| id >= original_ids as u64)
                    {
                        return Err(
                            "Use source IDs from find_compatible_sounds in this turn".into()
                        );
                    }
                    if !updating {
                        let id = obj
                            .remove("source_id")
                            .ok_or("Expected source_id or source_ref")?;
                        let name = obj
                            .remove("name")
                            .map(serde_json::from_value::<String>)
                            .transpose()
                            .map_err(|e| e.to_string())?;
                        if !obj.is_empty() {
                            return Err("Unexpected Create track field".into());
                        }
                        names.push(name);
                        *slot = id;
                    }
                } else if !updating {
                    if slot.as_u64().is_some_and(|id| id >= original_ids as u64) {
                        return Err(
                            "Use source IDs from find_compatible_sounds in this turn".into()
                        );
                    }
                    names.push(None);
                }
            }
        }
        let a = &input;
        let mut song = self.song.clone();
        let mut affected = BTreeSet::new();
        let (score, slots) = if updating {
            update::prepare(a, &self.song, &mut song, self.duration, &mut affected, stop)?
        } else {
            if song.tracks.len() != 1
                || !song.tracks[0].regions.is_empty()
                || !song.sections.is_empty()
                || song.tracks[0].state.locked
                || song.tracks[0].state.muted
                || song.tracks[0].state.solo
            {
                return Err("Requires one empty unlocked, unmuted, unsoloed track and no sections. Use update_arrangement or detailed tools for an existing song.".into());
            }
            let score: Score = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
            let slots = score
                .tracks
                .iter()
                .enumerate()
                .map(|(lane, &id)| update::Slot {
                    lane,
                    source: update::Input::Library(id),
                    rename: true,
                })
                .collect::<Vec<_>>();
            (score, slots)
        };
        let current = song.music.unwrap_or_default();
        let (grid, windows) = if updating {
            current.validate()?;
            (current, score.windows(current, true)?)
        } else {
            let validated = score.validate(&self.sounds, current)?;
            song = song.retime(validated.0, self.duration, false)?.0;
            if self.settings.balance {
                song.master_gain_db = Some(-3.);
            }
            if slots.len() > 1 {
                crate::projects::append_audio_tracks(&mut song, slots.len() - 1, None)?;
            }
            validated
        };
        let bpm = grid.bpm;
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
            let phrase_regions = affected.len();
            let mut regions = phrase_regions;
            let mut distinct = BTreeSet::new();
            let mut pattern_regions = 0;
            for (slot, target_slot) in slots.iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let lane = target_slot.lane;
                let track = song.tracks[lane].id.clone();
                let (asset_id, name, category, loop_beats) = match &target_slot.source {
                    update::Input::Library(id) => {
                        let sound = self
                            .sounds
                            .get(*id)
                            .ok_or("Use source IDs from find_compatible_sounds in this turn")?;
                        if sound.loop_beats.is_some()
                            && !song.timing.auto_match
                            && sound.bpm.is_some_and(|b| b != bpm)
                        {
                            return Err(
                                "Enable Match loops to use loops at a different tempo.".into()
                            );
                        }
                        let scope =
                            (updating && lane < self.song.tracks.len()).then_some(track.as_str());
                        let asset = media
                            .import(sound.source.clone(), scope)
                            .map_err(|e| format!("Source {id}: {e}"))?;
                        (
                            asset["asset_id"]
                                .as_str()
                                .ok_or("Missing asset")?
                                .to_owned(),
                            asset["name"]
                                .as_str()
                                .ok_or("Missing asset name")?
                                .to_owned(),
                            sound.category.as_str(),
                            sound.loop_beats,
                        )
                    }
                    update::Input::Asset(id) => {
                        let name = media
                            .asset_names()
                            .get(id.as_str())
                            .ok_or("Unknown project asset ID")?
                            .to_string();
                        (id.clone(), name, "", None)
                    }
                };
                distinct.insert(asset_id.clone());
                let name = name.as_str();
                let label = std::path::Path::new(name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(name);
                if target_slot.rename {
                    crate::edit_history::ArrangementEdit::apply_metadata(
                        &mut song,
                        "track",
                        &track,
                        names.get(slot).and_then(|n| n.as_deref()).unwrap_or(label),
                    )?;
                }
                let before = song.tracks[lane].regions.len();
                let (rms, peak) = media.source_levels(name)?;
                let target = score
                    .targets_db
                    .as_ref()
                    .map(|v| v[slot])
                    .unwrap_or_else(|| match category.to_lowercase().as_str() {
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
                let gain = if !self.settings.balance {
                    0.
                } else {
                    (target - 20. * rms.log10())
                        .min(20. * (0.85 / peak).log10())
                        .clamp(-96., 12.) as f32
                };
                let seconds = media
                    .source_seconds(name)
                    .filter(|s| s.is_finite() && *s > 0.)
                    .ok_or("Invalid source duration")?;
                let recognized_bpm = song
                    .timing
                    .auto_match
                    .then(|| media.loop_bpm(&asset_id, seconds))
                    .flatten();
                let loop_beats = loop_beats
                    .or_else(|| recognized_bpm.map(|bpm| (seconds * bpm / 60.).round() as usize));
                for window in &windows {
                    if !window.slots.contains(&slot) {
                        continue;
                    }
                    let match_loop =
                        song.timing.auto_match && window.triggers.is_none() && loop_beats.is_some();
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
                            &asset_id,
                            &[start],
                            Some(len),
                        )?;
                        let region = song.tracks[lane]
                            .regions
                            .last_mut()
                            .ok_or("Placement failed")?;
                        if match_loop && let Some(beats) = loop_beats {
                            let q = beats as f64;
                            let span = seconds * len / (q * grid.quarter());
                            region.mix.timing.source_bpm =
                                Some(recognized_bpm.unwrap_or(60. * q / seconds));
                            region.set_stretch(true);
                            region.mix.timing.source_seconds = Some(span);
                            region.mix.timing.fit_quarters = Some(len / grid.quarter());
                            region.follow(true, Some(grid))?;
                        }
                        region.mix.gain_db = (gain + delta).clamp(-96., 24.);
                        region.mix.fade_in = 0.002_f32.min(len as f32 / 2.);
                        region.mix.fade_out = if start + len >= duration - 1e-8 {
                            1.5
                        } else {
                            0.006_f32
                        }
                        .min(len as f32 / 2.);
                        affected.insert(region.id.clone());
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
                    let repeat = window.repeat.unwrap_or(loop_beats.is_some());
                    // Use exact grid periods for tempo-matched loops. Free audio plays at its decoded length.
                    let period = if repeat || match_loop {
                        loop_beats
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
                if song.tracks[lane].regions.len() == before {
                    return Err(format!(
                        "Track slot {slot} produced no hits. Check pattern timing, rests and probability."
                    ));
                }
            }
            for lane in &mut song.tracks {
                if !updating || lane.regions.iter().any(|r| affected.contains(&r.id)) {
                    lane.regions.sort_by(|a, b| a.start.total_cmp(&b.start));
                }
            }
            let (min_slots, max_slots) = active_slots(&song, duration);
            let mix = if self.settings.mix_check {
                Some(media.measure(&song, duration, None, "analyze_mix", &json!({}), stop)?)
            } else {
                None
            };
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let mut result = json!({"tracks":song.tracks.len(),"regions":regions,"pattern_regions":pattern_regions,"sections":song.sections.len(),"duration_seconds":duration,"bpm":bpm,"active_slots_min":min_slots,"active_slots_max":max_slots,"master":mix});
            if updating {
                result["phrase_regions"] = json!(phrase_regions);
                result["placement_sources"] = json!(distinct.len());
                result["track_ids"] = json!(
                    slots
                        .iter()
                        .map(|slot| &song.tracks[slot.lane].id)
                        .collect::<Vec<_>>()
                );
            } else {
                result["distinct_sources"] = json!(distinct.len());
                result["all_sources_non_silent"] = json!(true);
            }
            Ok(result)
        })();
        match build {
            Err(e) => {
                media.restore_imports(mark);
                Err(e)
            }
            Ok(result) => {
                self.affected.extend(affected);
                self.song = song;
                self.duration = duration;
                self.media_edit = true;
                self.metadata_changed = true;
                self.structural_edit = true;
                self.mixer_changed |= !updating && self.settings.balance;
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
                preferred_bpm: Some(if i == 2 { 120. } else { 124. }),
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
fn name_only_loop_placement_follows_grid_but_one_shots_do_not() {
    use crate::projects::{Workspace, agent_media::MediaDraft, document};
    use std::sync::{Arc, Mutex};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let pack = root.join("Pack");
    let bar = 240.0_f64 / 174.;
    let frames = (bar * 44100.).round() as usize;
    let samples: Vec<_> = (0..frames)
        .map(|i| (i as f32 * 0.05).sin() * 0.25)
        .collect();
    let wav = fframes::encode_wav(&samples, &samples, 44100, false);
    for sub in ["Loops", "One Shots"] {
        std::fs::create_dir_all(pack.join(sub)).unwrap();
        std::fs::write(pack.join(sub).join(format!("Kit[174] {sub}.wav")), &wav).unwrap();
    }
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    w.open(document::new_project(&root.join("Song")).unwrap())
        .unwrap();
    let lib = w.register_library(&pack).unwrap();
    w.set_pool(
        None,
        Some(vec![Source {
            library: lib,
            path: String::new(),
        }]),
    )
    .unwrap();
    let start = std::time::Instant::now();
    while w.library_work_pending() {
        w.finish_scans();
        assert!(start.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    w.begin_generation();
    let song = w.song().unwrap().doc.arrangement.clone();
    let shared = Arc::new(Mutex::new(w));
    for enabled in [false, true] {
        let mut d = Draft::new(song.clone(), 32., false);
        d.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
        d.song.timing.auto_match = enabled;
        d.settings.mix_check = false;
        d.settings.balance = false;
        let found = d
            .call("find_compatible_sounds", &json!({"query":"Kit"}))
            .unwrap();
        let rows = found["results"].as_array().unwrap();
        let id = |suffix: &str| {
            rows.iter()
                .find(|r| r[1].as_str().unwrap().ends_with(suffix))
                .unwrap()[0]
                .as_u64()
                .unwrap()
        };
        d.call("create_arrangement",&json!({"bpm":174,"duration_seconds":4.*bar,"tracks":[id("Loops"),id("One Shots")],"blocks":[{"start":0,"end":bar*4.,"unit":"seconds","tracks":[0,1],"repeat":false}]})).unwrap();
        let mut grid = d.song.music.unwrap();
        grid.bpm = 180.;
        let (faster, _) = d.song.retime(grid, d.duration, true).unwrap();
        for (i, track) in d.song.tracks.iter().enumerate() {
            let r = &track.regions[0];
            assert_eq!(r.mix.timing.follow_tempo, enabled && i == 0);
            assert_eq!(r.mix.timing.pitch_cents.is_some(), enabled && i == 0);
            assert!((r.mix.rate - 1.).abs() < 0.0001);
            let after = &faster.tracks[i].regions[0];
            if enabled && i == 0 {
                assert_eq!(r.mix.timing.source_bpm, Some(174.));
                assert!((after.mix.rate - 180. / 174.).abs() < 0.0001);
                assert!((after.duration - 240. / 180.).abs() < 1e-8);
            } else {
                assert_eq!(after.duration, r.duration);
                assert_eq!(after.mix.rate, r.mix.rate);
            }
        }
    }
}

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
    let csv = root.join("tempos.csv");
    std::fs::write(
        &csv,
        "path,bpm\nAllowed/Bass.wav,125\nAllowed/Beat.wav,120\nExcluded.wav,121\n",
    )
    .unwrap();
    let preview = w
        .preview_metadata_source(&lib, "csv", Some(&csv), "path")
        .unwrap();
    w.attach_metadata_source(&lib, preview["preview_id"].as_str().unwrap())
        .unwrap();
    w.begin_generation();
    let song = w.song().unwrap().doc.arrangement.clone();
    let shared = Arc::new(Mutex::new(w));
    for plan in [true, false] {
        let mut d = Draft::new(song.clone(), 32., plan);
        d.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
        let find = "find_compatible_sounds";
        assert!(d.call(find, &json!({"bpm_tolerance":4})).is_err());
        assert!(
            d.call(find, &json!({"bpm":121,"bpm_tolerance":-1}))
                .is_err()
        );
        let exact = d.call(find, &json!({"bpm":121})).unwrap();
        assert_eq!(exact["total"], 0);
        let mut args = json!({"bpm":121,"bpm_tolerance":4,"limit":1});
        let first = d.call(find, &args).unwrap();
        assert_eq!(first["results"][0][1], "Beat");
        assert_eq!(first["results"][0][7], 120.);
        assert_eq!(first["next_offset"], 1);
        args["offset"] = json!(1);
        let second = d.call(find, &args).unwrap();
        assert_eq!(second["results"][0][7], 125.);
        assert_eq!(second["total"], 2);
        let loops = d
            .call(
                find,
                &json!({"bpm":121,"bpm_tolerance":4,"loops_only":true}),
            )
            .unwrap();
        assert_eq!(loops["total"], 1);
        assert_eq!(loops["results"][0][0], first["results"][0][0]);
        assert_eq!(loops["results"][0][2], 4);
        if !plan {
            d.song.timing.auto_match = true;
            d.settings.balance = false;
            d.settings.mix_check = false;
            d.call(
                "create_arrangement",
                &json!({"duration_seconds":240./121.,"tracks":[0],"blocks":[[0]]}),
            )
            .unwrap();
            assert_eq!(d.song.music.unwrap().bpm, 121.);
            let r = &d.song.tracks[0].regions[0];
            assert_eq!(r.mix.timing.source_bpm, Some(120.));
            assert!((r.duration - 240. / 121.).abs() < 1e-8);
        }
    }
    // A search without BPM also includes irregular material.
    let mut free = Draft::new(song.clone(), 32., false);
    free.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
    let found = free
        .call("find_compatible_sounds", &json!({"limit":5}))
        .unwrap();
    assert_eq!(found["results"].as_array().unwrap().len(), 2);
    free.settings.balance = false;
    free.settings.mix_check = false;
    let report = free
        .call(
            "create_arrangement",
            &json!({
                "duration_seconds":5,"bpm":120,"tracks":[0,1],
                "blocks":[{"start":1.125,"unit":"bars","tracks":[0]},
                          {"start":0.58,"unit":"beats","tracks":[1]},
                          {"start":2.312,"end":4.711,"unit":"seconds","tracks":[0],"repeat":true}]
            }),
        )
        .unwrap();
    assert!(report["master"].is_null());
    assert_eq!(free.song.master_gain_db, song.master_gain_db);
    assert_eq!(free.song.tracks[0].regions[0].mix.gain_db, 0.);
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
            preferred_bpm: Some(120.),
            bpm: Some(120.),
            loop_beats: Some(4),
            seconds: Some(2.),
            category: "Drums".into(),
            key: String::new(),
            genre: String::new(),
        });
    }
    let mut args = json!({"duration_seconds":9,"blocks":[[0],[0,1]],"tracks":[0,1],"sections":{"0":"Intro","1":"Return"}});
    assert!(draft.call("create_arrangement", &args).is_err());
    draft.plan = false;
    assert!(
        draft
            .call("create_arrangement", &args)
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
            .call("create_arrangement", &silent)
            .unwrap_err()
            .contains("produced no hits")
    );
    assert_eq!(draft.media.as_ref().unwrap().import_checkpoint(), (0, 0, 0));
    assert_eq!(json!(draft.song), json!(song));
    args["blocks"][1] = json!({"unit":"bars","start":5,"tracks":[0,1],"pattern_unit":"seconds","repeat_every":1,"pattern":[0,{"offset":0.29,"duration":0.125,"gain_db":-3}]});
    let r = draft.call("create_arrangement", &args).unwrap();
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
    assert!(draft.call("create_arrangement", &args).is_err());
    // Exercise the update against a previously composed draft, including staged assets.
    let old = draft.song.clone();
    let old_affected = std::mem::take(&mut draft.affected);
    let lane = &old.tracks[0];
    let first = &lane.regions[0];
    let asset = draft
        .media
        .as_ref()
        .unwrap()
        .asset_names()
        .into_iter()
        .find(|(_, name)| *name == first.sample)
        .unwrap()
        .0
        .to_owned();
    let checkpoint = draft.media.as_ref().unwrap().import_checkpoint();
    let update = json!({"duration_seconds":20,"tracks":[
        {"asset_id":asset,"track_id":lane.id},{"source_id":2,"name":"New layer"}],
        "blocks":[{"start":10.125,"end":11.125,"tracks":[0,1],"pattern_unit":"seconds","pattern":[0,0.25],"repeat_every":0.5}],
        "phrases":[{"region_ids":[edited],"move_to":13.5,"copy_to":[15.25]},
                   {"start":0.125,"end":0.625,"copy_to":[17.5]}]});
    draft.plan = true;
    assert!(draft.call("update_arrangement", &update).is_err());
    draft.plan = false;
    draft.song.tracks[0].state.locked = true;
    assert!(draft.call("update_arrangement", &update).is_err());
    draft.song = old.clone();
    for bad in [
        json!({"phrases":[{"start":0.1,"end":1,"move_to":4}]}),
        json!({"phrases":[{"region_ids":[edited],"copy_to":[10]}]}),
        json!({"duration_seconds":5,"tracks":[{"asset_id":asset}],"blocks":[[0]]}),
        json!({"tracks":[{"source_id":0},{"source_id":1}],"blocks":[[0,1]]}),
        json!({"tracks":[{"source_id":0}],"blocks":[{"start":1,"tracks":[0],"pattern":[{"offset":0,"probability":0}],"repeat_every":1}]}),
        json!({"bpm":125,"phrases":[{"region_ids":[edited],"copy_to":[1]}]}),
    ] {
        assert!(draft.call("update_arrangement", &bad).is_err());
        assert_eq!(json!(draft.song), json!(old));
        assert_eq!(draft.duration, 9.);
        assert!(draft.affected.is_empty());
        assert_eq!(
            draft.media.as_ref().unwrap().import_checkpoint(),
            checkpoint
        );
    }
    let result = draft.call("update_arrangement", &update).unwrap();
    assert_eq!(result["pattern_regions"], 8);
    assert_eq!(draft.song.tracks.len(), 3);
    assert_eq!(draft.song.tracks[2].name, "New layer");
    assert_eq!(draft.song.tracks[0].name, lane.name);
    assert_eq!(draft.song.master_gain_db, old.master_gain_db);
    assert_eq!(json!(draft.song.sections), json!(old.sections));
    assert_eq!(json!(draft.song.tracks[0].regions[0]), json!(first));
    let moved = draft.song.tracks[1]
        .regions
        .iter()
        .find(|r| r.id == edited)
        .unwrap();
    assert_eq!(moved.start, 13.5);
    let copied = draft.song.tracks[1]
        .regions
        .iter()
        .find(|r| r.start == 15.25)
        .unwrap();
    assert_ne!(copied.id, moved.id);
    assert_eq!(copied.mix.pan, 0.375);
    assert_eq!(
        draft.song.tracks[0].regions.last().unwrap().mix.offset,
        0.125
    );
    assert_eq!(
        draft
            .affected
            .intersection(&old_affected)
            .collect::<Vec<_>>(),
        vec![&edited]
    );
    draft.affected.extend(old_affected);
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
    assert_eq!(has("create_arrangement"), d.settings.composition);
    assert_eq!(has("update_arrangement"), d.settings.composition);
    assert_eq!(has("find_compatible_sounds"), d.settings.composition);
    let regions = tools.iter().find(|t| t["name"] == "list_regions").unwrap();
    assert_eq!(
        regions["inputSchema"]["properties"]["requests"].is_object(),
        d.settings.batching
    );
    assert_eq!(
        d.call("list_regions", &json!({"requests":[{}]})).is_ok(),
        d.settings.batching
    );
    assert!(d.call("list_regions", &json!({})).is_ok());
    assert!(has("batch_edit_regions"));
    assert!(
        !Draft::new(Default::default(), 32., true)
            .catalog()
            .iter()
            .any(|t| t["name"] == "create_arrangement" || t["name"] == "update_arrangement")
    );
}
#[cfg(test)]
#[test]
fn pack_pages_and_planned_tracks_survive_a_new_draft() {
    use crate::projects::{Workspace, agent_media::MediaDraft, document};
    use std::sync::{Arc, Mutex};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let pack = root.join("Packs");
    let samples: Vec<_> = (0..4410).map(|i| (i as f32 * 0.06).sin() * 0.25).collect();
    let wav = fframes::encode_wav(&samples, &samples, 44100, false);
    for i in 0..108 {
        let sub = pack.join(format!("Pack{i:03}/Drums"));
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("Kick.wav"), &wav).unwrap();
    }
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    w.open(document::new_project(&root.join("Song")).unwrap())
        .unwrap();
    let library = w.register_library(&pack).unwrap();
    w.set_pool(
        None,
        Some(vec![Source {
            library: library.clone(),
            path: String::new(),
        }]),
    )
    .unwrap();
    let start = std::time::Instant::now();
    while w.library_work_pending() {
        w.finish_scans();
        assert!(start.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    w.begin_generation();
    let song = w.song().unwrap().doc.arrangement.clone();
    let shared = Arc::new(Mutex::new(w));
    let mut plan = Draft::new(song.clone(), 32., true);
    plan.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
    let folders = "list_library_folders";
    let page = plan
        .call(folders, &json!({"query":"Packs/","limit":100}))
        .unwrap();
    assert_eq!(page["total"], 108);
    assert_eq!(page["next_offset"], 100);
    let tail = plan
        .call(folders, &json!({"query":"Packs/","offset":100}))
        .unwrap();
    assert_eq!(tail["results"].as_array().unwrap().len(), 8);
    assert_eq!(tail["results"][7]["path"], "Pack107");
    assert_eq!(tail["results"][7]["eligible_samples"], 1);
    assert!(tail["next_offset"].is_null());
    let find = "find_compatible_sounds";
    let requests = json!({"requests":[{"query":"Kick","limit":47},{"query":"Pack107"},{"loops_only":true},{"query":"Kick","offset":47,"limit":1}]});
    plan.settings.batching = false;
    assert!(plan.call(find, &requests).is_err());
    plan.settings.batching = true;
    let mut batch = plan.call(find, &requests).unwrap();
    for i in [0, 1, 3] {
        assert_eq!(
            batch["results"][i],
            plan.call(find, &requests["requests"][i]).unwrap()
        );
    }
    assert!(batch["results"][2]["error"].is_string());
    let scoped=plan.call(find,&json!({"requests":[{"pack":"Pack107","query":"Kick"},{"pack":"Pack000","query":"Kick"},{"query":"Kick","offset":200}]})).unwrap();
    assert_eq!(scoped["results"][0], batch["results"][1]);
    assert_eq!(scoped["results"][1]["results"][0][0], 0);
    assert_eq!(scoped["results"][2]["total"], 108);
    assert_eq!(scoped["results"][2]["results"], json!([]));
    plan.cite_result(find, &mut batch);
    let first = &batch["results"][0];
    assert_eq!(first["sources"]["0"]["pack"], "Pack000");
    let mut tracks:Vec<_>=(0..47).map(|i|json!({"source_ref":first["sources"][i.to_string()]["citation"],"name":format!("Role {i}")})).collect();
    let mut search = plan
        .call("search_library_samples", &json!({"query":"Pack107"}))
        .unwrap();
    plan.cite_result("search_library_samples", &mut search);
    let last = &search["results"][0]["citation"];
    tracks.push(json!({"source_ref":last,"name":"Last"}));
    let mut edit = Draft::new(song.clone(), 32., false);
    edit.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
    edit.citations = serde_json::from_value(json!(plan.citations)).unwrap();
    edit.settings.balance = false;
    edit.settings.mix_check = false;
    let args =
        json!({"duration_seconds":8,"tracks":tracks,"blocks":[(0..48).collect::<Vec<_>>() ]});
    edit.call("create_arrangement", &args).unwrap();
    assert!(edit.sounds.is_empty());
    assert_eq!(edit.song.tracks.len(), 48);
    assert_eq!(edit.song.tracks[0].name, "Role 0");
    assert_eq!(edit.song.tracks[47].name, "Last");
    let old = edit.song.clone();
    let id = &old.tracks[0].id;
    let mut update = json!({"tracks":[{"source_ref":last,"track_id":id,"name":"Wrong"},{"source_ref":last,"name":"Extra"}],"blocks":[{"start":2,"tracks":[0,1]}],"phrases":[{"region_ids":[old.tracks[0].regions[0].id],"copy_to":[4]}]});
    assert!(
        edit.call("update_arrangement", &update)
            .unwrap_err()
            .contains("rename_track")
    );
    assert_eq!(json!(edit.song), json!(old));
    update["tracks"][0].as_object_mut().unwrap().remove("name");
    edit.call("update_arrangement", &update).unwrap();
    assert_eq!(edit.song.tracks[0].name, "Role 0");
    assert_eq!(edit.song.tracks[0].regions.len(), 3);
    assert_eq!(edit.song.tracks[48].name, "Extra");
    assert_eq!(json!(old.tracks[0].state), json!(edit.song.tracks[0].state));
    let before = json!(edit.song);
    let path = pack.join("Pack107/Drums/Kick.wav");
    std::fs::write(&path, b"changed").unwrap();
    assert!(
        edit.call("update_arrangement", &update)
            .unwrap_err()
            .contains("changed")
    );
    std::fs::remove_file(path).unwrap();
    assert!(
        edit.call("update_arrangement", &update)
            .unwrap_err()
            .contains("missing")
    );
    assert_eq!(before, json!(edit.song));
    shared
        .lock()
        .unwrap()
        .set_pool(
            None,
            Some(vec![Source {
                library,
                path: "Pack003".into(),
            }]),
        )
        .unwrap();
    let mut revoked = Draft::new(song, 32., false);
    revoked.media = Some(MediaDraft::new(shared, vec![]).unwrap());
    revoked.citations = edit.citations;
    assert!(
        revoked
            .call("create_arrangement", &args)
            .unwrap_err()
            .contains("outside")
    );
}
