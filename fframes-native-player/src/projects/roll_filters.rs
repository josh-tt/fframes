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
    let mut split = String::new();
    let mut lower = false;
    for c in stem.chars() {
        if lower && c.is_uppercase() {
            split.push(' ');
        }
        split.push(c);
        lower = c.is_lowercase();
    }
    let mut words = Words::new();
    let mut instruments = Words::new();
    for word in split
        .split(|c: char| !c.is_alphabetic())
        .map(str::to_lowercase)
    {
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
