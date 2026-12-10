//! Only successful tool results issue citations. Tokens are scoped to one saved turn.
use super::*;
use crate::projects::library::Source;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Citation {
    pub label: String,
    pub source: Option<Source>,
    pub asset_id: Option<String>,
    pub folder: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) planned: Option<PlannedSample>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct PlannedSample {
    pub stamp: crate::projects::agent_media::FileStamp,
    pub bpm: Option<f64>,
    pub preferred_bpm: Option<f64>,
}

impl Draft {
    pub fn cite_result(&mut self, tool: &str, result: &mut Value) {
        fn issue(
            d: &mut Draft,
            row: &mut Value,
            folder: bool,
            selection: Option<(Option<f64>, Option<f64>)>,
        ) {
            let source = row
                .get("origin")
                .or_else(|| row.get("library").map(|_| &*row))
                .and_then(|v| serde_json::from_value::<Source>(v.clone()).ok());
            let asset_id = row["asset_id"].as_str().map(str::to_owned);
            let label = row["name"]
                .as_str()
                .or(row["label"].as_str())
                .or_else(|| source.as_ref()?.path.rsplit('/').next());
            let Some(label) = label else { return };
            if source.is_none() && asset_id.is_none() {
                return;
            }
            // Short references are easy to reproduce. The lookup still binds the full source identity.
            let mut sequence = d.citations.len() + 1;
            let token = loop {
                let key = format!("t{}s{}", d.citation_turn, sequence);
                if !d.citations.contains_key(&key) {
                    break key;
                }
                sequence += 1;
            };
            let planned = selection.and_then(|(bpm, preferred_bpm)| {
                Some(PlannedSample {
                    stamp: d.media.as_ref()?.indexed_stamp(source.as_ref()?)?,
                    bpm,
                    preferred_bpm,
                })
            });
            d.citations.insert(
                token.clone(),
                Citation {
                    planned,
                    label: label.into(),
                    source,
                    asset_id,
                    folder,
                    interval: row.get("interval").cloned(),
                },
            );
            row["citation"] = json!(format!("{{{{ref:{token}}}}}"));
        }
        if matches!(
            tool,
            "search_library_samples" | "get_library_matches" | "find_compatible_sounds"
        ) && result["batched"] == true
        {
            for page in result["results"].as_array_mut().into_iter().flatten() {
                if page["results"].is_array() {
                    self.cite_result(tool, page);
                }
            }
            return;
        }
        match tool {
            "find_compatible_sounds" => {
                let mut sources = BTreeMap::new();
                for row in result["results"].as_array().into_iter().flatten() {
                    let Some(id) = row[0].as_u64() else { continue };
                    let Some((source, bpm, preferred)) = self.sound_identity(id as usize) else {
                        continue;
                    };
                    let mut item = json!(source);
                    issue(self, &mut item, false, Some((bpm, preferred)));
                    sources.insert(id, json!({"pack":source.path.split_once('/').map(|v|v.0),"citation":item["citation"]}));
                }
                result["sources"] = json!(sources);
            }
            "get_agent_activity" => {
                for row in result["value"]["rows"].as_array_mut().into_iter().flatten() {
                    let Some(fields) = row.as_object_mut() else {
                        continue;
                    };
                    fields.remove("token");
                    let referenced = fields.remove("reference").is_some();
                    if referenced {
                        issue(self, &mut row["result"], false, None);
                    }
                    super::activity::compact_for_agent(row);
                }
            }
            "get_project_asset_analysis"
            | "get_project_asset_metadata"
            | "get_library_sample_metadata"
            | "get_library_sample_analysis"
            | "import_library_sample" => {
                if let Some(rows) = result.get_mut("results").and_then(Value::as_array_mut) {
                    for row in rows {
                        issue(self, row, false, None);
                    }
                } else {
                    issue(self, result, false, None);
                }
            }
            "get_library_matches" => {
                for row in result["results"].as_array_mut().into_iter().flatten() {
                    row["origin"] = row["interval"]["source"].clone();
                    issue(self, row, false, None);
                }
            }
            "list_project_assets" | "list_library_folders" | "search_library_samples" => {
                let rows = if tool == "search_library_samples"
                    || (tool == "list_library_folders" && result.is_object())
                {
                    result["results"].as_array_mut()
                } else {
                    result.as_array_mut()
                };
                for row in rows.into_iter().flatten() {
                    issue(
                        self,
                        row,
                        tool == "list_library_folders",
                        (tool == "search_library_samples").then_some((None, None)),
                    );
                }
            }
            _ => (),
        }
    }
}
