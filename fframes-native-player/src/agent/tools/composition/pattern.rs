//! Relative triggers expand once per draft so playback and redo are deterministic.
use super::{Deserialize, Unit, Value, json};
use fframes::MusicalGrid;

pub(super) fn schema(ids: &Value, unit: &Value, variations: bool) -> Value {
    // Both forms are strict so that a beat field can never be read as seconds.
    let form = |beats: bool| {
        let (pattern, period, offset, duration) = if beats {
            (
                "pattern_beats",
                "repeat_every_beats",
                "beat",
                "duration_beats",
            )
        } else {
            ("pattern", "repeat_every", "offset", "duration")
        };
        let hit = json!({"oneOf":[{"type":"number","minimum":0},{"type":"object",
            "properties":{(offset):{"type":"number","minimum":0},
            "gain_db":{"type":"number","minimum":-96,"maximum":24,"description":"Relative to the source gain."},
            "probability":{"type":"number","minimum":0,"maximum":1},
            (duration):{"type":"number","exclusiveMinimum":0}},
            "required":[offset],"additionalProperties":false}]});
        let hits = json!({"type":"array","items":hit,"maxItems":1024});
        let mut spec = json!({"type":"object",
            "properties":{"start":{"type":"number"},"end":{"type":"number"},"unit":unit,"tracks":ids,
                (pattern):hits,(period):{"type":"number","exclusiveMinimum":0},
                "seed":{"type":"integer","minimum":0,"maximum":u32::MAX},
                "variations":{"type":"array","maxItems":64,"items":{"type":"object","properties":{"every":{"type":"integer","minimum":1},(pattern):hits},"required":["every",pattern],"additionalProperties":false}}},
            "required":["tracks","start",pattern,period],"additionalProperties":false});
        if !variations {
            spec["properties"]
                .as_object_mut()
                .unwrap()
                .remove("variations");
        }
        if !beats {
            spec["properties"]["pattern_unit"] = unit.clone();
            spec["required"]
                .as_array_mut()
                .unwrap()
                .push(json!("pattern_unit"));
        }
        spec
    };
    json!({"description":r#"Rhythmic patterns retrigger each selected source at the listed offsets. For example, {"tracks":[0],"start":0,"end":8,"unit":"beats","pattern_unit":"beats","repeat_every":4,"pattern":[0,1.5,{"offset":3,"gain_db":-3}]} places hits at beats 0, 1.5, 3, 4, 5.5 and 7. The last hit of each cycle is 3 dB quieter. unit controls the range. pattern_unit independently controls the period, offsets and hit durations. Offsets start at 0 each cycle, even in bars, and must be below repeat_every. The pattern_beats form always uses meter beats. Hits stop by source or range end. Probability resolves once during placement."#,
        "oneOf":[form(false),form(true)]})
}

#[derive(Deserialize, Clone)]
pub(super) struct Pattern {
    pub start: f64,
    pub end: Option<f64>,
    pub unit: Option<Unit>,
    pub tracks: Vec<usize>,
    #[serde(default)]
    seed: u32,
    #[serde(flatten)]
    timing: Timing,
}

