//! Bounded, project-local evidence from the provider bridge. Never replay a saved call.
use super::{Chat, Citation, Turn};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 25 * 1024 * 1024;
const TURN_LIMIT: usize = 2 * 1024 * 1024;
const CUT: &str = "… [truncated]";

#[derive(Default, Serialize, Deserialize)]
pub struct Record {
    calls: Vec<Call>,
    results: Vec<Value>,
    #[serde(default)]
    truncated: bool,
    #[serde(skip)]
    seen: HashMap<Value, usize>,
    #[serde(skip)]
    bytes: usize,
}
#[derive(Serialize, Deserialize)]
struct Call {
    tool: String,
    args: Value,
    result: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gap_ms: Option<u64>,
    failed: bool,
}
fn safe_text(s: &str) -> String {
    if s.len() > 512 {
        return CUT.into();
    }
    let low = s.to_ascii_lowercase();
    if s.split(['(', '[', '{', '=', ':', '\n', '\t'])
        .any(|part| part.starts_with('/'))
        || s.contains("\\")
        || s.contains(":/")
        || s.contains(" /")
        || s.contains("=/")
        || s.contains("\"/")
        || s.contains("'/")
        || s.contains("~/")
        || [
            "bearer ",
            "token=",
            "password=",
            "sk-proj-",
            "api_key=",
            "data:audio",
        ]
        .iter()
        .any(|v| low.contains(v))
    {
        return "[redacted]".into();
    }
    s.to_owned()
}
fn clean(v: &Value, depth: usize, left: &mut usize) -> Value {
    if depth > 9 || *left == 0 {
        return json!(CUT);
    }
    *left -= 1;
    match v {
        Value::Object(map) => {
            let mut out = json!({});
            for (key, value) in map {
                if *left == 0 {
                    out["truncated"] = json!(true);
                    break;
                }
                let k = key.to_ascii_lowercase();
                if [
                    "password",
                    "secret",
                    "credential",
                    "token",
                    "api_key",
                    "apikey",
                    "authorization",
                    "base64",
                    "blob",
                    "bytes",
                    "raw_state",
                    "plugin_state",
                    "waveform",
                    "samples_pcm",
                    "citation",
                    "cookie",
                    "private_key",
                ]
                .iter()
                .any(|s| k.contains(s))
                    || matches!(
                        k.as_str(),
                        "state" | "pcm" | "audio" | "binary" | "samples" | "data" | "headers"
                    )
                {
                    continue;
                }
                out[safe_text(key)] = clean(value, depth + 1, left);
            }
            out
        }
        Value::Array(a) => {
            let mut out = vec![];
            for value in a.iter().take(100) {
                if *left == 0 {
                    break;
                }
                out.push(clean(value, depth + 1, left));
            }
            if out.len() < a.len() {
                out.push(json!(CUT))
            }
            Value::Array(out)
        }
        Value::String(s) => json!(safe_text(s)),
        _ => v.clone(),
    }
}
pub(super) fn failure(message: &str) -> String {
    safe_text(message)
}
impl Record {
    #[cfg(test)]
    pub(super) fn push(
        &mut self,
        tool: &str,
        args: &Value,
        result: &Result<Value, String>,
        ms: impl Into<Option<u64>>,
    ) {
        self.push_timed(tool, args, result, ms.into(), None)
    }
    pub(super) fn push_timed(
        &mut self,
        tool: &str,
        args: &Value,
        result: &Result<Value, String>,
        ms: Option<u64>,
        start_ms: Option<u64>,
    ) {
        if self.truncated {
            return;
        }
        let args = if args.is_object() {
            clean(args, 0, &mut 512)
        } else {
            json!({})
        };
        let value = match result {
            Err(e) => json!({"error":safe_text(e)}),
            Ok(_) if tool == "get_agent_activity" => json!({"retrieved":true}),
            // Keep individual hits addressable in history, even when the live
            // response groups them by query or match job.
            Ok(v)
                if matches!(tool, "search_library_samples" | "get_library_matches")
                    && v["batched"] == true =>
            {
                let mut rows = Vec::new();
                let mut pages = Vec::new();
                for (i, page) in v["results"].as_array().into_iter().flatten().enumerate() {
                    let mut info = json!({"request_index":i});
                    for key in ["id", "status", "processed", "offset", "total", "error"] {
                        if let Some(value) = page.get(key) {
                            info[key] = clean(value, 0, &mut 16);
                        }
                    }
                    pages.push(info);
                    for hit in page["results"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(100 - rows.len())
                    {
                        let mut row = clean(hit, 0, &mut 100);
                        if row.is_object() {
                            row["request_index"] = json!(i);
                        }
                        rows.push(row);
                    }
                }
                json!({"pages":pages,"results":rows})
            }
            Ok(v) if tool == "list_library_folders" && v["results"].is_array() => {
                let rows: Vec<_> = v["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .take(500)
                    .map(|r| clean(r, 0, &mut 16))
                    .collect();
                json!({"results":rows,"total":v["total"],"next_offset":v["next_offset"]})
            }
            Ok(v) if tool == "search_library_samples" => {
                let mut summary = json!({"total":v["total"],"offset":v["offset"],"pool":clean(&v["pool"],0,&mut 128)});
                summary["results"] = Value::Array(
                    v["results"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(100)
                        .map(|row| clean(row, 0, &mut 100))
                        .collect(),
                );
                summary
            }
            Ok(v) => clean(v, 0, &mut 512),
        };
        let index = self.seen.get(&value).copied().unwrap_or(self.results.len());
        let call = Call {
            tool: safe_text(tool),
            args,
            result: index,
            ms,
            start_ms,
            gap_ms: start_ms.and_then(|start| {
                let end = match self.calls.last() {
                    Some(last) => last.start_ms?.saturating_add(last.ms?),
                    None => 0,
                };
                Some(start.saturating_sub(end))
            }),
            failed: result.is_err(),
        };
        self.bytes += serde_json::to_vec(&call).unwrap_or_default().len() + 2;
        if index == self.results.len() {
            self.bytes += serde_json::to_vec(&value).unwrap_or_default().len() + 1
        }
        if self.bytes > TURN_LIMIT - 1024 {
            self.truncated = true;
            return;
        }
        if index == self.results.len() {
            self.seen.insert(value.clone(), index);
            self.results.push(value)
        }
        self.calls.push(call);
    }
    pub(super) fn save(&self, dir: &Path, id: &str) -> Result<(), String> {
        if self.calls.is_empty() {
            return Ok(());
        }
        let path = file(dir, id)?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        super::atomic(&path, &bytes)?;
        prune(dir, LIMIT)
    }
    fn load(dir: &Path, id: &str) -> Option<Self> {
        let path = file(dir, id).ok()?;
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > TURN_LIMIT as u64 {
            return None;
        }
        let r: Self = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        r.calls
            .iter()
            .all(|c| {
                c.result < r.results.len()
                    && c.args.is_object()
                    && (!c.failed || r.results[c.result]["error"].is_string())
            })
            .then_some(r)
    }
}
fn file(dir: &Path, id: &str) -> Result<PathBuf, String> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) || dir.is_symlink() {
        return Err("Invalid activity location".into());
    }
    Ok(dir.join(format!("{id}.v1.json")))
}
fn prune(dir: &Path, limit: u64) -> Result<(), String> {
    let mut files = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let path = file(dir, name.to_str()?.strip_suffix(".v1.json")?).ok()?;
            let m = path.symlink_metadata().ok()?;
            m.is_file().then_some((m.modified().ok()?, path, m.len()))
        })
        .collect::<Vec<_>>();
    files.sort_unstable();
    let mut size = files.iter().map(|f| f.2).sum::<u64>();
    for (_, path, n) in files {
        if size <= limit {
            break;
        }
        fs::remove_file(path).map_err(|e| e.to_string())?;
        size -= n;
    }
    Ok(())
}
fn category(tool: &str) -> &'static str {
    match tool {
        "search_library_samples"
        | "get_library_matches"
        | "list_library_folders"
        | "list_project_assets" => "search",
        "import_library_sample" => "import",
        "place_sample_regions" | "batch_edit_regions" => "placement",
        _ if tool.contains("metadata")
            || tool.contains("analysis")
            || tool.starts_with("analyze_")
            || tool.starts_with("inspect_") =>
        {
            "inspection"
        }
        _ if tool.starts_with("get_") || tool.starts_with("list_") => "read",
        _ => "other",
    }
}
fn items<'a>(c: &Call, v: &'a Value) -> &'a [Value] {
    let rows = match c.tool.as_str() {
        "list_library_folders" if v.is_object() => v["results"].as_array(),
        "search_library_samples" | "get_library_matches" => v["results"].as_array(),
        "place_sample_regions" | "batch_edit_regions" => v["region_ids"].as_array(),
        _ => v.as_array(),
    };
    rows.filter(|r| !r.is_empty())
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(v))
}
fn citation(tool: &str, v: &Value) -> Option<Citation> {
    if !matches!(
        tool,
        "search_library_samples"
            | "get_library_sample_metadata"
            | "get_library_sample_analysis"
            | "import_library_sample"
            | "list_project_assets"
            | "get_project_asset_metadata"
            | "get_project_asset_analysis"
            | "get_library_matches"
    ) {
        return None;
    }
    let source: Option<crate::projects::library::Source> =
        serde_json::from_value(v.get("origin").unwrap_or(v).clone()).ok();
    let asset_id = v["asset_id"].as_str().map(str::to_owned);
    if source.is_none() && asset_id.is_none() {
        return None;
    }
    let label = v["name"]
        .as_str()
        .or_else(|| source.as_ref()?.path.rsplit('/').next())?
        .to_string();
    Some(Citation {
        label,
        source,
        asset_id,
        folder: false,
        interval: v.get("interval").cloned(),
        planned: None,
    })
}
impl Chat {
    fn activity_dir(&self) -> PathBuf {
        self.path.with_file_name("AgentActivity")
    }
    pub(crate) fn activity_citation(&self, turn: &str, token: &str) -> Option<Citation> {
        let (i, j) = token.strip_prefix("act")?.split_once('_')?;
        let r = Record::load(&self.activity_dir(), turn)?;
        let c = r.calls.get(i.parse::<usize>().ok()?)?;
        citation(
            &c.tool,
            items(c, &r.results[c.result]).get(j.parse::<usize>().ok()?)?,
        )
    }
    pub(crate) fn activity(&self, query: &crate::session::SessionCommand) -> Result<Value, String> {
        let crate::session::SessionCommand::GetAgentActivity {
            turn_id,
            tool,
            category: category_filter,
            sample,
            group,
            offset,
            details,
        } = query
        else {
            return Err("Expected activity query".into());
        };
        let (turn, tool, category_filter, group, offset, details) = (
            turn_id.as_deref(),
            tool.as_deref(),
            category_filter.as_deref(),
            *group,
            *offset,
            *details,
        );
        let sample = sample.as_deref().map(str::to_lowercase);
        for t in self.history.turns.iter().rev().filter(|t| {
            t.recorded
                && turn.is_none_or(|id| id == t.id)
                && !matches!(t.status.as_str(), "running" | "queued")
        }) {
            if turn.is_none()
                && !t
                    .activity
                    .iter()
                    .any(|s| !s.starts_with("get_agent_activity"))
            {
                continue;
            }
            if !t.activity.iter().any(|entry| {
                let n = entry.split(" ·").next().unwrap_or("");
                tool.is_none_or(|f| n == f) && category_filter.is_none_or(|f| category(n) == f)
            }) && turn.is_none()
            {
                continue;
            }
            let Some(r) = Record::load(&self.activity_dir(), &t.id) else {
                if turn.is_some() {
                    break;
                }
                continue;
            };
            // A placement refers to an asset ID. Resolve the name from this turn's
            // imports or project listing, even if the asset has since been undone.
            let mut asset_names = HashMap::new();
            for c in &r.calls {
                if matches!(
                    c.tool.as_str(),
                    "import_library_sample" | "list_project_assets"
                ) {
                    for item in items(c, &r.results[c.result]) {
                        if let (Some(id), Some(name)) =
                            (item["asset_id"].as_str(), item["name"].as_str())
                        {
                            asset_names.insert(id, name);
                        }
                    }
                }
            }
            let mut groups: Vec<Value> = vec![];
            let mut rows = Vec::new();
            let mut total = 0usize;
            let mut first = 0;
            for (i, c) in r.calls.iter().enumerate() {
                if i == 0
                    || c.failed
                    || r.calls[i - 1].failed
                    || r.calls[i - 1].tool != c.tool
                    || c.tool == "search_library_samples"
                {
                    first = i
                }
                if group.is_some_and(|g| g != first)
                    || tool.is_some_and(|n| n != c.tool)
                    || category_filter.is_some_and(|n| n != category(&c.tool))
                {
                    continue;
                }
                let result = &r.results[c.result];
                let asset_name = c.args["asset_id"]
                    .as_str()
                    .and_then(|id| asset_names.get(id).copied());
                let mut count = 0;
                let empty = result.as_array().is_some_and(Vec::is_empty)
                    || result["results"].as_array().is_some_and(Vec::is_empty);
                for (j, item) in items(c, result).iter().enumerate() {
                    if let Some(q) = &sample
                        && !asset_name.is_some_and(|name| name.to_lowercase().contains(q))
                        && ![
                            &item["name"],
                            &item["path"],
                            &item["origin"]["path"],
                            &item["asset_id"],
                            &c.args["source"]["path"],
                            &c.args["asset_id"],
                        ]
                        .iter()
                        .any(|v| v.as_str().is_some_and(|s| s.to_lowercase().contains(q)))
                    {
                        continue;
                    }
                    count += 1;
                    total += 1;
                    if !(details || group.is_some()) || total <= offset || rows.len() >= 10 {
                        continue;
                    }
                    let mut row = json!({"call":i,"tool":c.tool,"ms":c.ms,"start_ms":c.start_ms,"gap_ms":c.gap_ms,"failed":c.failed,"args":c.args,"result":item});
                    if c.tool == "search_library_samples" && j == 0 {
                        row["pool"] = result["pool"].clone();
                        row["matches"] = result["total"].clone();
                    }
                    if let Some(reference) = citation(&c.tool, item) {
                        row["reference"] = json!(reference);
                        row["token"] = json!(format!("act{i}_{j}"));
                    }
                    if c.tool == "place_sample_regions" {
                        row["sample_name"] = json!(asset_name);
                        let starts = c
                            .args
                            .get("start_seconds")
                            .or_else(|| c.args.get("start_quarters"));
                        row["start"] = starts.and_then(|a| a.get(j)).cloned().unwrap_or_default();
                        row["unit"] = json!(if c.args.get("start_seconds").is_some() {
                            "s"
                        } else {
                            "quarters"
                        });
                    }
                    if c.tool == "place_sample_regions" && item.is_string() && item != CUT {
                        row["region_id"] = item.clone()
                    }
                    if c.tool == "search_library_samples"
                        && item.is_object()
                        && result["results"].as_array().is_some_and(|a| !a.is_empty())
                    {
                        row["rank"] = json!(
                            c.args["offset"]
                                .as_u64()
                                .unwrap_or(0)
                                .saturating_add(j as u64 + 1)
                        );
                    }
                    rows.push(row);
                }
                if count == 0 {
                    continue;
                }
                if groups.last().is_none_or(|g| g["group"] != first) {
                    groups.push(json!({"group":first,"tool":c.tool,"calls":0,"items":0,"ms":0,"start_ms":c.start_ms,"gap_ms":0,"failed":c.failed,"query":c.args["query"],"error":result["error"],"matches":result["total"]}));
                }
                let g = groups.last_mut().unwrap();
                g["gap_ms"] = json!(
                    c.gap_ms
                        .map(|n| g["gap_ms"].as_u64().unwrap_or(0).saturating_add(n))
                );
                g["ms"] = json!(c.ms.map(|n| g["ms"].as_u64().unwrap_or(0).saturating_add(n)));
                for (key, n) in [("calls", 1), ("items", if empty { 0 } else { count })] {
                    g[key] = json!(g[key].as_u64().unwrap().saturating_add(n))
                }
            }
            if total == 0 && turn.is_none() && group.is_none() {
                continue;
            }
            let detail = details || group.is_some();
            let group_count = groups.len();
            let tools_ms = (!r.truncated)
                .then(|| {
                    r.calls
                        .iter()
                        .map(|c| c.ms)
                        .try_fold(0u64, |n, v| n.checked_add(v?))
                })
                .flatten();
            let after_last_ms = if r.truncated {
                None
            } else {
                r.calls
                    .last()
                    .and_then(|c| t.elapsed_ms?.checked_sub(c.start_ms?.checked_add(c.ms?)?))
            };
            let outcome = outcome(t);
            return Ok(
                json!({"turn_id":t.id,"status":t.status,"outcome":outcome,"truncated":r.truncated,
                "elapsed_ms":t.elapsed_ms,"tools_ms":tools_ms,"after_last_ms":after_last_ms,"provider_api_ms":t.provider_api_ms,
                "groups":if detail{vec![]}else{groups.into_iter().skip(offset).take(10).collect()},
                "rows":rows,"offset":offset,"total":if detail{total}else{group_count}}),
            );
        }
        Err("Activity details unavailable, expired or no matching turn".into())
    }
}
// Keep the UI's full saved fields available without retransmitting duplicate
// identities, track inventories or an entire array of starts per placed hit.
pub(super) fn compact_for_agent(row: &mut Value) {
    let result = &row["result"];
    if result["origin"].is_object() && result["origin"] == row["args"]["source"] {
        if let Some(args) = row["args"].as_object_mut() {
            args.remove("source");
        }
    }
    if row["tool"] == "place_sample_regions" && row["region_id"].is_string() {
        if let Some(args) = row["args"].as_object_mut() {
            args.remove("start_seconds");
            args.remove("start_quarters");
        }
        if let Some(obj) = row.as_object_mut() {
            obj.remove("result");
        }
    }
    if row["tool"] == "get_song"
        && let Some(song) = row["result"].as_object_mut()
    {
        for k in ["tracks", "sections", "selected_region_ids"] {
            if let Some(Value::Array(items)) = song.remove(k) {
                song.insert(format!("{k}_count"), json!(items.len()));
            }
        }
    }
    if let Some(obj) = row["result"].as_object_mut() {
        if obj.get("origin").is_some_and(Value::is_object) {
            for key in ["library", "path"] {
                if obj.get(key) == obj["origin"].get(key) {
                    obj.remove(key);
                }
            }
        }
        obj.retain(|_, v| !v.is_null());
    }
    if let Some(fields) = row.as_object_mut() {
        fields.retain(|_, v| !v.as_object().is_some_and(serde_json::Map::is_empty));
    }
}

