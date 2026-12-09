//! Region inspector rows and their edits. All actions operate on a staged arrangement.
use fframes::{Compressor, Ducking, Effect, FadeCurve, SampleRegion};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Property {
    Source,
    ChooseSource,
    UseSource,
    Anchor,
    Playback,
    Follow,
    Bpm,
    Fit,
    Position,
    Length,
    Start,
    Duration,
    Trim(bool),
    Offset,
    Pan,
    FadeIn,
    FadeOut,
    Curve,
    Rate,
    Transpose,
    FineTune,
    Reverse,
    Mute,
    Voice,
    Duck,
    DuckParam(&'static str),
    EffectParam(usize, &'static str),
    Add(usize),
    Remove(usize),
    Earlier(usize),
    Later(usize),
}

pub(crate) struct Row {
    pub label: String,
    pub value: String,
    pub property: Option<Property>,
}

const EFFECTS: [(&str, Effect); 8] = [
    ("Stereo width", Effect::Width { width: 1. }),
    ("High-pass", Effect::Highpass { hz: 80., q: 0.707 }),
    (
        "Low-pass",
        Effect::Lowpass {
            hz: 8000.,
            q: 0.707,
        },
    ),
    ("Low shelf", Effect::LowShelf { hz: 150., db: 0. }),
    ("High shelf", Effect::HighShelf { hz: 8000., db: 0. }),
    (
        "Bell EQ",
        Effect::Peak {
            hz: 1000.,
            db: 0.,
            q: 1.,
        },
    ),
    (
        "Compressor",
        Effect::Compress(Compressor {
            threshold_db: -18.,
            ratio: 3.,
            attack: 0.01,
            release: 0.15,
            knee_db: 6.,
            makeup_db: 0.,
        }),
    ),
    ("Normalize", Effect::NormalizeLufs { lufs: -16. }),
];
const DUCK_PARAMS: [&str; 5] = ["Depth dB", "Attack s", "Hold s", "Release s", "Merge gap s"];

fn duck_param<'a>(duck: &'a mut Ducking, name: &str) -> Option<&'a mut f32> {
    Some(match name {
        "Depth dB" => &mut duck.depth_db,
        "Attack s" => &mut duck.attack,
        "Hold s" => &mut duck.hold,
        "Release s" => &mut duck.release,
        "Merge gap s" => &mut duck.merge_gap,
        _ => return None,
    })
}

fn effect_info(effect: &Effect) -> (&'static str, &'static [&'static str]) {
    match effect {
        Effect::Width { .. } => ("Stereo width", &["Width"]),
        Effect::Highpass { .. } => ("High-pass", &["Frequency Hz", "Q"]),
        Effect::Lowpass { .. } => ("Low-pass", &["Frequency Hz", "Q"]),
        Effect::LowShelf { .. } => ("Low shelf", &["Frequency Hz", "Level dB"]),
        Effect::HighShelf { .. } => ("High shelf", &["Frequency Hz", "Level dB"]),
        Effect::Peak { .. } => ("Bell EQ", &["Frequency Hz", "Level dB", "Q"]),
        Effect::NormalizeLufs { .. } => ("Normalize", &["Target LUFS"]),
        Effect::Compress(_) => (
            "Compressor",
            &[
                "Threshold dB",
                "Ratio",
                "Attack s",
                "Release s",
                "Knee dB",
                "Makeup dB",
            ],
        ),
    }
}

fn effect_param<'a>(effect: &'a mut Effect, name: &str) -> Option<&'a mut f32> {
    use Effect::*;
    Some(match (effect, name) {
        (Width { width }, "Width") => width,
        (NormalizeLufs { lufs }, "Target LUFS") => lufs,
        (
            Highpass { hz, .. }
            | Lowpass { hz, .. }
            | LowShelf { hz, .. }
            | HighShelf { hz, .. }
            | Peak { hz, .. },
            "Frequency Hz",
        ) => hz,
        (Highpass { q, .. } | Lowpass { q, .. } | Peak { q, .. }, "Q") => q,
        (LowShelf { db, .. } | HighShelf { db, .. } | Peak { db, .. }, "Level dB") => db,
        (Compress(c), "Threshold dB") => &mut c.threshold_db,
        (Compress(c), "Ratio") => &mut c.ratio,
        (Compress(c), "Attack s") => &mut c.attack,
        (Compress(c), "Release s") => &mut c.release,
        (Compress(c), "Knee dB") => &mut c.knee_db,
        (Compress(c), "Makeup dB") => &mut c.makeup_db,
        _ => return None,
    })
}

