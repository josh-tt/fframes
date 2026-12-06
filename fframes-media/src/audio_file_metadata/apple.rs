//! Embedded Apple Loop properties and authored tag assignments. Never consults a catalog.
use plist::Value;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Cursor, Read, Seek, SeekFrom},
    path::Path,
};

pub(super) const MAX_BYTES: u64 = 1024 * 1024;
const PROPERTIES: [u8; 16] = 0x29819273b5bf4aefb78d62d1ef90bb2cu128.to_be_bytes();
const TAG_ARCHIVE: [u8; 16] = 0x04072018170720160508198106101980u128.to_be_bytes();

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct AppleMetadata {
    pub loop_properties: BTreeMap<String, String>,
    pub descriptors: Vec<String>,
    pub tag_groups: BTreeMap<String, Vec<AppleTag>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppleTag {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
}
impl AppleMetadata {
    pub fn matches(&self, lowercase_query: &str) -> bool {
        self.loop_properties
            .values()
            .chain(&self.descriptors)
            .chain(self.tag_groups.values().flatten().map(|t| &t.label))
            .any(|s| s.to_lowercase().contains(lowercase_query))
    }
}

fn properties(b: &[u8], out: &mut Option<AppleMetadata>) -> Option<()> {
    let count = u32::from_be_bytes(b.get(..4)?.try_into().ok()?);
    if count > 128 {
        return None;
    }
    let mut fields = b[4..].split_inclusive(|x| *x == 0);
    let mut pairs = Vec::new();
    for _ in 0..count {
        let mut next = || {
            std::str::from_utf8(fields.next()?.strip_suffix(&[0])?)
                .ok()
                .filter(|s| s.len() <= 4096)
        };
        pairs.push((next()?, next()?));
    }
    for (k, v) in pairs {
        if v.is_empty() {
            continue;
        }
        match k {
            "descriptors" => {
                out.get_or_insert_with(Default::default).descriptors = v
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
            "category" | "subcategory" | "genre" | "key signature" | "key type"
            | "time signature" | "beat count" => {
                out.get_or_insert_with(Default::default)
                    .loop_properties
                    .insert(k.replace(' ', "_"), v.into());
            }
            _ => {}
        }
    }
    Some(())
}

pub(super) fn read_caf(path: &Path, out: &mut Option<AppleMetadata>) -> io::Result<()> {
    let mut f = File::open(path)?;
    let end = f.metadata()?.len();
    let mut head = [0; 8];
    f.read_exact(&mut head)?;
    if &head[..6] != b"caff\0\x01" {
        return Ok(());
    }
    for _ in 0..4096 {
        if end.saturating_sub(f.stream_position()?) < 12 {
            break;
        }
        let mut h = [0; 12];
        f.read_exact(&mut h)?;
        let n = u64::from_be_bytes(h[4..].try_into().unwrap());
        let pos = f.stream_position()?;
        if n > end - pos {
            break;
        }
        if &h[..4] == b"uuid" && (16..=MAX_BYTES).contains(&n) {
            let mut id = [0; 16];
            f.read_exact(&mut id)?;
            if id == PROPERTIES || id == TAG_ARCHIVE {
                let mut b = vec![0; n as usize - 16];
                f.read_exact(&mut b)?;
                if id == PROPERTIES {
                    properties(&b, out);
                } else {
                    read_archive(&b, out);
                }
            }
        }
        f.seek(SeekFrom::Start(pos + n))?;
    }
    Ok(())
}

struct Archive<'a>(&'a [Value]);
impl<'a> Archive<'a> {
    fn resolve(&self, v: &Value) -> Option<&'a Value> {
        self.0.get(usize::try_from(v.as_uid()?.get()).ok()?)
    }
    fn pairs<'b>(
        &'b self,
        v: &'b Value,
    ) -> Option<impl Iterator<Item = (&'a str, &'a Value)> + 'b> {
        let d = v.as_dictionary()?;
        let keys = d.get("NS.keys")?.as_array()?;
        let vals = d.get("NS.objects")?.as_array()?;
        if keys.len() != vals.len() || keys.len() > 1024 {
            return None;
        }
        Some(
            keys.iter()
                .zip(vals)
                .filter_map(move |(k, v)| Some((self.resolve(k)?.as_string()?, self.resolve(v)?))),
        )
    }
    fn field(&self, v: &Value, k: &str) -> Option<&'a Value> {
        self.pairs(v)?.find(|(key, _)| *key == k).map(|(_, v)| v)
    }
}
pub(super) fn read_archive(b: &[u8], out: &mut Option<AppleMetadata>) -> Option<()> {
    if !b.starts_with(b"bplist00") {
        return None;
    }
    let plist = Value::from_reader(Cursor::new(b)).ok()?;
    let d = plist.as_dictionary()?;
    let a = Archive(d.get("$objects")?.as_array()?);
    let root = a.resolve(d.get("$top")?.as_dictionary()?.get("rootDict")?)?;
    let mut remaining = 1024;
    for (group, array) in a.pairs(a.field(root, "Taggings")?)? {
        let Some(items) = array
            .as_dictionary()
            .and_then(|d| d.get("NS.objects"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for tag in items.iter().take(1024).filter_map(|v| a.resolve(v)) {
            if remaining == 0 {
                return Some(());
            }
            remaining -= 1;
            let Some(v) = a.field(tag, "MASKTagLabel") else {
                continue;
            };
            let Some(label) = v
                .as_string()
                .or_else(|| v.as_dictionary()?.get("NS.string")?.as_string())
            else {
                continue;
            };
            if label.is_empty() || label.len() > 4096 || group.len() > 256 {
                continue;
            }
            let weight = a
                .field(tag, "MASKTagWeight")
                .and_then(Value::as_real)
                .filter(|v| v.is_finite());
            out.get_or_insert_with(Default::default)
                .tag_groups
                .entry(group.into())
                .or_default()
                .push(AppleTag {
                    label: label.into(),
                    weight,
                });
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_groups_are_resolved_by_reference() {
        let mut apple = None;
        read_archive(
            include_bytes!("../../tests/fixtures/apple-tags.bplist"),
            &mut apple,
        )
        .unwrap();
        let a = apple.unwrap();
        assert_eq!(a.tag_groups["Effects"][0].weight, Some(0.5));
        assert!(a.matches("test effect"));
        assert!(!a.matches("unreferenced"));
    }

    #[test]
    fn loop_properties_require_complete_pairs() {
        let mut apple = None;
        assert!(properties(b"\0\0\0\x02genre\0House\0key type\0", &mut apple).is_none());
        assert!(apple.is_none());
        properties(
            b"\0\0\0\x02genre\0House\0descriptors\0Dark, Electric\0",
            &mut apple,
        )
        .unwrap();
        let a = apple.unwrap();
        assert_eq!(a.descriptors, ["Dark", "Electric"]);
        assert_eq!(a.loop_properties["genre"], "House");
    }

    #[test]
    fn caf_file_readback_keeps_apple_fields_separate() {
        let (_, m) = super::super::read_audio_file_metadata(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/apple-loop.caf"),
        )
        .unwrap();
        assert!(m.broadcast_wave.is_empty());
        let a = m.apple.unwrap();
        assert!(a.matches("test dark"));
        assert_eq!(a.loop_properties["beat_count"], "8");
    }

    #[test]
    #[ignore = "requires locally installed Logic samples, set FFRAMES_LOGIC_BUNDLE"]
    fn installed_logic_files() {
        let bundle = std::path::PathBuf::from(std::env::var_os("FFRAMES_LOGIC_BUNDLE").unwrap());
        let read = |p: &str| {
            super::super::read_audio_file_metadata(&bundle.join(p))
                .unwrap()
                .1
                .apple
        };
        let bass = read("Apple Loops/z_Legacy/03 Dubstep/Phantom Pulse Bass.caf").unwrap();
        assert_eq!(bass.loop_properties["beat_count"], "8");
        assert!(bass.matches("dark"));
        let flute = read("Apple Loops/Session Player/Remember the Day Synth Flute.caf").unwrap();
        assert!(!flute.tag_groups.is_empty());
        assert_eq!(flute.loop_properties["time_signature"], "4/4");
        let kick = read(
            "Samples/Drums & Percussion/Electronic Drums/Super Solid Kit/Kick 3 - Super Solid.wav",
        )
        .unwrap();
        assert!(kick.tag_groups["Source"].iter().any(|t| t.label == "Kick"));
        assert!(
            kick.tag_groups["Effects"]
                .iter()
                .any(|t| t.label == "Distortion")
        );
        assert!(
            read("Samples/Drums & Percussion/Electronic Drums/Topaz Kit/Kick_3_Topaz.wav")
                .is_none()
        );
    }
}
