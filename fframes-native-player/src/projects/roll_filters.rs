//! Text filters narrow the already scoped Roll candidates before acoustic ranking.
use super::{
    document::Result,
    file_metadata,
    library::{Catalog, Source},
    metadata_sources,
};
use fframes::media::audio_file_metadata::{AudioFileMetadata, read_audio_file_metadata};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{collections::BTreeSet, path::Path};

type Words = BTreeSet<String>;

/// Remove trailing take numbers and instrument roles, preserving the ordered kit name.
pub(super) fn family(name: &str) -> Option<String> {
    let stem = Path::new(name).file_stem()?.to_str()?;
    let mut words: Vec<_> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect();
    let original = words.len();
    while let Some(word) = words.last() {
        if word.parse::<u32>().is_ok()
            || word
                .strip_suffix("bpm")
                .is_some_and(|v| v.parse::<u32>().is_ok())
            || matches!(
                word.as_str(),
                "beat"
                    | "beats"
                    | "bass"
                    | "synth"
                    | "chord"
                    | "chords"
                    | "stabs"
                    | "stab"
                    | "lead"
                    | "pluck"
                    | "arp"
                    | "layers"
                    | "layer"
                    | "topper"
                    | "kick"
                    | "snare"
                    | "clap"
                    | "claps"
                    | "hat"
                    | "hats"
                    | "hi"
                    | "hihat"
                    | "drum"
                    | "drums"
                    | "pad"
                    | "pads"
                    | "ambient"
                    | "vocal"
                    | "chop"
                    | "loop"
                    | "fx"
                    | "fill"
                    | "percussion"
                    | "perc"
                    | "shaker"
                    | "piano"
                    | "guitar"
                    | "bells"
                    | "sweep"
            )
        {
            words.pop();
        } else {
            break;
        }
    }
    (!words.is_empty() && words.len() < original).then(|| words.join(" "))
}

/// Match the leaf name, including files directly inside a registered root.
pub(super) fn folder_name(catalog: &Catalog, source: &Source) -> Option<String> {
    let folder = match source.path.rsplit_once('/') {
        Some((parent, _)) => parent.rsplit('/').next()?,
        None => catalog
            .get(&source.library)
            .ok()?
            .root
            .file_name()?
            .to_str()?,
    };
    Some(folder.to_lowercase())
}

pub(super) fn filename_words(name: &str) -> Words {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    let mut words = Words::new();
    let mut instruments = Words::new();
    for word in tokens(stem) {
        let instrument = match word.as_str() {
            "kicks" | "kick" | "bd" | "bassdrum" => "kick",
            "snares" | "snare" | "sd" => "snare",
            "claps" | "clap" => "clap",
            "hat" | "hats" | "hihat" | "hh" => "hat",
            "bass" | "rim" | "tom" | "ride" | "crash" | "shaker" | "conga" | "piano" | "guitar"
            | "pad" | "vocal" | "pluck" => word.as_str(),
            _ => "",
        };
        if !instrument.is_empty() {
            instruments.insert(instrument.to_owned());
        }
        if word.len() > 1
            && !matches!(
                word.as_str(),
                "wav" | "loop" | "sample" | "take" | "bpm" | "one" | "shot" | "kit" | "drum"
            )
        {
            words.insert(word);
        }
    }
    if instruments.is_empty() {
        words
    } else {
        instruments
    }
}

// Track names are free text. Use the bundled tag vocabulary for instrument aliases,
// and keep literal Unicode words for names outside that vocabulary.
fn tokens(name: &str) -> Vec<String> {
    let mut split = String::with_capacity(name.len());
    let mut lower = false;
    for c in name.chars() {
        if lower && c.is_uppercase() {
            split.push(' ');
        }
        split.push(c);
        lower = c.is_lowercase();
    }
    split
        .split(|c: char| !c.is_alphabetic())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn role(words: &[String]) -> Option<&'static str> {
    use std::{collections::HashMap, sync::OnceLock};
    static ROLES: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    let roles = ROLES.get_or_init(|| {
        let mut map = HashMap::new();
        for term in super::derived_tags::menu_terms() {
            for label in std::iter::once(&term.display).chain(&term.aliases) {
                let key = tokens(label).concat();
                map.insert(format!("{key}s"), term.id.as_str());
                map.insert(key, term.id.as_str());
            }
        }
        for (word, id) in [
            ("hat", "instrument.hat"),
            ("hats", "instrument.hat"),
            ("closedhat", "articulation.closed_hat"),
            ("closedhats", "articulation.closed_hat"),
            ("chh", "articulation.closed_hat"),
            ("openhat", "articulation.open_hat"),
            ("openhats", "articulation.open_hat"),
            ("ohh", "articulation.open_hat"),
            ("sub", "instrument.bass"),
            ("subbass", "instrument.bass"),
            ("perc", "instrument.percussion"),
            ("drum", "instrument.drums"),
        ] {
            map.insert(word.into(), id);
        }
        map
    });
    // Prefer “closed hi-hat” over “hat”, and the last role in “Drums Kick”.
    for n in (1..=3.min(words.len())).rev() {
        for phrase in words.windows(n).rev() {
            if let Some(&id) = roles.get(&phrase.concat()) {
                return Some(id);
            }
        }
    }
    None
}

