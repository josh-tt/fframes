//! Exact, background library search. Requests operate on an immutable catalog snapshot.
pub(super) mod index;
pub(super) mod rhythm;
mod search;
mod semantic;
pub(super) use rhythm::{rank_roll, roll_scores};
mod worker;
use super::{Workspace, document::Result, library::Source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use worker::Jobs;
pub(crate) const MAX_QUEUED: usize = 8;
fn yes() -> bool {
    true
}
fn eight() -> usize {
    8
}
fn one() -> f64 {
    1.
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    #[default]
    Similar,
    Contrast,
    Layer,
    #[serde(rename = "similar_rhythm")]
    SimilarRhythm,
    #[serde(rename = "interlocking_rhythm")]
    InterlockingRhythm,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Match,
    Contrast,
    Higher,
    Lower,
    Range,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub field: String,
    pub direction: Direction,
    #[serde(default = "one")]
    pub weight: f64,
    #[serde(default)]
    pub required: bool,
    pub threshold: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}
impl Rule {
    pub fn new(f: &str, d: Direction) -> Self {
        Self {
            field: f.into(),
            direction: d,
            weight: 1.,
            required: false,
            threshold: None,
            min: None,
            max: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default)]
    pub semantic: super::semantic::Settings,
    #[serde(default)]
    pub slice_set: super::inspection::detail::SliceSet,
    pub source: Option<String>,
    pub slice: Option<usize>,
    pub region: Option<String>,
    #[serde(default)]
    pub source_hit: bool,
    pub hits: Option<bool>,
    pub scope: Option<String>,
    pub track: Option<String>,
    #[serde(default)]
    pub song_pool: bool,
    #[serde(default)]
    pub preset: Preset,
    #[serde(default)]
    pub all_libraries: bool,
    pub brightness: Option<String>,
    pub decay: Option<String>,
    pub criteria: Option<Vec<Rule>>,
    #[serde(default = "eight")]
    pub k: usize,
    pub radius: Option<f64>,
    #[serde(default = "yes")]
    pub use_metadata: bool,
    #[serde(default = "yes")]
    pub use_analysis: bool,
    #[serde(default = "yes")]
    pub use_names: bool,
    /// Apply the Libraries property grammar before semantic ranking.
    pub property_filter: Option<String>,
    pub tag: Option<String>,
    pub name: Option<String>,
}
impl Query {
    pub(crate) fn text_only(&self) -> bool {
        self.region.is_none()
            && self.source.is_none()
            && self.slice.is_none()
            && !self.source_hit
            && self.semantic.amount() == 100
            && !self.semantic.description.trim().is_empty()
    }

    pub fn rules(&self) -> Vec<Rule> {
        if let Some(r) = &self.criteria {
            return r.clone();
        }
        let mut rules = self.preset.rules();
        if self.preset == Preset::Layer {
            rules.retain_mut(|r| {
                let choice = if r.field == "mean_centroid_hz" {
                    self.brightness.as_deref()
                } else {
                    self.decay.as_deref()
                };
                match choice {
                    Some("any") => return false,
                    Some("longer") => r.direction = Direction::Higher,
                    Some("darker") => r.direction = Direction::Lower,
                    _ => {}
                }
                true
            })
        }
        rules
    }
}
impl Preset {
    pub fn rhythmic(self) -> bool {
        matches!(self, Self::SimilarRhythm | Self::InterlockingRhythm)
    }
    fn rules(self) -> Vec<Rule> {
        use Direction::*;
        let pairs = match self {
            Preset::Similar => vec![
                ("time_to_peak_seconds", Match),
                ("peak_to_last_minus20db_seconds", Match),
                ("mean_mfcc", Match),
            ],
            Preset::Contrast => vec![("duration_seconds", Match), ("mean_mfcc", Contrast)],
            Preset::SimilarRhythm | Preset::InterlockingRhythm => vec![],
            Preset::Layer => vec![
                ("peak_to_last_minus20db_seconds", Lower),
                ("mean_centroid_hz", Higher),
            ],
        };
        pairs.into_iter().map(|(f, d)| Rule::new(f, d)).collect()
    }
}
impl Query {
    pub(super) fn validate(&self) -> Result<()> {
        self.semantic.validate()?;
        if self.semantic.same_type
            || self.semantic.same_subtype
            || !self.semantic.required_tags.is_empty()
        {
            return Err(
                "Use property_filter for required match tags. same_type and same_subtype are Roll settings.".into(),
            );
        }
        if self.text_only()
            && (self.radius.is_some()
                || self
                    .rules()
                    .iter()
                    .any(|r| r.required && r.direction != Direction::Range))
        {
            return Err("Reference-relative filters need a reference sound. Use an absolute range with a description.".into());
        }
        if let Some(f) = &self.property_filter {
            super::library_filters::Query::parse(f)?;
            if self.slice_set != Default::default()
                && f.split_whitespace()
                    .any(|s| super::derived_tags::token(&s.to_lowercase()))
            {
                return Err("Derived hit tags require default onset boundaries".into());
            }
        }
        if self.semantic.amount() > 0
            && (!matches!(self.preset, Preset::Similar | Preset::Layer)
                || self.slice_set != Default::default())
        {
            return Err("Semantic matching supports Similar and Layer with default onsets".into());
        }
        if self.preset.rhythmic()
            && (self.slice.is_some()
                || self.source_hit
                || self.hits == Some(true)
                || !self.use_analysis
                || self.criteria.as_ref().is_some_and(|r| !r.is_empty())
                || self.radius.is_some())
        {
            return Err(
                "Rhythm requires whole files, audio analysis and no custom criteria".into(),
            );
        }
        if self.brightness.is_some() || self.decay.is_some() {
            if self.preset != Preset::Layer
                || self.criteria.is_some()
                || !matches!(
                    self.brightness.as_deref(),
                    None | Some("any" | "brighter" | "darker")
                )
                || !matches!(
                    self.decay.as_deref(),
                    None | Some("any" | "shorter" | "longer")
                )
                || self.rules().is_empty()
            {
                return Err("Choose at least one Layer preference and omit custom criteria".into());
            }
        }
        if self.all_libraries as u8
            + self.song_pool as u8
            + self.scope.is_some() as u8
            + self.track.is_some() as u8
            > 1
        {
            return Err("Choose only one song, track or folder scope".into());
        }
        if !(1..=200).contains(&self.k) {
            return Err("k must be 1–200".into());
        }
        let rules = self.rules();
        if rules.len() > 64 {
            return Err("Too many criteria".into());
        }
        if !self.use_analysis
            && (self.semantic.amount() == 0 && !rules.is_empty()
                || self.radius.is_some()
                || rules.iter().any(|r| r.required))
        {
            return Err("These acoustic criteria require Use audio analysis".into());
        }
        if self.tag.is_some() && !self.use_metadata || self.name.is_some() && !self.use_names {
            return Err("Filter evidence is disabled".into());
        }
        if self.radius.is_some_and(|r| r < 0. || !r.is_finite())
            || self.radius.is_some()
                && (!rules.iter().any(|r| !r.required)
                    || rules
                        .iter()
                        .any(|r| !r.required && r.direction != Direction::Match))
        {
            return Err("Radius requires a nonnegative distance and match preferences".into());
        }
        for r in rules {
            let dims =
                index::field(&r.field).ok_or_else(|| format!("Unknown measurement {}", r.field))?;
            if r.weight <= 0.
                || !r.weight.is_finite()
                || dims.len() > 1 && !matches!(r.direction, Direction::Match | Direction::Contrast)
            {
                return Err("Invalid weight or vector direction".into());
            }
            if r.direction == Direction::Range && !(r.min.zip(r.max).is_some_and(|(a, b)| a <= b)) {
                return Err("Range needs ordered min and max".into());
            }
            if r.required
                && matches!(r.direction, Direction::Match | Direction::Contrast)
                && !r.threshold.is_some_and(|x| x >= 0.)
            {
                return Err("Required match/contrast needs a standardized threshold".into());
            }
        }
        Ok(())
    }
}
impl Jobs {
    pub(super) fn scoped(
        &mut self,
        q: Query,
        source: Source,
        offset: Option<f64>,
        inc: Vec<Source>,
        exc: Vec<Source>,
        catalog: std::sync::Arc<super::library::Catalog>,
        prefs: std::path::PathBuf,
    ) -> Result<Value> {
        q.validate()?;
        q.slice_set.validate()?;
        let id = self.submit(
            search::Input {
                q,
                source,
                offset,
                inc,
                exc,
                catalog,
                prefs,
            },
            false,
        )?;
        Ok(json!({"id":id,"status":"queued"}))
    }
}
pub(super) fn roots(c: &super::library::Catalog) -> Vec<Source> {
    c.libraries
        .iter()
        .map(|l| Source {
            library: l.id.clone(),
            path: String::new(),
        })
        .collect()
}
impl Workspace {
    pub fn start_match(&mut self, q: Query, browser: bool) -> Result<Value> {
        q.validate()?;
        q.slice_set.validate()?;
        let mut q = q;
        let mut offset = None;
        let source = if let Some(id) = &q.region {
            if q.source.is_some() || q.slice.is_some() {
                return Err("Use one reference".into());
            }
            let doc = &self.song()?.doc;
            let (t, r) = doc
                .arrangement
                .tracks
                .iter()
                .find_map(|t| t.regions.iter().find(|r| &r.id == id).map(|r| (t, r)))
                .ok_or("Unknown region")?;
            if !q.all_libraries && !q.song_pool && q.scope.is_none() && q.track.is_none() {
                q.track = Some(t.id.clone())
            }
            if q.source_hit {
                offset = Some(r.mix.offset as f64)
            }
            doc.assets
                .iter()
                .find(|a| a.id == r.sample)
                .and_then(|a| a.origin.clone())
                .ok_or("Region has no registered library origin")?
        } else {
            if q.source_hit {
                return Err("Source hit requires a region reference".into());
            }
            if q.text_only() {
                Source::default()
            } else {
                Source::parse(q.source.as_deref().ok_or("Specify a source or region")?)?
            }
        };
        if !q.text_only() {
            let lib = self.catalog.get(&source.library)?;
            if !self.catalog.owns(lib, &source.path)
                || lib.files.binary_search(&source.path).is_err()
            {
                return Err("Unknown library source".into());
            }
        }
        let explicit = if q.all_libraries {
            Some(roots(&self.catalog))
        } else {
            q.scope
                .as_deref()
                .map(Source::parse)
                .transpose()?
                .map(|s| vec![s])
        };
        if !q.all_libraries
            && let Some(v) = &explicit
        {
            let s = &v[0];
            let l = self.catalog.get(&s.library)?;
            if !s.path.is_empty() && !l.folders.contains(&s.path) {
                return Err("Unknown scope folder".into());
            }
        }
        let (_, inc, ok) = self.resolved(q.track.as_deref(), explicit.as_deref())?;
        if !ok {
            return Err("Library pool needs local approval".into());
        }
        let req = search::Input {
            q: q.clone(),
            source,
            offset,
            inc: inc.to_vec(),
            exc: self
                .exclusions(q.track.as_deref(), explicit.is_some())?
                .to_vec(),
            catalog: self.catalog.clone(),
            prefs: self.prefs.clone(),
        };
        let req_source = req.source.clone();
        let id = self.matches.submit(req, browser)?;
        if browser {
            if self.browser.is_none() {
                self.library_browser(true, q.track.clone(), String::new())?
            }
            let b = self.browser.as_mut().unwrap();
            b.corpus_open = false;
            if b.match_search.is_null() {
                b.match_saved_scroll = b.scroll;
                b.scroll = 0.
            }
            b.match_search = json!({"reference":{"source":req_source},"id":id,"status":"queued","query":q,"criteria":q.rules()});
            b.match_selected = None;
        }
        Ok(json!({"id":id,"status":"queued"}))
    }
    pub(crate) fn match_stamp_current(
        &self,
        s: &Source,
        p: &std::path::Path,
        expected: &str,
    ) -> bool {
        let disk = super::file_metadata::FileStamp::read(p);
        disk.is_some()
            && self
                .catalog
                .get(&s.library)
                .ok()
                .and_then(|l| l.file_stamps.as_ref()?.get(&s.path))
                .copied()
                == disk
            && serde_json::to_string(&disk).unwrap() == expected
    }
    pub fn match_status(&self, id: &str) -> Result<Value> {
        self.matches.status(id)
    }
    pub fn refresh_match(&mut self) -> bool {
        let Some(b) = &mut self.browser else {
            return false;
        };
        let Some(id) = b.match_search["id"].as_str() else {
            return false;
        };
        if !matches!(
            b.match_search["status"].as_str(),
            Some("queued" | "running")
        ) {
            return false;
        }
        if let Ok(v) = self.matches.status(id) {
            if v["status"] != b.match_search["status"]
                || v["processed"] != b.match_search["processed"]
            {
                for (k, x) in v.as_object().unwrap() {
                    b.match_search[k] = x.clone()
                }
                return true;
            }
        }
        false
    }
}

/// Start all requested source intervals together. Use identical preview gain in every mode.
#[cfg(feature = "audio")]
pub(crate) fn preview(
    ranges: &[(std::path::PathBuf, f64, f64, Source)],
) -> Result<fframes::media::PreloadedAudioData<'static>> {
    aligned(ranges, 1., [0., 0.])
}
pub(crate) fn aligned(
    ranges: &[(std::path::PathBuf, f64, f64, Source)],
    ratio: f64,
    origins: [f64; 2],
) -> Result<fframes::media::PreloadedAudioData<'static>> {
    use fframes::media::PreloadedAudioData;
    let rate = 44100;
    let (mut left, mut right) = (Vec::<f32>::new(), Vec::<f32>::new());
    for (j, (p, start, end, _)) in ranges.iter().enumerate() {
        let lo = (*start * rate as f64).round() as usize;
        let hi = (*end * rate as f64).round() as usize;
        let data = PreloadedAudioData::decode_stereo_interval(rate, p, lo..hi)
            .map_err(|e| format!("Cannot audition source: {e:?}"))?;
        let (a, b) = data.channels();
        let speed = if j == 1 { ratio } else { 1. };
        let offset = origins.get(j).copied().unwrap_or_default() * rate as f64;
        let len = (a.len() as f64 / speed).round() as usize;
        if len == 0 {
            return Err("Audition interval is unavailable".into());
        }
        left.resize(left.len().max(len), 0.);
        right.resize(left.len(), 0.);
        for i in 0..len {
            let pos = (offset + i as f64 * speed) % (a.len() as f64);
            let k = pos as usize;
            let f = pos.fract() as f32;
            let next = (k + 1) % a.len();
            left[i] += 0.5 * (a[k] * (1. - f) + a[next] * f);
            right[i] += 0.5 * (b[k] * (1. - f) + b[next] * f)
        }
    }
    for x in left.iter_mut().chain(&mut right) {
        *x = x.clamp(-1., 1.)
    }
    Ok(PreloadedAudioData {
        sample_rate: rate,
        samples: left.into(),
        right: Some(right.into()),
    })
}

#[cfg(test)]
mod tests;