fn position(g: fframes::MusicalGrid, seconds: f64, start: bool) -> String {
    let p = g.position(seconds);
    let base = u64::from(!start);
    format!("{}.{}.{}", p.bar - base, p.beat - base, p.tick)
}
fn parse_position(g: fframes::MusicalGrid, input: &str, start: bool) -> Result<f64, String> {
    let err = "Enter bars.beats.ticks (960 ticks per quarter)";
    let v = input
        .split('.')
        .map(|s| s.parse::<u32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| err)?;
    let [bar, beat, ticks] = v[..] else {
        return Err(err.into());
    };
    let base = u32::from(start);
    if bar < base
        || beat < base
        || beat >= base + u32::from(g.numerator)
        || ticks >= 3840 / u32::from(g.denominator)
    {
        return Err(err.into());
    }
    Ok(f64::from(bar - base) * g.bar()
        + f64::from(beat - base) * g.beat()
        + f64::from(ticks) * g.quarter() / 960.)
}
fn tuning(r: &SampleRegion) -> (f64, f64) {
    let cents = r
        .mix
        .timing
        .pitch_cents
        .unwrap_or_else(|| f64::from(r.mix.rate).log2() * 1200.);
    let semitones = ((cents + 50.0001) / 100.).floor();
    (semitones, cents - semitones * 100.)
}

impl Property {
    pub fn takes_input(self) -> bool {
        use Property::*;
        matches!(
            self,
            Source
                | Start
                | Duration
                | Bpm
                | Fit
                | Position
                | Length
                | Trim(_)
                | Offset
                | Pan
                | FadeIn
                | FadeOut
                | Rate
                | Transpose
                | FineTune
                | DuckParam(_)
                | EffectParam(..)
        )
    }

    fn value(self, r: &SampleRegion) -> String {
        use Property::*;
        match self {
            Source => r.sample.clone(),
            ChooseSource => "Choose…".into(),
            UseSource => "Use".into(),
            Start => r.start.to_string(),
            Anchor => if r.mix.timing.start_quarters.is_some() {
                "Beats"
            } else {
                "Time"
            }
            .into(),
            Playback => if r.mix.timing.pitch_cents.is_some() {
                "Stretch"
            } else {
                "Repitch"
            }
            .into(),
            Follow => on_off(r.mix.timing.follow_tempo),
            Bpm => r
                .mix
                .timing
                .source_bpm
                .map_or("Unknown".into(), |v| v.to_string()),
            Fit | Position | Length => "—".into(),
            Duration => r.duration.to_string(),
            Trim(_) => "0".into(),
            Offset => r.mix.offset.to_string(),
            Pan => r.mix.pan.to_string(),
            FadeIn => r.mix.fade_in.to_string(),
            FadeOut => r.mix.fade_out.to_string(),
            Rate => r.mix.rate.to_string(),
            Transpose => tuning(r).0.to_string(),
            FineTune => {
                let cents = (tuning(r).1 * 100.).round() / 100.;
                if cents == 0. {
                    "0".into()
                } else {
                    cents.to_string()
                }
            }
            Curve => format!("{:?}", r.mix.fade_curve),
            Mute => on_off(r.mix.muted),
            Reverse => on_off(r.mix.reverse),
            Voice => on_off(r.mix.voice),
            Duck => on_off(r.mix.duck.is_some()),
            DuckParam(name) => r
                .mix
                .duck
                .and_then(|mut d| duck_param(&mut d, name).map(|v| v.to_string()))
                .unwrap_or_default(),
            EffectParam(i, name) => r
                .mix
                .effects
                .get(i)
                .copied()
                .and_then(|mut e| effect_param(&mut e, name).map(|v| v.to_string()))
                .unwrap_or_default(),
            Add(_) => "+".into(),
            Remove(_) => "Remove".into(),
            Earlier(_) => "Earlier".into(),
            Later(_) => "Later".into(),
        }
    }