pub(super) struct TrackName {
    role: Option<&'static str>,
    literal: Words,
    tags: Option<super::derived_tags::Filter>,
}

impl TrackName {
    pub(super) fn new(name: &str, prefs: &Path, catalog: &Catalog) -> Result<Self> {
        let words = tokens(name);
        let role = role(&words);
        let literal: Words = words
            .into_iter()
            .filter(|s| {
                if role.is_some() {
                    return matches!(s.as_str(), "chop" | "chops");
                }
                !matches!(
                    s.as_str(),
                    "audio"
                        | "track"
                        | "layer"
                        | "main"
                        | "new"
                        | "sample"
                        | "untitled"
                        | "loop"
                        | "bpm"
                        | "take"
                )
            })
            .map(|s| if s == "chops" { "chop".into() } else { s })
            .collect();
        if role.is_none() && literal.is_empty() {
            return Err(format!(
                "Give “{name}” an instrument or sound name before rolling with Track Name"
            ));
        }
        let tags = role.and_then(|id| super::derived_tags::Filter::for_role(prefs, catalog, id));
        Ok(Self {
            role,
            literal,
            tags,
        })
    }

    pub(super) fn matches(&self, catalog: &Catalog, source: &Source) -> bool {
        let stem = Path::new(&source.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let file = tokens(stem);
        let folder = || tokens(&folder_name(catalog, source).unwrap_or_default());
        if !self.literal.is_empty() {
            let mut available = file.clone();
            available.extend(folder());
            if !self.literal.iter().all(|word| {
                available
                    .iter()
                    .any(|w| w == word || (word == "chop" && w == "chops"))
            }) {
                return false;
            }
        }
        let Some(wanted) = self.role else { return true };
        // A specific file label wins over a misleading folder or inferred tag.
        let file_role = role(&file);
        let mut found = file_role.or_else(|| role(&folder()));
        while let Some(id) = found {
            if id == wanted {
                return true;
            }
            found = super::derived_tags::menu_terms()
                .iter()
                .find(|t| t.id == id)
                .and_then(|t| t.parent.as_deref());
        }
        if file_role.is_some() {
            return false;
        }
        self.tags
            .as_ref()
            .is_some_and(|f| f.file(&source.library, &source.path, false))
    }
}

fn labels(words: &mut Words, value: &str) {
    for label in value.split([',', ';', '|']) {
        let label = label
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !label.is_empty() {
            words.insert(label);
        }
    }
}
fn descriptive(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "keywords"
            | "tag"
            | "tags"
            | "genre"
            | "genres"
            | "instrument"
            | "instruments"
            | "mood"
            | "moods"
            | "style"
            | "styles"
            | "category"
            | "subcategory"
            | "categories"
            | "character"
            | "descriptors"
            | "effects"
            | "timbre"
    )
}
fn embedded(words: &mut Words, metadata: &AudioFileMetadata) {
    for (key, value) in &metadata.tags {
        if descriptive(key) {
            labels(words, value);
        }
    }
    if let Some(a) = &metadata.apple {
        for label in &a.descriptors {
            labels(words, label);
        }
        for tag in a
            .tag_groups
            .values()
            .flatten()
            .filter(|t| !t.label.contains(" / ") && t.weight.is_none_or(|v| v > 0.))
        {
            labels(words, &tag.label);
        }
        for (key, value) in &a.loop_properties {
            if descriptive(key) {
                labels(words, value);
            }
        }
    }
}
pub(super) struct Tags {
    db: Connection,
    extra: metadata_sources::Store,
}
impl Tags {
    pub fn open(prefs: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(
            prefs.join("audio-file-metadata.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| e.to_string())?;
        db.execute_batch("BEGIN").map_err(|e| e.to_string())?;
        Ok(Self {
            db,
            extra: metadata_sources::Store::load(prefs)?,
        })
    }
    fn for_source(&self, catalog: &Catalog, source: &Source) -> Result<Words> {
        let mut words = Words::new();
        if let Some(stamp) = catalog
            .get(&source.library)
            .ok()
            .and_then(|l| l.file_stamps.as_ref()?.get(&source.path))
        {
            let mut q = self.db.prepare_cached("SELECT json_extract(data,'$.audio_file_metadata') FROM records WHERE library=? AND path=? AND stamp=? AND version=?").map_err(|e|e.to_string())?;
            let data: Option<String> = q
                .query_row(
                    params![
                        source.library,
                        source.path,
                        serde_json::to_string(stamp).map_err(|e| e.to_string())?,
                        file_metadata::READER_VERSION
                    ],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
                .flatten();
            if let Some(raw) = data {
                embedded(
                    &mut words,
                    &serde_json::from_str(&raw).map_err(|e| e.to_string())?,
                );
            }
        }
        if let Some(groups) = self.extra.get(&source.library, &source.path) {
            for fields in groups.values() {
                for (k, v) in fields {
                    if descriptive(k) {
                        labels(&mut words, v);
                    }
                }
            }
        }
        Ok(words)
    }
    pub fn narrow<'a>(
        &self,
        catalog: &Catalog,
        origin: Option<&Source>,
        file: &Path,
        choices: Vec<&'a Source>,
    ) -> Result<Vec<&'a Source>> {
        let mut reference = origin
            .map(|s| self.for_source(catalog, s))
            .transpose()?
            .unwrap_or_default();
        if reference.is_empty() {
            let (_, meta) = read_audio_file_metadata(file)?;
            embedded(&mut reference, &meta);
        }
        if reference.is_empty() {
            return Err("This sample has no descriptive tags for Roll".into());
        }
        let mut found = Vec::new();
        for s in choices {
            if !reference.is_disjoint(&self.for_source(catalog, s)?) {
                found.push(s);
            }
        }
        if found.is_empty() {
            return Err("No alternatives share a tag within the active Roll filters".into());
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn infer_family_and_leaf_folder_independently() {
        assert_eq!(
            family("A/Kicks/Digging Deep Kick 01.wav").as_deref(),
            Some("digging deep")
        );
        assert_eq!(
            family("B/Bass/DIGGING_DEEP_Synth_Bass_02_120bpm.wav").as_deref(),
            Some("digging deep")
        );
        assert_eq!(family("Kick 01.wav"), None);
        let leaf = |p: &str| {
            folder_name(
                &Catalog::default(),
                &Source {
                    library: "pack".into(),
                    path: p.into(),
                },
            )
        };
        assert_eq!(leaf("A/Kicks/one.wav").as_deref(), Some("kicks"));
        assert_eq!(leaf("A/Kicks/one.wav"), leaf("B/KICKS/two.wav"));
        assert_ne!(leaf("A/Kicks/one.wav"), leaf("B/Kicks/Sub/two.wav"));
    }
    use super::*;

    #[test]
    fn track_name_matches_roles_and_literal_unicode_in_scope() {
        let catalog = Catalog::default();
        let dir = tempfile::tempdir().unwrap();
        let filter = |name| TrackName::new(name, dir.path(), &catalog);
        let matches = |name, path: &str| {
            filter(name).unwrap().matches(
                &catalog,
                &Source {
                    library: "test".into(),
                    path: path.into(),
                },
            )
        };
        assert!(matches("Foundation Kick 02", "BD_07.wav"));
        assert!(matches("Foundation Kick", "Kicks/01.wav"));
        assert!(!matches("Foundation Kick", "Kicks/Snare.wav"));
        assert!(matches("Closed Hats", "CHH_01.wav"));
        assert!(!matches("Closed Hats", "Open Hi-Hat.wav"));
        assert!(matches("Rolling Sub Bass", "SynthBass_02.wav"));
        assert!(matches("Atmospheric Pads", "Synth Pad.wav"));
        assert!(matches("Vocal Chops", "Vocals/Chop 22.wav"));
        assert!(!matches("Vocal Chops", "Vocal 01.wav"));
        assert!(matches("太鼓 12", "太鼓/01.wav"));
        assert!(!matches("太鼓 12", "Kick 12.wav"));
        assert!(filter("Audio 01").is_err());
    }

    #[test]
    fn pack_name_and_take_number_do_not_override_the_instrument() {
        let reference = filename_words("Kick_1_808Flex.aif");
        assert!(!reference.is_disjoint(&filename_words("Drum Kit Kick 02.wav")));
        assert!(reference.is_disjoint(&filename_words("Clap_1_808Flex.aif")));
        assert!(filename_words("fx/01.aif").is_empty());
    }

    #[test]
    fn descriptive_tags_ignore_title_artist_and_tempo() {
        let metadata = AudioFileMetadata {
            tags: [
                ("genre", "Dub Techno"),
                ("keywords", "Dark; Distorted"),
                ("title", "Kick"),
                ("bpm", "146"),
                ("artist", "Artist"),
            ]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into(),
            ..Default::default()
        };
        let mut tags = Words::new();
        embedded(&mut tags, &metadata);
        assert_eq!(
            tags,
            ["dark", "distorted", "dub techno"]
                .map(str::to_owned)
                .into()
        );
    }
}
