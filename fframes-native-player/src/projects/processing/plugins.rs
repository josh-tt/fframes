//! Offline plug-in jobs. The editor resolves all paths and owns every published asset.
use super::*;
use std::{
    collections::BTreeMap,
    fs,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[derive(Serialize)]
pub(crate) struct AutomationLane<'a> {
    pub stage: usize,
    pub parameter: &'a str,
    pub mode: &'a str,
}

pub(crate) fn automation_lanes(recipe: &Value) -> Vec<AutomationLane<'_>> {
    let mut lanes = Vec::new();
    for (stage, effect) in std::iter::once(recipe)
        .chain(recipe["effects"].as_array().into_iter().flatten())
        .enumerate()
    {
        let mut modes = BTreeMap::new();
        for point in effect["automation"].as_array().into_iter().flatten() {
            let Some(key) = point["parameter"].as_str() else {
                continue;
            };
            let mode = point["interpolation"].as_str().unwrap_or("step");
            let current = modes.entry(key).or_insert(mode);
            if *current != mode {
                *current = "mixed";
            }
        }
        lanes.extend(modes.into_iter().map(|(parameter, mode)| AutomationLane {
            stage,
            parameter,
            mode,
        }));
    }
    lanes
}

pub(crate) fn set_points(draft: &mut Value, stage: usize, data: &str) -> Result<()> {
    let points: Vec<Value> = serde_json::from_str(data).map_err(|_| "Expected a list of automation points")?;
    let mut times = std::collections::HashSet::new();
    for point in &points {
        if point.get("bend").is_some_and(|v| !v.as_f64().is_some_and(|n|(-1.0..=1.).contains(&n))){return Err("Bend must be between -1 and 1".into())}
        let parameter = point["parameter"].as_str().filter(|k| !k.is_empty()).ok_or("Choose a parameter")?;
        let beat = point["beat"].as_f64().filter(|n| (0.0..=2048.0).contains(n)).ok_or("Beat must be between 0 and 2048")?;
        if !times.insert((parameter, if beat == 0.0 {0} else {beat.to_bits()})) { return Err("Two points on the same lane cannot share a beat".into()); }
        if !point["value"].as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)) { return Err("Value must be between 0 and 100%".into()); }
        if point.get("interpolation").is_some_and(|v| !matches!(v.as_str(), Some("step"|"linear"|"smooth"))) {return Err("Choose step, linear or smooth".into());}
    }
    let slot = if stage == 0 {draft} else {draft["effects"].get_mut(stage-1).ok_or("Unknown effect")?};
    if !slot["plugin"].is_string() {return Err("Open an editable plug-in take first".into());}
    if !points.is_empty() && slot["plugin"]=="builtin/Time Stretch"{return Err("Time Stretch uses one duration for the whole sample".into())}
    slot["automation"] = Value::Array(points);
    Ok(())
}

pub(crate) fn set_lane_mode(
    recipe: &mut Value,
    stage: usize,
    parameter: &str,
    mode: &str,
) -> Result<()> {
    if !matches!(mode, "step" | "linear" | "smooth") {
        return Err("Choose step, linear or smooth".into());
    }
    let stage = if stage == 0 {
        recipe
    } else {
        recipe
            .get_mut("effects")
            .and_then(|v| v.get_mut(stage - 1))
            .ok_or("Unknown effect")?
    };
    let points = stage
        .get_mut("automation")
        .and_then(Value::as_array_mut)
        .ok_or("No automation")?;
    let mut found = false;
    for point in points.iter_mut().filter(|p| p["parameter"] == parameter) {
        point["interpolation"] = json!(mode);
        found = true;
    }
    if !found {
        return Err("Unknown automation lane".into());
    }
    Ok(())
}

