//! Optional beat-relative triggers. Expand once per draft so playback and redo are deterministic.
use super::{Deserialize, Unit, Value, json};

pub(super) fn schema(ids: &Value, unit: &Value) -> Value {
    let hit = json!({"oneOf":[{"type":"number","minimum":0},{"type":"object",
        "properties":{"beat":{"type":"number","minimum":0},
        "gain_db":{"type":"number","minimum":-96,"maximum":24,"description":"Relative to the source's balanced gain."},
        "probability":{"type":"number","minimum":0,"maximum":1},
        "duration_beats":{"type":"number","exclusiveMinimum":0}},
        "required":["beat"],"additionalProperties":false}]});
    let hits = json!({"type":"array","items":hit,"maxItems":1024});
    json!({"type":"object","description":"Repeating one-shot pattern. Fractional hit offsets in meter beats from each cycle start, e.g. pattern_beats [0,0.58,1,1.58] with repeat_every_beats 2. Each variation replaces every Nth cycle, last matching rule wins. Empty variation rests. Hits ring to their natural end or range end. Probability is resolved once.",
        "properties":{"start":{"type":"number"},"end":{"type":"number"},"unit":unit,"tracks":ids,
            "pattern_beats":hits,"repeat_every_beats":{"type":"number","exclusiveMinimum":0},
            "seed":{"type":"integer","minimum":0,"maximum":u32::MAX},
            "variations":{"type":"array","maxItems":64,"items":{"type":"object","properties":{"every":{"type":"integer","minimum":1},"pattern_beats":hits},"required":["every","pattern_beats"],"additionalProperties":false}}},
        "required":["tracks","start","pattern_beats","repeat_every_beats"],"additionalProperties":false})
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Pattern {
    pub start: f64,
    pub end: Option<f64>,
    pub unit: Option<Unit>,
    pub tracks: Vec<usize>,
    pattern_beats: Vec<Hit>,
    repeat_every_beats: f64,
    #[serde(default)]
    variations: Vec<Variation>,
    #[serde(default)]
    seed: u32,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Variation {
    every: usize,
    pattern_beats: Vec<Hit>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(untagged)]
enum Hit {
    Beat(f64),
    Detail(Detail),
}

#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct Detail {
    beat: f64,
    #[serde(default)]
    gain_db: f32,
    probability: Option<f64>,
    duration_beats: Option<f64>,
}

impl Hit {
    fn detail(self) -> Detail {
        match self {
            Self::Beat(beat) => Detail {
                beat,
                gain_db: 0.,
                probability: None,
                duration_beats: None,
            },
            Self::Detail(d) => d,
        }
    }
}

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
        beat: f64,
        budget: &mut usize,
        remaining: &mut usize,
    ) -> Result<Vec<Trigger>, String> {
        let period = self.repeat_every_beats;
        if self.tracks.is_empty()
            || !(period > 0. && (period * beat).is_finite())
            || self.variations.len() > 64
            || self.variations.iter().any(|v| v.every == 0)
        {
            return Err("Specify tracks, a positive repeat_every_beats and up to 64 variations with every >= 1".into());
        }
        for hits in std::iter::once(&self.pattern_beats)
            .chain(self.variations.iter().map(|v| &v.pattern_beats))
        {
            if hits.len() > 1024 {
                return Err("Maximum 1024 hits per pattern".into());
            }
            for hit in hits {
                let d = hit.detail();
                if !(0.0..period).contains(&d.beat)
                    || !(-96.0..=24.).contains(&d.gain_db)
                    || d.probability.is_some_and(|p| !(0.0..=1.).contains(&p))
                    || d.duration_beats
                        .is_some_and(|n| n <= 0. || !(n * beat).is_finite())
                {
                    return Err(format!(
                        "Offsets must be within [0, {period}) beats, gain -96 to +24 dB, probability 0–1 and duration positive"
                    ));
                }
            }
        }
        let cycles = ((end - start) / (period * beat)).ceil() as usize;
        if cycles > *budget {
            return Err("Too many pattern cycles".into());
        }
        let mut triggers = Vec::new();
        for cycle in 0..cycles {
            let hits = self
                .variations
                .iter()
                .rev()
                .find(|v| (cycle + 1) % v.every == 0)
                .map_or(&self.pattern_beats, |v| &v.pattern_beats);
            *budget = budget
                .checked_sub(hits.len().max(1))
                .ok_or("Too many pattern events")?;
            for (i, hit) in hits.iter().enumerate() {
                let d = hit.detail();
                let at = start + (cycle as f64 * period + d.beat) * beat;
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
                    max_seconds: d
                        .duration_beats
                        .map_or(end - at, |n| (n * beat).min(end - at)),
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
    fn run(v: Value, end:f64) -> Result<Vec<Trigger>,String> {
        let p:Pattern=serde_json::from_value(v).unwrap();
        p.expand(0.,end,0.5,&mut 262144,&mut 16384)
    }

    #[test]
    fn swung_hits_and_cycle_replacements_are_grid_relative(){
        let mut v=json!({"start":0,"tracks":[0],"pattern_beats":[0,0.58,1,1.58],"repeat_every_beats":2});
        let regular=run(v.clone(),64.).unwrap();
        assert_eq!(regular.len(),256);
        assert_eq!(regular[1].start,0.29);
        assert_eq!(regular[255].start,63.79);
        v["variations"]=json!([{"every":2,"pattern_beats":[]},{"every":4,"pattern_beats":[{"beat":0.5,"gain_db":-4,"duration_beats":1}]}]);
        let h=run(v,3.375).unwrap();
        assert_eq!(h.len(),9);
        assert_eq!(h[4].start,2.);
        assert_eq!(h[8].start,3.25);
        assert_eq!(h[8].max_seconds,0.125);
        assert_eq!(h[8].gain_db,-4.);
    }

    #[test]
    fn probability_resolves_once_and_bad_inputs_are_bounded(){
        let mut v=json!({"start":0,"tracks":[0],"pattern_beats":[{"beat":0,"probability":0.5},{"beat":0.5,"probability":0}],"repeat_every_beats":1});
        let starts=|v:Value|run(v,32.).unwrap().into_iter().map(|h|h.start).collect::<Vec<_>>();
        let a=starts(v.clone());
        assert_eq!(a,starts(v.clone()));
        assert!(a.iter().all(|t|(t*2.).fract()==0.));
        v["seed"]=json!(9);
        assert_ne!(a,starts(v.clone()));
        for hit in [json!(-0.01),json!(1),json!({"beat":0,"probability":1.1}),json!({"beat":0,"duration_beats":0})]{
            v["pattern_beats"]=json!([hit]);assert!(run(v.clone(),2.).is_err());
        }
        v["pattern_beats"]=json!([0]);
        v["repeat_every_beats"]=json!(0.000001);
        assert!(run(v.clone(),100.).is_err());
        v["repeat_every_beats"]=json!(0.01);
        assert!(run(v,100.).is_err());
    }
}