fn outcome(t: &Turn) -> &'static str {
    match t.committed {
        Some(true) => "committed",
        Some(false) => "undone",
        None if t.status == "complete" => "no draft applied",
        None => "discarded",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::References;
    fn query(c: &Chat, v: Value) -> Result<Value, String> {
        let mut q = v;
        q["command"] = json!("get_agent_activity");
        c.activity(&serde_json::from_value(q).unwrap())
    }
    #[test]
    fn activity_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("AgentChat.json");
        let mut c = Chat::open(path.clone()).unwrap();
        c.enqueue(
            "loops".into(),
            "codex".into(),
            "".into(),
            false,
            References::default(),
        )
        .unwrap();
        let t = &mut c.history.turns[0];
        t.recorded = true;
        t.status = "complete".into();
        t.committed = Some(true);
        t.activity.push("search_library_samples".into());
        let id = t.id.clone();
        let mut r = Record::default();
        let hits = (0..15)
            .map(|i| json!({"path":format!("Drums/Kick{i}.wav"),"library":"kit","score":0.9}))
            .collect::<Vec<_>>();
        r.push(
            "search_library_samples",
            &json!({"query":"kick","offset":5}),
            &Ok(json!({"results":hits})),
            3,
        );
        let start = std::time::Instant::now();
        for _ in 0..161 {
            t.activity.push("get_library_sample_metadata".into());
            r.push("get_library_sample_metadata",&json!({"source":hits[0]}),&Ok(json!({"origin":hits[0],"audio_file_metadata":{"tags":{"bpm":"120","musical_key":"A"}}})),1);
        }
        eprintln!("161 metadata records: {:?}", start.elapsed());
        r.push(
            "import_library_sample",
            &json!({}),
            &Err("Missing /private/user/file".into()),
            5,
        );
        r.push(
            "import_library_sample",
            &json!({}),
            &Ok(json!({"asset_id":"stable","name":"Kick.wav"})),
            3,
        );
        assert_eq!(r.results.len(), 4);
        t.activity.push("place_sample_regions".into());
        r.push(
            "place_sample_regions",
            &json!({"asset_id":"stable","start_seconds":[0.25]}),
            &Ok(json!({"region_ids":["region"]})),
            2,
        );
        c.save().unwrap();
        let dir = c.activity_dir();
        r.save(&dir, &id).unwrap();
        let c = Chat::open(path).unwrap();
        let placement = query(
            &c,
            json!({"category":"placement","sample":"kick.wav","details":true}),
        )
        .unwrap();
        assert_eq!(placement["rows"][0]["region_id"], "region");
        let summary = query(&c, json!({})).unwrap();
        assert_eq!(summary["groups"][1]["calls"], 161);
        assert_eq!(summary["groups"][2]["failed"], true);
        assert_eq!(summary["groups"][3]["failed"], false);
        assert_eq!(summary["outcome"], "committed");
        let rows = query(&c, json!({"group":0,"offset":10})).unwrap();
        assert_eq!(rows["rows"].as_array().unwrap().len(), 5);
        assert_eq!(rows["rows"][0]["rank"], 16);
        assert_eq!(
            c.activity_citation(&id, "act0_10")
                .unwrap()
                .source
                .unwrap()
                .path,
            "Drums/Kick10.wav"
        );
        assert_eq!(
            query(&c, json!({"sample":"kick11","details":true})).unwrap()["total"],
            1
        );
        assert_eq!(
            query(&c, json!({"category":"inspection","details":true})).unwrap()["rows"]
                .as_array()
                .unwrap()
                .len(),
            10
        );
        assert!(
            !fs::read_to_string(file(&dir, &id).unwrap())
                .unwrap()
                .contains("/private")
        );
        fs::write(file(&dir, &id).unwrap(), "bad").unwrap();
        assert!(query(&c, json!({"turn_id":id})).is_err());
        fs::write(dir.join("keep.txt"), "abc").unwrap();
        prune(&dir, 0).unwrap();
        assert!(!file(&dir, &id).unwrap().exists());
        assert!(dir.join("keep.txt").exists());
        assert!(file(&dir, "../../private").is_err());
    }
    #[test]
    fn retrieval_issues_new_citations_and_keeps_the_original_identity() {
        let mut d = super::super::Draft::new(Default::default(), 4.0, true);
        let source = json!({"library":"kit","path":"Kick.wav"});
        let mut page = json!({"value":{"rows":[{"tool":"get_library_sample_metadata","reference":{"label":"Kick.wav"},"token":"act0_0","args":{"source":source},"result":{"library":"kit","path":"Kick.wav","origin":source,"name":"Kick.wav"}}]}});
        d.cite_result("get_agent_activity", &mut page);
        let row = &page["value"]["rows"][0];
        assert!(row.get("token").is_none());
        assert!(row.get("args").is_none());
        assert_eq!(row["result"]["origin"], source);
        assert_eq!(row["result"]["citation"], "{{ref:t1s1}}");
        assert_eq!(d.citations["t1s1"].source.as_ref().unwrap().library, "kit");
    }
    #[test]
    fn bounded_and_redacted() {
        let v = json!({"api_key":"secret","secret":"secret","path":"Bass/Note.wav","state":"secret","plugin_state":"secret","url":"file:///Users/secret","text":"C:\\secret","other":{"token":"secret"}});
        let clean = clean(&v, 0, &mut 50);
        assert!(!clean.to_string().contains("secret"));
        assert_eq!(clean["path"], "Bass/Note.wav");
        let mut r = Record::default();
        for i in 0..5000 {
            r.push(
                "get_song",
                &json!({"query":"a".repeat(500)}),
                &Ok(json!(i)),
                0,
            )
        }
        assert!(r.truncated);
        assert!(serde_json::to_vec(&r).unwrap().len() < TURN_LIMIT);
    }
}

#[test]
fn gaps_exclude_the_previous_tool_and_preserve_old_records() {
    let mut r = Record::default();
    for start in [110, 290] {
        r.push_timed(
            "get_song",
            &json!({}),
            &Ok(json!({})),
            Some(30),
            Some(start),
        );
    }
    assert_eq!(r.calls[0].gap_ms, Some(110));
    assert_eq!(r.calls[1].gap_ms, Some(150));
    let old: Call = serde_json::from_value(
        json!({"tool":"get_song","args":{},"result":0,"ms":17,"failed":false}),
    )
    .unwrap();
    assert_eq!(old.gap_ms, None);
}
