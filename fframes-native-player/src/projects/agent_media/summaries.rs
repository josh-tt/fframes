//! Compact whole-source evidence shared by placement reads and composition search.
use super::{MediaDraft, Source, Value, json};
use crate::projects::{derived_features, derived_tags::AutoTags, harmonic::SummaryReader};
use std::collections::HashMap;

pub(crate) struct Readers {
    harmony: Option<SummaryReader>,
    tags: Option<AutoTags>,
}
impl Readers {
    fn open(prefs: &std::path::Path) -> Self {
        Self {
            harmony: SummaryReader::open(prefs),
            tags: AutoTags::open(prefs),
        }
    }
}

fn compact(
    row: &Value,
    details: bool,
    rhythm: bool,
    jit: Option<Value>,
    tags: Option<Value>,
) -> Option<Value> {
    let m = &row["measurements"];
    let derived = &row["derived"];
    let grid = &derived["rhythm"];
    let mut values = Vec::with_capacity(9);
    for key in [
        "maximum_frame_loudness_db",
        "mean_centroid_hz",
        "onset_count",
    ] {
        let number = m[key].as_f64().filter(|_| details);
        values.push(json!(number.map(|x| x.round() as i64)));
    }
    let bpm = grid["bpm"].as_f64().filter(|_| rhythm);
    values.push(match bpm {
        Some(n) if n.fract() == 0. => json!(n as i64),
        _ => json!(bpm),
    });
    values.push(json!(grid["accents"][0].as_str().filter(|_| rhythm)));
    values.push(json!(derived["estimated_key"].as_str().filter(|_| details)));
    values.push(jit.unwrap_or_default());
    values.push(tags.unwrap_or_default());
    let feel = &grid["feel"];
    if rhythm && let (Some(label), Some(unit)) = (feel["label"].as_str(), feel["unit"].as_str()) {
        let mut name = format!("{label} {unit}");
        if let Some(n) = feel["swing_percent"].as_u64() {
            name.push_str(&format!(" {n}%"));
        }
        values.push(json!(name));
    }
    while values.last().is_some_and(Value::is_null) {
        values.pop();
    }
    (!values.is_empty()).then_some(Value::Array(values))
}

impl MediaDraft {
    pub(crate) fn summary_reader(&self) -> Option<Readers> {
        if !self.settings.search_metadata {
            return None;
        }
        Some(Readers::open(&self.bound_workspace().ok()?.prefs))
    }

    pub(crate) fn sound_summary(
        &self,
        row: &Value,
        source: &Source,
        reader: Option<&Readers>,
    ) -> Option<Value> {
        compact(
            row,
            self.settings.search_metadata,
            self.settings.rhythm,
            reader.and_then(|db| db.harmony.as_ref()?.library(&self.catalog, source)),
            reader.and_then(|db| db.tags.as_ref()?.summary(&self.catalog, source)),
        )
    }

    pub(crate) fn summarize_regions(&self, rows: &mut [Value]) {
        let details = self.settings.project_details;
        let rhythm = self.settings.rhythm;
        if rows.is_empty() || !(details || rhythm) {
            return;
        }
        let Ok(w) = self.bound_workspace() else {
            return;
        };
        let db = derived_features::open(&w);
        let readers = details.then(|| Readers::open(&w.prefs));
        let harmony = readers.as_ref().and_then(|r| r.harmony.as_ref());
        let mut assets: HashMap<_, _> = self
            .doc
            .assets
            .iter()
            .map(|a| (a.name.as_str(), a))
            .collect();
        for row in rows {
            let Some(asset) = row["region"]["sample"]
                .as_str()
                .and_then(|name| assets.remove(name))
            else {
                continue;
            };
            let file = self
                .staged
                .iter()
                .find(|(_, a, _)| a.id == asset.id)
                .map(|(tmp, _, _)| tmp.path().to_owned())
                .unwrap_or_else(|| self.root.join(&asset.path));
            let mut tags = None;
            let mut jit = harmony.and_then(|reader| reader.project(&file));
            let mut extra = json!({});
            if asset.processing.is_some() {
                if details
                    && let Some(cache) = &w.render_analysis
                    && let Ok(data) = cache.read_detail(&file, false)
                {
                    derived_features::render(&data, &mut extra);
                }
            } else if let Some(origin) = &asset.origin {
                derived_features::attach(&w, db.as_ref(), origin, &mut extra, None);
                tags = readers
                    .as_ref()
                    .and_then(|r| r.tags.as_ref()?.summary(&self.catalog, origin));
                if jit.is_none() {
                    jit = harmony.and_then(|reader| reader.library(&self.catalog, origin));
                }
            }
            if let Some(summary) = compact(&extra, details, rhythm, jit, tags) {
                row["analysis"] = summary;
            }
        }
    }
}

#[test]
fn summary_preserves_field_positions_and_respects_agent_settings() {
    let row = json!({
        "measurements":{"maximum_frame_loudness_db":-12.4,"mean_centroid_hz":1024.1,"onset_count":3},
        "derived":{"estimated_key":"A minor","rhythm":{"bpm":122.0,"accents":["9000900090009000","0000000000000000"]}}
    });
    assert_eq!(
        compact(
            &row,
            true,
            true,
            Some(json!("A2-E4 Am")),
            Some(json!(["instrument.bass"]))
        ),
        Some(json!([
            -12,
            1024,
            3,
            122,
            "9000900090009000",
            "A minor",
            "A2-E4 Am",
            ["instrument.bass"]
        ]))
    );
    assert_eq!(
        compact(&row, false, true, None, None),
        Some(json!([null, null, null, 122, "9000900090009000"]))
    );
    assert_eq!(
        compact(&row, true, false, None, None),
        Some(json!([-12, 1024, 3, null, null, "A minor"]))
    );
    assert_eq!(compact(&json!({}), true, true, None, None), None);
    let mut with_feel = row;
    with_feel["derived"]["rhythm"]["feel"] = json!({"label":"triplet","unit":"8ths"});
    assert_eq!(
        compact(&with_feel, false, true, None, None).unwrap()[8],
        "triplet 8ths"
    );
    assert!(compact(&with_feel, false, false, None, None).is_none());
    with_feel["derived"]["rhythm"]["feel"] =
        json!({"label":"swung","unit":"16ths","swing_percent":60});
    assert_eq!(
        compact(&with_feel, true, true, None, None).unwrap()[8],
        "swung 16ths 60%"
    );
}
