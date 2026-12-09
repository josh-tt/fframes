//! Optional machine-local overlays. Attaching a preview never opens a media file.
use super::{
    Workspace,
    document::{self, Result},
    library::{Library, safe},
};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
type Map<T> = BTreeMap<String, T>;
pub type Fields = Map<String>;
pub type Sources = Map<Fields>;
type Rows = Map<Fields>;
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Store {
    libraries: Map<Map<Sources>>,
    #[serde(skip)]
    pending: Option<Preview>,
}
#[derive(Debug, Clone)]
struct Preview {
    library: String,
    key: String,
    token: String,
    rows: Rows,
}
impl Store {
    pub fn load(p: &Path) -> Result<Self> {
        match fs::read(p.join("library-metadata-sources.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn get(&self, library: &str, path: &str) -> Option<&Sources> {
        self.libraries.get(library)?.get(path)
    }
}
const CONTENT: &str = "apple-content";
const LOOPS: &str = "logic-loops";
fn db(key: &str) -> Result<Connection> {
    let d = PathBuf::from(std::env::var_os("HOME").ok_or("No home directory")?)
        .join("Music/Audio Music Apps/Databases");
    let options: &[&str] = match key {
        CONTENT => &[
            "ContentDatabaseV02.db/index.db",
            "ContentDatabaseV01.db/index.db",
        ],
        LOOPS => &["LogicLoopsDatabaseV11.db", "LogicLoopsDatabaseV10.db"],
        _ => return Err("Unknown catalog".into()),
    };
    let path = options
        .iter()
        .map(|v| d.join(v))
        .find(|p| p.is_file())
        .ok_or("Catalog is unavailable")?;
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())
}
fn known(l: &Library, p: &Path) -> Option<String> {
    let rel = p
        .strip_prefix(&l.root)
        .ok()?
        .to_str()?
        .replace(std::path::MAIN_SEPARATOR, "/");
    if !safe(&rel) || l.files.binary_search(&rel).is_err() {
        return None;
    }
    Some(rel)
}
fn db_for_relocated_bundle(bundle: &Path) -> Result<bool> {
    let db = db(LOOPS)?;
    let prefix = url::Url::from_directory_path(bundle)
        .map_err(|_| "Invalid bundle path")?
        .to_string();
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM Loops WHERE isWebLoop=0 AND substr(fileURL,1,length(?1))=?1)",
        [prefix],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}