    pub fn apply(
        self,
        r: &mut SampleRegion,
        input: &str,
        current: &str,
        song_seconds: f64,
    ) -> Result<(), String> {
        self.apply_grid(r, input, current, song_seconds, None)
    }
    pub fn apply_grid(
        self,
        r: &mut SampleRegion,
        input: &str,
        current: &str,
        song_seconds: f64,
        grid: Option<fframes::MusicalGrid>,
    ) -> Result<(), String> {
        use Property::*;
        let number = |lo: f64, hi: f64| {
            input
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && (lo..=hi).contains(n))
                .ok_or_else(|| format!("Enter a number between {lo} and {hi}"))
        };
        let param = |name: &str| -> Result<f32, String> {
            let (lo, hi) = match name {
                "Q" => (0.01, 100.),
                "Frequency Hz" => (1., 96000.),
                "Depth dB" | "Target LUFS" | "Threshold dB" => (-120., 0.),
                "Level dB" | "Makeup dB" => (-96., 48.),
                "Ratio" => (1., 100.),
                "Width" => (0., 8.),
                "Knee dB" => (0., 96.),
                _ => (0., 3600.),
            };
            Ok(number(lo, hi)? as f32)
        };
        match self {
            Source | UseSource => {
                if r.mix.timing.follow_tempo {
                    return Err("Turn Follow Tempo off before replacing the source".into());
                }
                r.sample = input.to_owned();
                r.mix.timing.source_bpm = None;
            }
            Anchor | Playback | Follow => {
                let (yes, no) = match self {
                    Anchor => ("Beats", "Time"),
                    Playback => ("Stretch", "Repitch"),
                    _ => ("On", "Off"),
                };
                let on = if input.is_empty() {
                    current != yes
                } else if self == Follow && matches!(input, "true" | "false") {
                    input == "true"
                } else if input.eq_ignore_ascii_case(yes) {
                    true
                } else if input.eq_ignore_ascii_case(no) {
                    false
                } else {
                    return Err(format!("Choose {yes} or {no}"));
                };
                match self {
                    Anchor => r.anchor(on, grid)?,
                    Playback => r.set_stretch(on),
                    _ => r.follow(on, grid)?,
                }
            }
            Bpm => {
                r.mix.timing.source_bpm = Some(number(1., 999.)?);
                r.mix.timing.fit_quarters = None;
                if r.mix.timing.follow_tempo {
                    r.follow(true, grid)?;
                }
            }
            Fit => {
                let g = grid.ok_or("Set tempo first")?;
                r.set_stretch(true);
                r.mix.timing.fit_quarters = Some(number(0.0001, 1e6)? * g.bar() / g.quarter());
                r.follow(true, grid)?;
            }
            Position => r.start = parse_position(grid.ok_or("Set tempo first")?, input, true)?,
            Length | Duration => {
                let seconds = if self == Duration {
                    number(0.0001, song_seconds - r.start)?
                } else {
                    parse_position(grid.ok_or("Set tempo first")?, input, false)?
                };
                if seconds < 0.0001 {
                    return Err("Length must be positive".into());
                }
                if r.mix.timing.pitch_cents.is_some() {
                    r.resize_stretched(seconds, grid)?
                } else {
                    r.duration = seconds;
                    r.sync_slice();
                }
            }
            Rate if r.mix.timing.pitch_cents.is_some() || r.mix.timing.follow_tempo => {
                return Err("Rate is derived from the source and target lengths".into());
            }
            Transpose | FineTune
                if r.mix.timing.pitch_cents.is_none() && r.mix.timing.follow_tempo =>
            {
                return Err("Choose Stretch for independent tuning".into());
            }
            ChooseSource => return Err("Select a sample".into()),
            Start => r.start = number(0., song_seconds - r.duration)?,
            Trim(_) => return Err("Use a bounded selection trim".into()),

            Offset => r.mix.offset = number(0., f32::MAX as f64)? as f32,
            Pan => r.mix.pan = number(-1., 1.)? as f32,
            FadeIn => r.mix.fade_in = number(0., song_seconds)? as f32,
            FadeOut => r.mix.fade_out = number(0., song_seconds)? as f32,
            Rate => r.mix.rate = number(0.01, 64.)? as f32,
            Transpose | FineTune => {
                let (mut semitones, mut cents) = tuning(r);
                if self == Transpose {
                    semitones = number(-80., 72.)?;
                    if semitones.fract() != 0. {
                        return Err("Enter whole semitones".into());
                    }
                } else {
                    cents = number(-100., 100.)?;
                }
                let rate = ((semitones * 100. + cents) / 1200.).exp2() as f32;
                if !(0.01..=64.).contains(&rate) {
                    return Err("Tuning must keep Rate between 0.01× and 64×".into());
                }
                if r.mix.timing.pitch_cents.is_some() {
                    r.mix.timing.pitch_cents = Some(semitones * 100. + cents)
                } else {
                    r.mix.rate = rate;
                }
            }
            Voice | Reverse | Mute => {
                let flag = match self {
                    Reverse => &mut r.mix.reverse,
                    Mute => &mut r.mix.muted,
                    _ => &mut r.mix.voice,
                };
                *flag = if input.is_empty() {
                    current != "On"
                } else {
                    input.parse().map_err(|_| "Expected true or false")?
                }
            }
            Duck => {
                if !(if input.is_empty() {
                    current != "On"
                } else {
                    input.parse().map_err(|_| "Expected true or false")?
                }) {
                    r.mix.duck = None;
                } else {
                    r.mix.duck.get_or_insert_with(Default::default);
                }
            }
            Curve => {
                r.mix.fade_curve = if !input.is_empty() {
                    serde_json::from_value(serde_json::Value::String(input.into()))
                        .map_err(|_| "Unknown fade curve")?
                } else {
                    match current {
                        "Linear" => FadeCurve::EqualPower,
                        "EqualPower" => FadeCurve::SCurve,
                        "SCurve" => FadeCurve::Exponential,
                        _ => FadeCurve::Linear,
                    }
                }
            }
            DuckParam(name) => {
                *r.mix
                    .duck
                    .as_mut()
                    .and_then(|d| duck_param(d, name))
                    .ok_or("Enable ducking first")? = param(name)?
            }
            EffectParam(i, name) => {
                *r.mix
                    .effects
                    .get_mut(i)
                    .and_then(|e| effect_param(e, name))
                    .ok_or("Effect selection changed")? = param(name)?
            }
            Add(i) => r.mix.effects.push(EFFECTS[i].1),
            Remove(i) => {
                r.mix.effects.remove(i);
            }
            Earlier(i) => r.mix.effects.swap(i - 1, i),
            Later(i) => r.mix.effects.swap(i, i + 1),
        }
        if matches!(self, Position | Length | Bpm | Fit | Follow | Duration)
            && r.start + r.duration > song_seconds + 1e-8
        {
            return Err("Extend the song first to fit this region".into());
        }
        if matches!(self, Position | Start) && r.mix.timing.start_quarters.is_some() {
            r.anchor(true, grid)?;
        }
        Ok(())
    }
}
fn on_off(value: bool) -> String {
    if value { "On" } else { "Off" }.into()
}