// Keep the beat-specific input unambiguous, including inside variations.
// The flattened enum rejects unknown fields in either representation.
#[derive(Deserialize, Clone)]
#[serde(untagged, deny_unknown_fields)]
enum Timing {
    Explicit {
        pattern_unit: Unit,
        repeat_every: f64,
        pattern: Vec<Hit<Detail>>,
        #[serde(default)]
        variations: Vec<Variation>,
    },
    Beats {
        repeat_every_beats: f64,
        pattern_beats: Vec<Hit<BeatDetail>>,
        #[serde(default)]
        variations: Vec<BeatVariation>,
    },
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Variation {
    every: usize,
    pattern: Vec<Hit<Detail>>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct BeatVariation {
    every: usize,
    pattern_beats: Vec<Hit<BeatDetail>>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(untagged)]
enum Hit<T> {
    Offset(f64),
    Detail(T),
}

#[derive(Deserialize, Clone, Copy, Default)]
#[serde(deny_unknown_fields)]
struct Detail {
    offset: f64,
    #[serde(default)]
    gain_db: f32,
    probability: Option<f64>,
    duration: Option<f64>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct BeatDetail {
    beat: f64,
    #[serde(default)]
    gain_db: f32,
    probability: Option<f64>,
    duration_beats: Option<f64>,
}

impl From<BeatDetail> for Detail {
    fn from(d: BeatDetail) -> Self {
        Self {
            offset: d.beat,
            gain_db: d.gain_db,
            probability: d.probability,
            duration: d.duration_beats,
        }
    }
}

impl<T: Into<Detail>> Hit<T> {
    fn detail(self) -> Detail {
        match self {
            Self::Offset(offset) => Detail {
                offset,
                ..Default::default()
            },
            Self::Detail(d) => d.into(),
        }
    }
}

fn details<T: Copy + Into<Detail>>(hits: &[Hit<T>]) -> Vec<Detail> {
    hits.iter().copied().map(Hit::detail).collect()
}

#[cfg_attr(test, derive(Debug, PartialEq))]
pub(super) struct Trigger {
    pub start: f64,
    pub max_seconds: f64,
    pub gain_db: f32,
}

// SplitMix64, indexed by cycle and hit so skipped notes never shift later decisions.
fn draw(seed: u32, cycle: usize, index: usize) -> f64 {
    let mut z = ((u64::from(seed) << 32) | ((cycle as u64) << 10) | index as u64)
        .wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

impl Pattern {
    pub(super) fn expand(
        &self,
        start: f64,
        end: f64,
        grid: MusicalGrid,
        budget: &mut usize,
        remaining: &mut usize,
    ) -> Result<Vec<Trigger>, String> {
        let (unit, period, hits, variations) = match &self.timing {
            Timing::Explicit {
                pattern_unit,
                repeat_every,
                pattern,
                variations,
            } => (
                *pattern_unit,
                *repeat_every,
                details(pattern),
                variations
                    .iter()
                    .map(|v| (v.every, details(&v.pattern)))
                    .collect::<Vec<_>>(),
            ),
            Timing::Beats {
                repeat_every_beats,
                pattern_beats,
                variations,
            } => (
                Unit::Beats,
                *repeat_every_beats,
                details(pattern_beats),
                variations
                    .iter()
                    .map(|v| (v.every, details(&v.pattern_beats)))
                    .collect(),
            ),
        };
        let scale = unit.seconds_per_unit(grid);
        let cycle_seconds = period * scale;
        if self.tracks.is_empty()
            || !(cycle_seconds > 0. && cycle_seconds.is_finite())
            || variations.len() > 64
            || variations.iter().any(|(every, _)| *every == 0)
        {
            return Err("Specify tracks, a positive repetition interval and up to 64 variations with every >= 1".into());
        }
        for hits in std::iter::once(&hits).chain(variations.iter().map(|(_, hits)| hits)) {
            if hits.len() > 1024 {
                return Err("Maximum 1024 hits per pattern".into());
            }
            for d in hits {
                if !(0.0..period).contains(&d.offset)
                    || !(-96.0..=24.).contains(&d.gain_db)
                    || d.probability.is_some_and(|p| !(0.0..=1.).contains(&p))
                    || d.duration
                        .is_some_and(|n| n <= 0. || !(n * scale).is_finite())
                {
                    return Err(format!(
                        "Offsets must be within [0, {period}) in the pattern unit, gain -96 to +24 dB, probability 0–1 and duration positive"
                    ));
                }
            }
        }
        let cycles = ((end - start) / cycle_seconds).ceil() as usize;
        if cycles > *budget {
            return Err("Too many pattern cycles".into());
        }
        let mut triggers = Vec::new();
        for cycle in 0..cycles {
            let cycle_hits = variations
                .iter()
                .rev()
                .find(|(every, _)| (cycle + 1) % every == 0)
                .map_or(&hits, |(_, hits)| hits);
            *budget = budget
                .checked_sub(cycle_hits.len().max(1))
                .ok_or("Too many pattern events")?;
            for (i, d) in cycle_hits.iter().enumerate() {
                let at = start + (cycle as f64 * period + d.offset) * scale;
                if at >= end - 1e-9
                    || d.probability
                        .is_some_and(|p| draw(self.seed, cycle, i) >= p)
                {
                    continue;
                }
                *remaining = remaining
                    .checked_sub(self.tracks.len())
                    .ok_or("Maximum 16384 regions")?;
                triggers.push(Trigger {
                    start: at,
                    max_seconds: d.duration.map_or(end - at, |n| (n * scale).min(end - at)),
                    gain_db: d.gain_db,
                });
            }
        }
        Ok(triggers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(v: Value, end: f64) -> Result<Vec<Trigger>, String> {
        let p: Pattern = serde_json::from_value(v).unwrap();
        p.expand(0., end, MusicalGrid::default(), &mut 262144, &mut 16384)
    }

    #[test]
    fn units_give_identical_hits_including_variations() {
        let original = run(json!({"start":0,"tracks":[0],"repeat_every_beats":2,
            "pattern_beats":[0,0.58,1,1.58],"seed":17,
            "variations":[{"every":3,"pattern_beats":[{"beat":0.25,"duration_beats":0.5,"gain_db":-2,"probability":0.6}]}]}), 32.).unwrap();
        for (unit, factor) in [("beats", 1.), ("bars", 0.25), ("seconds", 0.5)] {
            let actual = run(json!({"start":0,"tracks":[0],"pattern_unit":unit,"repeat_every":2.*factor,
                "pattern":[0,0.58*factor,factor,1.58*factor],"seed":17,
                "variations":[{"every":3,"pattern":[{"offset":0.25*factor,"duration":0.5*factor,"gain_db":-2,"probability":0.6}]}]}),32.).unwrap();
            assert_eq!(actual, original);
        }
        assert!(original.iter().any(|h| h.gain_db == -2.));
    }

    #[test]
    fn rejects_inconsistent_or_invalid_pattern_fields() {
        let base =
            json!({"tracks":[0],"start":0,"pattern_unit":"bars","pattern":[0],"repeat_every":0.5});
        for patch in [
            json!({"pattern_unit":"ticks"}),
            json!({"repeat_every_beats":2}),
            json!({"pattern_beats":[0]}),
            json!({"repeat":true}),
            json!({"pattern":[{"beat":0}]}),
            json!({"variations":[{"every":2,"pattern_beats":[0]}]}),
        ] {
            let mut v = base.clone();
            v.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(serde_json::from_value::<Pattern>(v.clone()).is_err(), "{v}");
        }
        for patch in [
            json!({"pattern":[0.5]}),
            json!({"repeat_every":0}),
            json!({"pattern":[{"offset":0,"duration":-1}]}),
            json!({"variations":[{"every":2,"pattern":[-0.1]}]}),
        ] {
            let mut v = base.clone();
            v.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(run(v, 2.).is_err());
        }
    }

    #[test]
    fn swung_hits_and_cycle_replacements_are_grid_relative() {
        let mut v =
            json!({"start":0,"tracks":[0],"pattern_beats":[0,0.58,1,1.58],"repeat_every_beats":2});
        let regular = run(v.clone(), 64.).unwrap();
        assert_eq!(regular.len(), 256);
        assert_eq!(regular[1].start, 0.29);
        assert_eq!(regular[255].start, 63.79);
        v["variations"] = json!([{"every":2,"pattern_beats":[]},{"every":4,"pattern_beats":[{"beat":0.5,"gain_db":-4,"duration_beats":1}]}]);
        let h = run(v, 3.375).unwrap();
        assert_eq!(h.len(), 9);
        assert_eq!(h[4].start, 2.);
        assert_eq!(h[8].start, 3.25);
        assert_eq!(h[8].max_seconds, 0.125);
        assert_eq!(h[8].gain_db, -4.);
    }

    #[test]
    fn probability_resolves_once_and_bad_inputs_are_bounded() {
        let mut v = json!({"start":0,"tracks":[0],"pattern_beats":[{"beat":0,"probability":0.5},{"beat":0.5,"probability":0}],"repeat_every_beats":1});
        let starts = |v: Value| {
            run(v, 32.)
                .unwrap()
                .into_iter()
                .map(|h| h.start)
                .collect::<Vec<_>>()
        };
        let a = starts(v.clone());
        assert_eq!(a, starts(v.clone()));
        assert!(a.iter().all(|t| (t * 2.).fract() == 0.));
        v["seed"] = json!(9);
        assert_ne!(a, starts(v.clone()));
        for hit in [
            json!(-0.01),
            json!(1),
            json!({"beat":0,"probability":1.1}),
            json!({"beat":0,"duration_beats":0}),
        ] {
            v["pattern_beats"] = json!([hit]);
            assert!(run(v.clone(), 2.).is_err());
        }
        v["pattern_beats"] = json!([0]);
        v["repeat_every_beats"] = json!(0.000001);
        assert!(run(v.clone(), 100.).is_err());
        v["repeat_every_beats"] = json!(0.01);
        assert!(run(v, 100.).is_err());
    }
}