fn catalog(l: &Library, key: &str, detect: bool) -> Result<Rows> {
    let db = db(key)?;
    let mut rows = Rows::new();
    if key == CONTENT {
        let bundle = l
            .root
            .ancestors()
            .find(|p| {
                p.file_name()
                    .is_some_and(|n| n == "Logic Pro Library.bundle")
            })
            .ok_or("Not inside a Logic Pro Library bundle")?;
        // The content index uses logical paths, so verify the installed bundle root.
        let home_bundle = PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join("Music/Logic Pro Library.bundle")
            .canonicalize()
            .ok();
        if home_bundle.as_deref() != Some(bundle) {
            let loops = db_for_relocated_bundle(bundle)?;
            if !loops {
                return Err("Could not verify the installed bundle location".into());
            }
        }
        let mut tag_q=db.prepare("SELECT c.ZIDENTIFIER,t.ZLABEL FROM Z_3TAGGINGS r JOIN ZTAGGING g ON g.Z_PK=r.Z_6TAGGINGS JOIN ZTAG t ON t.Z_PK=g.ZTAG JOIN ZCATEGORY c ON c.Z_PK=t.ZCATEGORY WHERE r.Z_3ITEMS=? AND g.ZWEIGHTLEVEL>0 AND c.ZIDENTIFIER IN ('Source','Genres','Effects','Playing Techniques','Content Type') ORDER BY c.ZIDENTIFIER,t.ZLABEL").map_err(|e|e.to_string())?;
        let mut q=db.prepare("SELECT i.ZFILEPATH,i.ZTEMPO,p.ZDISPLAYNAME,i.Z_PK FROM ZITEM i LEFT JOIN Z_3PACKAGES r ON r.Z_3ITEMS1=i.Z_PK LEFT JOIN ZPACKAGE p ON p.Z_PK=r.Z_4PACKAGES WHERE i.ZFILEPATH LIKE 'ADDI_CNT/%'").map_err(|e|e.to_string())?;
        let mut it = q.query([]).map_err(|e| e.to_string())?;
        while let Some(row) = it.next().map_err(|e| e.to_string())? {
            let path: String = row.get(0).map_err(|e| e.to_string())?;
            let Some(rel) = path
                .strip_prefix("ADDI_CNT/")
                .filter(|s| safe(s))
                .and_then(|s| known(l, &bundle.join(s)))
            else {
                continue;
            };
            let first = !rows.contains_key(&rel);
            let f = rows.entry(rel).or_default();
            if first && !detect {
                let pk: i64 = row.get(3).map_err(|e| e.to_string())?;
                let mut labels = tag_q.query([pk]).map_err(|e| e.to_string())?;
                while let Some(tag) = labels.next().map_err(|e| e.to_string())? {
                    if let (Ok(group), Ok(label)) =
                        (tag.get::<_, String>(0), tag.get::<_, String>(1))
                    {
                        let v = f.entry(group).or_default();
                        if !v.is_empty() {
                            v.push_str(" | ");
                        }
                        v.push_str(&label);
                    }
                }
            }
            if let Ok(n) = row.get::<_, i64>(1)
                && n > 0
            {
                f.insert("bpm".into(), n.to_string());
            }
            if let Ok(pack) = row.get::<_, String>(2)
                && !pack.is_empty()
            {
                let v = f.entry("pack".into()).or_default();
                if !v.split(" | ").any(|s| s == pack) {
                    if !v.is_empty() {
                        v.push_str(" | ")
                    }
                    v.push_str(&pack);
                }
            }
            if detect {
                break;
            }
        }
    } else {
        let mut q = db
            .prepare("SELECT fileURL,tempo FROM Loops WHERE isWebLoop=0")
            .map_err(|e| e.to_string())?;
        let mut it = q.query([]).map_err(|e| e.to_string())?;
        while let Some(row) = it.next().map_err(|e| e.to_string())? {
            let Ok(url) = row.get::<_, String>(0) else {
                continue;
            };
            let Some(rel) = url::Url::parse(&url)
                .ok()
                .and_then(|u| u.to_file_path().ok())
                .and_then(|p| known(l, &p))
            else {
                continue;
            };
            let f = rows.entry(rel).or_default();
            if let Ok(n) = row.get::<_, i64>(1)
                && n > 0
            {
                f.insert("bpm".into(), n.to_string());
            }
            if detect {
                break;
            }
        }
    }
    Ok(rows)
}
fn reader(path: &Path) -> Result<csv::Reader<fs::File>> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
        return Err("CSV exceeds 32 MB".into());
    }
    csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_path(path)
        .map_err(|e| e.to_string())
}
pub fn headers(path: &Path) -> Result<Vec<String>> {
    let mut r = reader(path)?;
    let cols = r
        .headers()
        .map_err(|e| e.to_string())?
        .iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if cols.len() < 2
        || cols.iter().any(String::is_empty)
        || cols
            .iter()
            .map(|c| c.to_lowercase())
            .collect::<BTreeSet<_>>()
            .len()
            != cols.len()
    {
        return Err("CSV needs at least two uniquely named columns".into());
    }
    Ok(cols)
}
fn csv_rows(l: &Library, path: &Path, col: &str) -> Result<(Rows, usize)> {
    let cols = headers(path)?;
    let index = cols
        .iter()
        .position(|c| c.eq_ignore_ascii_case(col))
        .ok_or("Path column not found")?;
    let mut r = reader(path)?;
    let mut rows = Rows::new();
    let mut duplicates = BTreeSet::new();
    let mut skipped = 0;
    let mut names = BTreeMap::new();
    for f in &l.files {
        names
            .entry(f.rsplit('/').next().unwrap())
            .and_modify(|v| *v = None)
            .or_insert(Some(f));
    }
    for rec in r.records() {
        let rec = rec.map_err(|e| e.to_string())?;
        let raw = rec[index].replace('\\', "/");
        let matched = if raw.contains('/') {
            known(l, &l.root.join(&raw))
        } else {
            names.get(raw.as_str()).copied().flatten().cloned()
        };
        let Some(rel) = matched else {
            skipped += 1;
            continue;
        };
        if duplicates.contains(&rel) {
            skipped += 1;
            continue;
        }
        if rows.remove(&rel).is_some() {
            duplicates.insert(rel);
            skipped += 2;
            continue;
        }
        let fields = cols
            .iter()
            .zip(rec.iter())
            .enumerate()
            .filter(|(i, (_, v))| *i != index && !v.is_empty())
            .map(|(_, (k, v))| (k.to_lowercase(), v.to_owned()))
            .collect();
        rows.insert(rel, fields);
    }
    Ok((rows, skipped))
}
impl Workspace {
    pub fn detect_metadata_sources(&self, lib: &str) -> Result<Value> {
        let l = self.catalog.get(lib)?;
        let mut found = vec![];
        if cfg!(target_os = "macos") {
            for (key, name) in [
                (CONTENT, "Apple Content Index"),
                (LOOPS, "Logic Loops Database"),
            ] {
                if catalog(l, key, true).is_ok_and(|r| !r.is_empty()) {
                    found.push(json!({"source":key,"name":name}));
                }
            }
        }
        Ok(json!(found))
    }
    pub fn preview_metadata_source(
        &mut self,
        lib: &str,
        key: &str,
        csv: Option<&Path>,
        column: &str,
    ) -> Result<Value> {
        std::sync::Arc::make_mut(&mut self.enrichment).pending = None;
        let l = self.catalog.get(lib)?;
        let (key, rows, skipped) = if key == "csv" {
            let p = csv
                .ok_or("Choose a CSV file")?
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let (rows, n) = csv_rows(l, &p, column)?;
            (
                format!(
                    "csv:{} ({:.12x})",
                    p.file_name().unwrap_or_default().to_string_lossy(),
                    Sha256::digest(p.as_os_str().as_encoded_bytes())
                ),
                rows,
                n,
            )
        } else {
            (key.to_owned(), catalog(l, key, false)?, 0)
        };
        let matched = rows.len();
        let mut additions = Rows::new();
        let mut count = 0;
        let mut examples = vec![];
        for (p, mut f) in rows {
            let meta = self
                .metadata
                .get(l, &p)
                .and_then(|r| r.audio_file_metadata.as_ref());
            if key == CONTENT
                && let Some(a) = meta.and_then(|m| m.apple.as_ref())
            {
                for (group, tags) in &a.tag_groups {
                    if let Some(value) = f.get_mut(group) {
                        *value = value
                            .split(" | ")
                            .filter(|label| {
                                !tags.iter().any(|t| t.label.eq_ignore_ascii_case(label))
                            })
                            .collect::<Vec<_>>()
                            .join(" | ");
                    }
                }
            }
            f.retain(|k, v| {
                if v.is_empty() {
                    return false;
                }
                !meta.is_some_and(|m| {
                    m.tags.get(k) == Some(v)
                        || m.apple
                            .as_ref()
                            .is_some_and(|a| a.loop_properties.get(k) == Some(v))
                })
            });
            if f.is_empty() {
                continue;
            }
            let prior = self.enrichment.get(lib, &p).and_then(|s| s.get(&key));
            if prior != Some(&f) {
                count += 1;
                if examples.len() < 4 {
                    examples.push(json!({"path":p,"fields":f}));
                }
            }
            additions.insert(p, f);
        }
        let removed = self
            .enrichment
            .libraries
            .get(lib)
            .into_iter()
            .flat_map(|s| s.iter())
            .filter(|(path, s)| s.contains_key(&key) && !additions.contains_key(*path))
            .count();
        let token = document::id();
        let result = json!({"preview_id":token,"matched":matched,"changed":count,"skipped":skipped,"removed_on_replace":removed,"examples":examples,"fields_available":additions.len()});
        std::sync::Arc::make_mut(&mut self.enrichment).pending = Some(Preview {
            library: lib.into(),
            key,
            token,
            rows: additions,
        });
        Ok(result)
    }
    pub fn attach_metadata_source(&mut self, lib: &str, token: &str) -> Result<Value> {
        let p = self
            .enrichment
            .pending
            .as_ref()
            .filter(|p| p.library == lib && p.token == token)
            .ok_or("Preview this source first")?;
        if p.rows.is_empty() {
            return Err("No matching additional fields to attach".into());
        }
        let mut next = self.enrichment.libraries.clone();
        let files = next.entry(lib.into()).or_default();
        files.retain(|_, s| {
            s.remove(&p.key);
            !s.is_empty()
        });
        for (path, f) in &p.rows {
            files
                .entry(path.clone())
                .or_default()
                .insert(p.key.clone(), f.clone());
        }
        let n = p.rows.len();
        let next = Store {
            libraries: next,
            pending: None,
        };
        document::atomic(
            &self.prefs.join("library-metadata-sources.json"),
            &serde_json::to_vec(&next).map_err(|e| e.to_string())?,
        )?;
        self.enrichment = std::sync::Arc::new(next);
        self.refresh_browser()?;
        Ok(json!({"attached_files":n}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::library_filters::Query;
    #[test]
    fn csv_preview_attach_and_reopen_without_audio_files() {
        let temp = tempfile::tempdir().unwrap();
        let prefs = temp.path().join("prefs");
        let mut w = Workspace::for_export(prefs.clone()).unwrap();
        std::sync::Arc::make_mut(&mut w.catalog)
            .libraries
            .push(Library {
                id: "demo".into(),
                root: temp.path().join("offline"),
                name: "Demo".into(),
                files: vec![
                    "A/kick.wav".into(),
                    "B/kick.wav".into(),
                    "Hollow Echoes.caf".into(),
                ],
                folders: vec![],
                midi_folders: vec![],
                file_stamps: None,
            });
        let path = temp.path().join("source.csv");
        fs::write(&path,"Sample,bpm,pack,notes\nHollow Echoes.caf,146,Drill Yard,\"long, dark\"\nkick.wav,99,X,ambiguous\n../else.wav,10,X,external\nA/kick.wav,99,X,duplicate\nA/kick.wav,96,Y,duplicate\n").unwrap();
        let pr = w
            .preview_metadata_source("demo", "csv", Some(&path), "Sample")
            .unwrap();
        assert_eq!(pr["matched"], 1);
        assert_eq!(pr["skipped"], 4);
        assert!(w.enrichment.get("demo", "Hollow Echoes.caf").is_none());
        assert!(
            w.attach_metadata_source("foreign", pr["preview_id"].as_str().unwrap())
                .is_err()
        );
        fs::remove_file(path).unwrap();
        w.attach_metadata_source("demo", pr["preview_id"].as_str().unwrap())
            .unwrap();
        let store = Store::load(&prefs).unwrap();
        let extra = store.get("demo", "Hollow Echoes.caf");
        for q in ["Hollow Echoes bpm:146 pack:Drill_Yard", "long, dark"] {
            assert!(
                Query::parse(q)
                    .unwrap()
                    .evaluate_sources("Hollow Echoes.caf", None, None, extra)
                    .is_some()
            );
        }
        for q in ["tag:dark", "bpm:145"] {
            assert!(
                Query::parse(q)
                    .unwrap()
                    .evaluate_sources("Hollow Echoes.caf", None, None, extra)
                    .is_none()
            );
        }
    }
}