#[cfg(test)]
pub fn rows(regions: &[&SampleRegion], sources: &[String], choosing: bool) -> Vec<Row> {
    rows_grid(regions, sources, choosing, None)
}
pub fn rows_grid(
    regions: &[&SampleRegion],
    sources: &[String],
    choosing: bool,
    grid: Option<fframes::MusicalGrid>,
) -> Vec<Row> {
    use Property::*;
    if regions.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    fn heading(rows: &mut Vec<Row>, label: String) {
        rows.push(Row {
            label,
            value: String::new(),
            property: None,
        });
    }
    let field = |rows: &mut Vec<Row>, label: &str, p: Property| {
        let get = |r: &SampleRegion| match (p, grid) {
            (Position, Some(g)) => position(g, r.start, true),
            (Length, Some(g)) => position(g, r.duration, false),
            (Fit, Some(g)) => format!("{:.6}", r.duration / g.bar()),
            _ => p.value(r),
        };
        let mut value = get(regions[0]);
        if regions[1..].iter().any(|r| get(r) != value) {
            value = "Mixed".into();
        }
        rows.push(Row {
            label: label.into(),
            value,
            property: (!regions.iter().any(|r| match p {
                Rate => r.mix.timing.follow_tempo || r.mix.timing.pitch_cents.is_some(),
                Transpose | FineTune => {
                    r.mix.timing.follow_tempo && r.mix.timing.pitch_cents.is_none()
                }
                _ => false,
            }))
            .then_some(p),
        });
    };
    heading(&mut rows, "Placement".into());
    field(&mut rows, "Sample key", Source);
    if !sources.is_empty() {
        rows.push(Row {
            label: "Load sample".into(),
            value: if choosing { "Close" } else { "Choose…" }.into(),
            property: Some(ChooseSource),
        });
        if choosing {
            for source in sources {
                rows.push(Row {
                    label: source.clone(),
                    value: "Use".into(),
                    property: Some(UseSource),
                });
            }
        }
    }
    for (label, p) in [
        ("Start s", Start),
        ("Start BBT", Position),
        ("Anchor", Anchor),
        ("Duration s", Duration),
        ("Length BBT", Length),
        ("Playback", Playback),
        ("Source BPM", Bpm),
        ("Follow Tempo", Follow),
        ("Fit to bars", Fit),
        ("Offset s", Offset),
        ("Rate ×", Rate),
        ("Transpose (st)", Transpose),
        ("Fine Tune (¢)", FineTune),
        ("Reverse", Reverse),
        ("Mute", Mute),
        ("Pan", Pan),
        ("Fade in s", FadeIn),
        ("Fade out s", FadeOut),
        ("Fade curve", Curve),
        ("Voice", Voice),
        ("Ducking", Duck),
        ("Trim start Δ s", Trim(true)),
        ("Trim end Δ s", Trim(false)),
    ] {
        field(&mut rows, label, p);
    }
    if regions.iter().all(|r| r.mix.duck.is_some()) {
        for name in DUCK_PARAMS {
            field(&mut rows, name, DuckParam(name));
        }
    }
    let min_len = regions
        .iter()
        .map(|r| r.mix.effects.len())
        .min()
        .unwrap_or(0);
    let max_len = regions
        .iter()
        .map(|r| r.mix.effects.len())
        .max()
        .unwrap_or(0);
    for i in 0..max_len {
        let (name, params) = regions
            .iter()
            .find_map(|r| r.mix.effects.get(i))
            .map(effect_info)
            .unwrap();
        let same = i < min_len
            && regions
                .iter()
                .all(|r| effect_info(&r.mix.effects[i]).0 == name);
        heading(
            &mut rows,
            format!("{}. {}", i + 1, if same { name } else { "Mixed effects" }),
        );
        if same {
            for param in params {
                field(&mut rows, param, EffectParam(i, param));
            }
        }
        if i < min_len {
            if i > 0 {
                field(&mut rows, "Move effect", Earlier(i));
            }
            if i + 1 < min_len {
                field(&mut rows, "Move effect", Later(i));
            }
            field(&mut rows, "Effect", Remove(i));
        }
    }
    heading(&mut rows, "Add effect".into());
    for (i, (label, _)) in EFFECTS.iter().enumerate() {
        field(&mut rows, label, Add(i));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit() -> SampleRegion {
        SampleRegion {
            id: "a".into(),
            start: 0.,
            duration: 0.5,
            sample: "kick.wav".into(),
            mix: Default::default(),
        }
    }

    #[test]
    fn tuning_tracks_rate_and_preserves_the_other_component() {
        use Property::*;
        let mut r = hit();
        Transpose.apply(&mut r, "12", "", 10.).unwrap();
        assert_eq!(r.mix.rate, 2.);
        FineTune.apply(&mut r, "-15", "", 10.).unwrap();
        Transpose.apply(&mut r, "2", "", 10.).unwrap();
        assert_eq!(FineTune.value(&r), "-15");
        assert!((r.mix.rate - (185_f32 / 1200.).exp2()).abs() < 1e-6);
        Rate.apply(&mut r, "0.5", "", 10.).unwrap();
        assert_eq!(Transpose.value(&r), "-12");
        assert_eq!(FineTune.value(&r), "0");
        assert!(Transpose.apply(&mut r, "1.5", "", 10.).is_err());
        Rate.apply(&mut r, "64", "", 10.).unwrap();
        assert!(FineTune.apply(&mut r, "1", "", 10.).is_err());
        assert_eq!(r.mix.rate, 64.);
    }

    #[test]
    fn every_effect_parameter_can_be_read_and_edited_in_order() {
        let mut hit = hit();
        for (i, (_, effect)) in EFFECTS.iter().enumerate() {
            Property::Add(i).apply(&mut hit, "", "", 10.).unwrap();
            for parameter in effect_info(effect).1 {
                let p = Property::EffectParam(i, parameter);
                let input = match *parameter {
                    "Frequency Hz" => "425",
                    "Target LUFS" | "Threshold dB" => "-21",
                    _ => "2",
                };
                p.apply(&mut hit, input, "", 10.).unwrap();
                assert_eq!(p.value(&hit), input);
            }
        }
        Property::Earlier(7).apply(&mut hit, "", "", 10.).unwrap();
        assert!(matches!(
            hit.mix.effects[6],
            Effect::NormalizeLufs { lufs: -21. }
        ));
        Property::Later(6).apply(&mut hit, "", "", 10.).unwrap();
        Property::Remove(7).apply(&mut hit, "", "", 10.).unwrap();
        assert_eq!(hit.mix.effects.len(), 7);
    }

    #[test]
    fn mixed_selection_only_exposes_shared_effect_parameters() {
        let mut a = hit();
        let mut b = hit();
        a.mix.effects.push(EFFECTS[1].1);
        b.mix.effects.push(EFFECTS[0].1);
        a.mix.pan = -0.5;
        let rows = rows(&[&a, &b], &[], false);
        assert!(
            rows.iter()
                .any(|r| r.property == Some(Property::Pan) && r.value == "Mixed")
        );
        assert!(
            !rows
                .iter()
                .any(|r| matches!(r.property, Some(Property::EffectParam(..))))
        );
        assert!(rows.iter().any(|r| r.property == Some(Property::Remove(0))));
        assert!(Property::Start.apply(&mut a, "10", "", 10.).is_err());
        assert!(Property::Rate.apply(&mut a, "NaN", "", 10.).is_err());
        Property::Duck.apply(&mut a, "", "Mixed", 10.).unwrap();
        Property::DuckParam("Attack s")
            .apply(&mut a, "0.08", "", 10.)
            .unwrap();
        assert_eq!(a.mix.duck.unwrap().attack, 0.08);
    }
}

/// Intersect the legal edge movement for the whole selection before changing any region.
pub(crate) fn trim_delta(
    song: &fframes::SampleArrangement,
    ids: &std::collections::BTreeSet<String>,
    left: bool,
    delta: f64,
    duration: f64,
    source: impl Fn(&str) -> Option<f64>,
) -> Result<f64, String> {
    if ids.is_empty() || !delta.is_finite() || song.selection_locked(ids, 0) {
        return Err("Select unlocked regions and enter a finite trim in seconds".into());
    }
    let mut result = delta;
    let mut count = 0;
    for r in song
        .tracks
        .iter()
        .flat_map(|t| &t.regions)
        .filter(|r| ids.contains(&r.id))
    {
        count += 1;
        let rate = f64::from(r.mix.rate);
        let offset = f64::from(r.mix.offset);
        let available = if left != r.mix.reverse {
            offset / rate
        } else {
            (source(&r.sample).ok_or("Relink the sample before trimming")? - offset) / rate
                - r.duration
        };
        let shrink = (r.duration - 0.0001).max(0.);
        result = if left {
            result.clamp(-available.max(0.).min(r.start), shrink)
        } else {
            result.clamp(
                -shrink,
                available.min(duration - r.start - r.duration).max(0.),
            )
        };
    }
    if count != ids.len() {
        return Err("Selection changed".into());
    }
    Ok(result)
}

pub(crate) fn trim(r: &mut SampleRegion, left: bool, delta: f64) {
    let skipped = if left {
        r.start += delta;
        delta
    } else {
        -delta
    };
    r.duration -= skipped;
    r.sync_slice();
    if left != r.mix.reverse {
        r.mix.offset = (f64::from(r.mix.offset) + skipped * f64::from(r.mix.rate)).max(0.) as f32;
    }
}

#[test]
fn trim_preserves_source_at_opposite_edge() {
    let mut r = fframes::SampleRegion {
        id: "hit".into(),
        sample: "kick".into(),
        start: 1.,
        duration: 2.,
        mix: Default::default(),
    };
    r.mix.rate = 2.;
    trim(&mut r, true, 0.25);
    assert_eq!((r.start, r.duration, r.mix.offset), (1.25, 1.75, 0.5));
    r.mix.reverse = true;
    trim(&mut r, false, -0.25);
    assert_eq!((r.start, r.duration, r.mix.offset), (1.25, 1.5, 1.));
    trim(&mut r, true, -0.25);
    assert_eq!((r.start, r.duration, r.mix.offset), (1., 1.75, 1.));
}

/// Validate native effect values against the same bounds as an Inspector edit.
pub(crate) fn replace_effects(
    r: &mut SampleRegion,
    fx: Vec<Effect>,
    seconds: f64,
) -> Result<(), String> {
    r.mix.effects = fx;
    for i in 0..r.mix.effects.len() {
        for &label in effect_info(&r.mix.effects[i]).1 {
            let v = *effect_param(&mut r.mix.effects[i], label).ok_or("Unknown effect field")?;
            Property::EffectParam(i, label).apply(r, &v.to_string(), "", seconds)?;
        }
    }
    Ok(())
}