fn installed() -> BTreeMap<String, PathBuf> {
    let mut roots = vec![];
    if cfg!(target_os = "macos") {
        for base in [
            Some(PathBuf::from("/Library")),
            std::env::var_os("HOME").map(|x| PathBuf::from(x).join("Library")),
        ]
        .into_iter()
        .flatten()
        {
            for folder in ["Components", "VST3"] {
                roots.push(base.join("Audio/Plug-Ins").join(folder));
            }
        }
    } else if cfg!(windows) {
        for env in ["CommonProgramFiles", "LOCALAPPDATA"] {
            if let Some(v) = std::env::var_os(env) {
                roots.push(PathBuf::from(v).join(if env == "LOCALAPPDATA" {
                    "Programs/Common/VST3"
                } else {
                    "VST3"
                }));
            }
        }
    }
    fn scan(dir: &Path, prefix: &str, depth: u8, out: &mut BTreeMap<String, PathBuf>) {
        if depth == 0 {
            return;
        }
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            match p.extension().and_then(|v| v.to_str()) {
                Some("vst3" | "component") => {
                    out.insert(format!("{prefix}/{name}"), p);
                }
                _ if entry.file_type().is_ok_and(|t| t.is_dir()) => {
                    scan(&p, &format!("{prefix}/{name}"), depth - 1, out)
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    for (i, p) in roots.iter().enumerate() {
        scan(
            p,
            &format!(
                "{}-{}",
                if p.ends_with("Components") {
                    "au"
                } else {
                    "vst3"
                },
                i
            ),
            5,
            &mut out,
        );
    }
    out.insert("builtin/Time Stretch".into(), PathBuf::from("builtin/Time Stretch"));
    out.insert("builtin/Pitch".into(), PathBuf::from("builtin/Pitch"));
    out.insert("builtin/Reverb".into(), PathBuf::from("builtin/Reverb"));
    out
}
fn missing_stages(recipe: &Value, available: impl Fn(&str) -> bool) -> Vec<String> {
    let mut missing = Vec::new();
    let mut check = |role: &str, stage: &Value| {
        if let Some(key) = stage["plugin"].as_str()
            && !available(key)
        {
            let file = key.rsplit('/').next().unwrap_or(key);
            let label = if let Some(name) = file.strip_suffix(".component") {
                format!("{name} (AU)")
            } else if let Some(name) = file.strip_suffix(".vst3") {
                format!("{name} (VST3)")
            } else {
                file.to_owned()
            };
            missing.push(format!("{role} · {label}"));
        }
    };
    check(
        if recipe["kind"] == "instrument" {
            "Instrument"
        } else {
            "Source effect"
        },
        recipe,
    );
    for (index, stage) in recipe["effects"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        check(&format!("Effect {}", index + 1), stage);
    }
    missing
}

impl Workspace {
    pub(crate) fn missing_take_plugins(&self, input: &Input) -> Vec<String> {
        let Some(doc) = self.song().ok().map(|s| &s.doc) else {
            return vec![];
        };
        let asset = input.asset.as_ref().or_else(|| {
            let region = input.region.as_ref()?;
            doc.arrangement
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .find(|r| &r.id == region)
                .map(|r| &r.sample)
        });
        let Some(recipe) = asset
            .and_then(|id| doc.assets.iter().find(|a| &a.id == id))
            .and_then(|a| a.processing.as_ref()?.get("recipe"))
            .filter(|r| r["plugin"].is_string())
        else {
            return vec![];
        };
        let inventory = installed();
        missing_stages(recipe, |key| inventory.contains_key(key))
    }
}

pub(crate) fn list(query: &str) -> Value {
    let q = query.to_lowercase();
    json!(
        installed()
            .keys()
            .filter(|k| k.to_lowercase().contains(&q))
            .collect::<Vec<_>>()
    )
}
fn helper(dir: &Path, req: Value, stop: &AtomicBool) -> Result<Value> {
    let py = std::env::var_os("FFRAMES_PEDALBOARD_PYTHON")
        .map(PathBuf::from)
        .unwrap_or(super::super::preferences()?.join(if cfg!(windows) {
            "pedalboard/Scripts/python.exe"
        } else {
            "pedalboard/bin/python"
        }));
    fs::write(
        dir.join("request.json"),
        serde_json::to_vec(&req).map_err(err)?,
    )
    .map_err(err)?;
    let log = fs::File::create(dir.join("error.log")).map_err(err)?;
    let mut child = Command::new(py)
        .env("FFRAMES_HOST_BINARY",std::env::current_exe().map_err(err)?)
        .args(["-I", "-c", include_str!("pedalboard_worker.py")])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|e| {
            format!("Cannot start Pedalboard helper. Check the configured Python environment ({e})")
        })?;
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if stop.load(Ordering::Relaxed) || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Plug-in job cancelled or timed out".into());
        }
        if let Some(status) = child.try_wait().map_err(err)? {
            if !status.success() {
                let log = fs::read_to_string(dir.join("error.log")).unwrap_or_default();
                return Err(format!(
                    "Plug-in helper exited {status}: {}",
                    log.lines().last().unwrap_or("no diagnostic")
                ));
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    serde_json::from_slice(&fs::read(dir.join("response.json")).map_err(err)?).map_err(err)
}
pub(crate) fn inspect(plugin: &str) -> Result<Value> {
    inspect_mode(plugin, "inspect")
}
pub(crate) fn inspect_ui(plugin: &str) -> Result<Value> {
    inspect_mode(plugin, "inspect_ui")
}
fn inspect_mode(plugin: &str, op: &str) -> Result<Value> {
    let path = installed()
        .remove(plugin)
        .ok_or("Unknown installed plug-in")?;
    let dir = tempfile::tempdir().map_err(err)?;
    let mut details = helper(
        dir.path(),
        json!({"version":1,"operation":op,"path":path}),
        &AtomicBool::new(false),
    )?;
    details["plugin_key"] = json!(plugin);
    Ok(details)
}
/// Human-readable stem only. Output files always use host-owned paths.
pub(crate) fn take_name(value: &str) -> Result<String> {
    let value = value.trim();
    let stem = value
        .get(value.len().saturating_sub(4)..)
        .filter(|s| s.eq_ignore_ascii_case(".wav"))
        .map_or(value, |_| value[..value.len() - 4].trim_end());
    if stem.len() > 200 || !super::super::document::valid_name(stem) {
        return Err(
            "Enter a short take name without path separators or reserved filename characters"
                .into(),
        );
    }
    Ok(stem.to_owned())
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EffectStage {
    #[serde(default = "id")]
    id: String,
    plugin: String,
    #[serde(default)]
    parameters: BTreeMap<String, f64>,
    #[serde(default)]
    automation: Vec<Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Render {
    pub effects: Option<Vec<EffectStage>>,
    pub plugin: Option<String>,
    pub render_name: Option<String>,
    pub kind: Option<String>,
    pub input: Option<Input>,
    pub tempo: Option<f64>,
    pub tail_seconds: Option<f64>,
    pub notes: Option<Vec<Value>>,
    pub parameters: Option<BTreeMap<String, f64>>,
    pub automation: Option<Vec<Value>>,
    pub from_job: Option<String>,
    pub from_asset: Option<String>,
}
impl super::super::document::Document {
    pub(crate) fn plugin_clip(&self, asset: &str) -> Result<Value> {
        self.assets
            .iter()
            .find(|a| a.id == asset)
            .ok_or("Unknown project asset ID. Use the asset ID returned by Apply.")?
            .processing
            .as_ref()
            .filter(|p| p["recipe"].is_object())
            .cloned()
            .ok_or("Asset has no editable plug-in recipe".into())
    }
}
impl Workspace {
    pub(crate) fn plugin_clip(&self, asset: &str) -> Result<Value> {
        self.song()?.doc.plugin_clip(asset)
    }
    pub(crate) fn render_plugin(&mut self, r: Render) -> Result<Value> {
        if self.processing.busy() {
            return Err(format!(
                "Audio job {} is still running. Poll it before starting another render; completed takes remain available by ID.",
                self.processing.state["id"]
            ));
        }
        let mut patch = None;
        let mut previous = Value::Null;
        match (&r.from_job, &r.from_asset) {
            (Some(j), None) => {
                let p = self.processing.output(j)?;
                previous = p.meta.clone();
                patch = Some(fs::read(p.dir.path().join("patch.bin")).map_err(err)?);
            }
            (None, Some(a)) => {
                if a.len() != 32 || !a.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err("Invalid patch asset ID".into());
                }
                previous = self.plugin_clip(a)?;
                let root = self.song()?.path.parent().unwrap();
                let path = root
                    .join(format!("PluginStates/{a}.bin"))
                    .canonicalize()
                    .map_err(err)?;
                if !path.starts_with(root.join("PluginStates"))
                    || previous["patch"] != format!("PluginStates/{a}.bin")
                {
                    return Err("Invalid patch reference".into());
                }
                patch = Some(fs::read(path).map_err(err)?);
            }
            (Some(_), Some(_)) => return Err("Choose a preview or an asset to revise".into()),
            _ => {}
        }
        let mut q=previous.get("recipe").cloned().unwrap_or_else(||json!({"clip_id":id(),"notes":[],"automation":[],"parameters":{},"tempo":120,"tail_seconds":1}));
        if previous.is_object() && (r.plugin.is_some() || r.kind.is_some() || r.input.is_some()) {
            return Err("A revision preserves the source and plug-in".into());
        }
        macro_rules! set {
            ($k:ident) => {
                if let Some(v) = r.$k {
                    q[stringify!($k)] = json!(v);
                }
            };
        }
        if let Some(name) = r.render_name {
            q["render_name"] = json!(take_name(&name)?);
        }
        set!(plugin);
        set!(kind);
        set!(input);
        set!(tempo);
        set!(tail_seconds);
        set!(parameters);
        set!(notes);
        set!(automation);
        set!(effects);
        let mut plugins = installed();
        let mut effect_paths = Vec::new();
        if let Some(stages) = q["effects"].as_array() {
            if stages.len() > 16 {
                return Err("Choose at most 16 chain effects".into());
            }
            let mut ids = std::collections::HashSet::new();
            for s in stages {
                let key = s["id"].as_str().unwrap_or("");
                if key.is_empty()
                    || key.len() > 64
                    || !key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    || !ids.insert(key)
                {
                    return Err(
                        "Effect IDs must be distinct short letters, digits, underscores or hyphens"
                            .into(),
                    );
                }
                effect_paths.push(
                    plugins
                        .get(s["plugin"].as_str().ok_or("Missing effect plug-in")?)
                        .ok_or("Unknown chain effect. Use its exact key from list_audio_plugins.")?
                        .clone(),
                );
            }
        }
        let path = plugins
            .remove(q["plugin"].as_str().ok_or("Choose an installed plug-in")?)
            .ok_or("Unknown plug-in key. Use the exact key from list_audio_plugins or plugin_key from inspect_audio_plugin.")?;
        let source = match q["kind"].as_str() {
            Some("effect") => {
                let i: Input = serde_json::from_value(q["input"].clone()).map_err(err)?;
                if i.library.is_some() {
                    return Err("Import the library sample first".into());
                }
                let resolved = self.audio_input(&i)?;
                if let Some(region) = i.region {
                    let original = self
                        .song()?
                        .doc
                        .arrangement
                        .tracks
                        .iter()
                        .flat_map(|t| &t.regions)
                        .find(|r| r.id == region)
                        .ok_or("Unknown region")?;
                    q["source_region_id"] = json!(region);
                    q["input"] =
                        json!({"asset":original.sample,"start":resolved.start,"end":resolved.end});
                }
                Some(resolved)
            }
            Some("instrument") if q["input"].is_null() => None,
            _ => {
                return Err(
                    "Choose an effect with project input or an instrument without input".into(),
                );
            }
        };
        let input = q["input"].clone();
        self.processing.worker(json!("plugin"), input, move |stop, _| {
            let dir = tempfile::tempdir().map_err(err)?;
            if let Some(p) = patch {
                fs::write(dir.path().join("initial.bin"), p).map_err(err)?;
            }
            let mut bounds=None;
            if let Some(source)=source{
                let channels=decode(&source)?;
                bounds=Some((source.start,source.start + channels[0].len() as f64 / SR as f64));
                wav(&dir.path().join("input.wav"),&channels)?;
            }
            let req=json!({"version":1,"operation":"render","path":path,"recipe":q,"effect_paths":effect_paths,"previous_effects":previous["effects"],"expected_identifier":previous["plugin"]["identifier"]});
            let mut meta=helper(dir.path(),req,stop)?;
            meta["source_start_seconds"]=json!(bounds.map(|b|b.0));
            meta["source_end_seconds"]=json!(bounds.map(|b|b.1));
            let label=q["render_name"].as_str().map(str::to_owned)
                .or_else(||meta["plugin"]["name"].as_str().and_then(|s|take_name(s).ok()))
                .unwrap_or_else(||"Plug-in take".to_owned());
            q["render_name"]=json!(label);
            meta["recipe"]=q;
            meta["backend"]=json!("Pedalboard");
            meta["outputs"]=json!([label]);
            Ok(Product{dir,names:vec!["render".into()],events:vec![],meta})
        })
    }
}
impl Product {
    pub(crate) fn stage_patch(
        &self,
        root: &Path,
        asset: &super::super::document::Asset,
    ) -> Result<Option<(tempfile::NamedTempFile, PathBuf)>> {
        if self.meta["recipe"].is_null() {
            return Ok(None);
        }
        let dir = root.join("PluginStates");
        fs::create_dir_all(&dir).map_err(err)?;
        if dir.canonicalize().map_err(err)? != dir {
            return Err("Invalid project patch directory".into());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(err)?;
        std::io::copy(
            &mut fs::File::open(self.dir.path().join("patch.bin")).map_err(err)?,
            &mut tmp,
        )
        .map_err(err)?;
        Ok(Some((tmp, dir.join(format!("{}.bin", asset.id)))))
    }
}

#[cfg(test)]
mod naming_tests {
    use super::take_name;
    #[test]
    fn take_labels_are_stems_and_never_paths() {
        assert_eq!(
            take_name("  Absynth – Glass Tide.WAV  ").unwrap(),
            "Absynth – Glass Tide"
        );
        for invalid in ["", ".wav", "../lead", "Sub/Lead", "CON", "hat\nnoise"] {
            assert!(take_name(invalid).is_err(), "{invalid}");
        }
    }
}

#[cfg(test)]
mod availability_tests {
    use super::*;

    #[test]
    fn missing_stages_reports_exact_format_and_chain_position() {
        let recipe = json!({"kind":"instrument","plugin":"au-0/Absynth 6.component","effects":[
            {"plugin":"builtin/Reverb"},{"plugin":"vst3-1/AngleEQ.vst3"}
        ]});
        let inventory = [
            "vst3-1/Absynth 6.vst3",
            "builtin/Reverb",
            "au-0/AngleEQ.component",
        ];
        assert_eq!(
            missing_stages(&recipe, |key| inventory.contains(&key)),
            ["Instrument · Absynth 6 (AU)", "Effect 2 · AngleEQ (VST3)"]
        );
        assert!(missing_stages(&recipe, |_| true).is_empty());
        assert_eq!(
            missing_stages(
                &json!({"kind":"effect","plugin":"au-0/AngleEQ.component"}),
                |_| false
            ),
            ["Source effect · AngleEQ (AU)"]
        );
    }
}

/// One helper owns the live chain and device. Control updates replace a mailbox
/// so pointer movement never waits on a plug-in or writes to a pipe on the UI thread.
pub(crate) struct Live {
    dir: tempfile::TempDir,
    child: std::process::Child,
    latest: Arc<(std::sync::Mutex<Option<Value>>,std::sync::Condvar)>,
    pub identity: Value,
    pub last: Value,
}
impl Live {
    pub fn send(&mut self, recipe: Value) {
        if self.last==recipe{return}
        self.last=recipe.clone();
        *self.latest.0.lock().unwrap()=Some(recipe);self.latest.1.notify_one();
    }
    pub fn status(&self)->&'static str {if self.dir.path().join("ready").exists(){"playing"}else{"starting"}}
    pub fn error(&mut self)->Option<String>{
        if self.child.try_wait().ok().flatten().is_some(){
            Some(fs::read_to_string(self.dir.path().join("error.log")).unwrap_or_default().lines().last().unwrap_or("Live audition stopped").to_string())
        }else{None}
    }
}
impl Drop for Live {fn drop(&mut self){
    *self.latest.0.lock().unwrap()=Some(Value::Null); self.latest.1.notify_one();
    let _=self.child.kill();let _=self.child.wait();
}}
pub(crate) fn live_identity(input:&Value,q:&Value)->Value {
    json!([input,q["input"],q["base"],q["plugin"],q["kind"],q["effects"].as_array().into_iter().flatten().map(|s|(&s["id"],&s["plugin"])).collect::<Vec<_>>()])
}
impl Workspace {
    pub(crate) fn start_live(&self)->Result<Live>{
        let b=self.sample_editor().ok_or("Open a sample first")?;
        let q=&b.plugin_draft;
        if q["kind"]!="effect"{return Err("Add an audio effect or revise the take to listen live".into())}
        if std::iter::once(q).chain(q["effects"].as_array().into_iter().flatten()).any(|s|s["plugin"]=="builtin/Time Stretch"){return Err("Render a preview to hear Time Stretch".into())}
        let inventory=installed();
        let paths=std::iter::once(q).chain(q["effects"].as_array().into_iter().flatten()).map(|s|inventory.get(s["plugin"].as_str().unwrap_or("")).ok_or("Missing live effect")).collect::<std::result::Result<Vec<_>,_>>()?;
        let dir=tempfile::tempdir().map_err(err)?;
        let mut previous=Value::Null;
        let mut source=&b.processing_input;
        if let Some(j)=q["base"]["from_job"].as_str(){
            let prod=self.processing.output(j)?;
            previous=prod.meta.clone();
            fs::copy(prod.dir.path().join("patch.bin"),dir.path().join("initial.bin")).map_err(err)?;
        }else if let Some(a)=q["base"]["from_asset"].as_str(){
            previous=self.plugin_clip(a)?;
            if a.len()!=32||!a.bytes().all(|v|v.is_ascii_hexdigit()){return Err("Invalid patch asset".into())}
            let base=self.song()?.path.parent().unwrap().join("PluginStates");
            let path=base.join(format!("{a}.bin")).canonicalize().map_err(err)?;
            if !path.starts_with(base.canonicalize().map_err(err)?){return Err("Invalid patch path".into())}
            fs::copy(path,dir.path().join("initial.bin")).map_err(err)?;
        }
        if previous["recipe"]["input"].is_object(){source=&previous["recipe"]["input"]}else if q["input"].is_object(){source=&q["input"]}
        let resolved=self.audio_input(&serde_json::from_value(source.clone()).map_err(err)?)?;
        wav(&dir.path().join("input.wav"),&decode(&resolved)?)?;
        let req=json!({"recipe":q,"paths":paths,"previous_effects":previous["effects"]});
        fs::write(dir.path().join("live.json"),req.to_string()).map_err(err)?;
        let py=std::env::var_os("FFRAMES_PEDALBOARD_PYTHON").map(PathBuf::from).unwrap_or(super::super::preferences()?.join(if cfg!(windows){"pedalboard/Scripts/python.exe"}else{"pedalboard/bin/python"}));
        let script=format!("{}\n{}\nlive_loop(json.loads(Path('live.json').read_text()))",include_str!("pedalboard_worker.py").split("if __name__ ==").next().unwrap(),include_str!("live_worker.py"));
        let mut child=Command::new(py).args(["-I","-c",&script]).env("FFRAMES_HOST_BINARY",std::env::current_exe().map_err(err)?).current_dir(dir.path()).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(fs::File::create(dir.path().join("error.log")).map_err(err)?).spawn().map_err(err)?;
        let mut pipe=child.stdin.take().unwrap();
        let latest=Arc::new((std::sync::Mutex::new(None::<Value>),std::sync::Condvar::new()));
        let tx=latest.clone();
        std::thread::spawn(move||loop{
            let value=tx.1.wait_while(tx.0.lock().unwrap(),|v|v.is_none()).unwrap().take().unwrap();
            if value.is_null() || writeln!(pipe,"{value}").is_err(){break}
        });
        Ok(Live{dir,child,latest,identity:live_identity(&b.processing_input,q),last:q.clone()})
    }
}
