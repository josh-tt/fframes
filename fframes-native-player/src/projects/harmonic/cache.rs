//! Source bytes identify evidence. Library membership and search postings are separate.
use super::{music::*, *};
use fframes_embeddings::harmonic::{Detector, Frame, Pitch};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::io::Read;
pub(super) const LABELS: i32 = 1;
const DB: &str = "harmonics.sqlite";
pub(super) fn open(p: &Path) -> Any<Connection> {
    let c = Connection::open(p.join(DB))?;
    c.busy_timeout(std::time::Duration::from_secs(4))?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL;
 CREATE TABLE IF NOT EXISTS files(path TEXT PRIMARY KEY,stamp TEXT,id TEXT);
 CREATE TABLE IF NOT EXISTS evidence(id TEXT PRIMARY KEY,pcm BLOB,version INTEGER,report BLOB);
 CREATE TABLE IF NOT EXISTS terms(id TEXT,term TEXT, PRIMARY KEY(term,id));
 CREATE INDEX IF NOT EXISTS by_id ON terms(id);
 CREATE TABLE IF NOT EXISTS failed_files(lib TEXT,path TEXT,stamp TEXT,revision TEXT,error TEXT,PRIMARY KEY(lib,path));
 CREATE TABLE IF NOT EXISTS members(lib TEXT,path TEXT,stamp TEXT,id TEXT,PRIMARY KEY(lib,path));
 CREATE INDEX IF NOT EXISTS by_audio ON members(id);",
    )?;
    Ok(c)
}
/// Nonblocking lookup for Agent results. A miss never schedules analysis.
pub(crate) struct SummaryReader(Connection);
impl SummaryReader {
    pub(super) fn connection(&self) -> &Connection {
        &self.0
    }
    pub(crate) fn open(prefs: &Path) -> Option<Self> {
        let db =
            Connection::open_with_flags(prefs.join(DB), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .ok()?;
        db.busy_timeout(std::time::Duration::ZERO).ok()?;
        Some(Self(db))
    }

    pub(crate) fn library(&self, catalog: &Catalog, source: &Source) -> Option<Value> {
        let lib = catalog.get(&source.library).ok()?;
        let stamp = lib.file_stamps.as_ref()?.get(&source.path)?;
        self.lookup(
            &lib.root.join(&source.path),
            &serde_json::to_string(stamp).ok()?,
        )
    }

    pub(crate) fn project(&self, file: &Path) -> Option<Value> {
        self.lookup(file, &file_stamp(file).ok()?)
    }

    fn lookup(&self, path: &Path, stamp: &str) -> Option<Value> {
        let mut query = self
            .0
            .prepare_cached(
                "SELECT report FROM files JOIN evidence USING(id)
             WHERE path=? AND stamp=? AND version=? AND id LIKE ?",
            )
            .ok()?;
        let bytes: Vec<u8> = query
            .query_row(
                params![path.to_str()?, stamp, LABELS, format!("{}:%", backend::REV)],
                |r| r.get(0),
            )
            .ok()?;
        let report: Report = serde_json::from_slice(&bytes).ok()?;
        let mut labels = Vec::new();
        for chord in report.stable_chords() {
            if labels.last() != Some(&chord.label.as_str()) {
                labels.push(chord.label.as_str());
                if labels.len() == 4 {
                    break;
                }
            }
        }
        let mut pitches = report.notes.iter().map(|n| n.midi);
        let Some(first) = pitches.next() else {
            return Some(json!("none"));
        };
        let (lo, hi) = pitches.fold((first, first), |(lo, hi), n| (lo.min(n), hi.max(n)));
        let mut out = name(lo);
        if lo != hi {
            out.push('-');
            out.push_str(&name(hi));
        }
        for label in labels {
            out.push(' ');
            out.push_str(label);
        }
        Some(json!(out))
    }
}

fn unpack(bytes: &[u8]) -> impl Iterator<Item = Frame> + '_ {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let head = bytes.get(pos..pos + 5)?;
        pos += 5;
        let tick = u32::from_le_bytes(head[..4].try_into().ok()?);
        let end = pos + head[4] as usize * 3;
        let pitches = bytes
            .get(pos..end)?
            .chunks_exact(3)
            .filter(|p| (21..=108).contains(&p[0]))
            .map(|p| Pitch {
                midi: p[0],
                cents: p[1] as i8,
                strength: p[2],
            })
            .collect();
        pos = end;
        Some(Frame { tick, pitches })
    })
}
pub(super) fn analyze(
    c: &mut Connection,
    p: &Path,
    net: &mut Option<Detector>,
    file: &Path,
    mut check: impl FnMut() -> Any<()>,
) -> Any<(String, Report)> {
    check()?;
    let stamp = super::file_stamp(file)?;
    let path = file.to_str().ok_or("Invalid audio path")?;
    let cached: Option<String> = c
        .query_row(
            "SELECT id FROM files WHERE path=? AND stamp=?",
            params![path, stamp],
            |r| r.get(0),
        )
        .optional()?;
    let id = if let Some(id) = cached.filter(|id| id.starts_with(backend::REV)) {
        id
    } else {
        let mut f = std::fs::File::open(file)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; 128 * 1024];
        loop {
            check()?;
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        format!("{}:{:x}", backend::REV, hash.finalize())
    };
    let report: Option<Vec<u8>> = c
        .query_row(
            "SELECT report FROM evidence WHERE id=? AND version=?",
            params![id, LABELS],
            |r| r.get(0),
        )
        .optional()?;
    let out = if let Some(bytes) = report {
        serde_json::from_slice(&bytes)?
    } else {
        let raw: Option<Vec<u8>> = c
            .query_row("SELECT pcm FROM evidence WHERE id=?", [&id], |r| r.get(0))
            .optional()?;
        let bytes = if let Some(b) = raw {
            b
        } else {
            if net.is_none() {
                *net = Some(Detector::open(p)?)
            }
            let mut stream = net.as_mut().unwrap().stream();
            let mut bytes = vec![0; 8];
            let mut emit = |f: Frame| {
                bytes.extend_from_slice(&f.tick.to_le_bytes());
                bytes.push(f.pitches.len() as u8);
                for n in f.pitches {
                    bytes.extend([n.midi, n.cents as u8, n.strength]);
                }
            };
            use fframes::media::audio_decoder::{AudioDecoder, ChannelMode};
            let mut reader =
                AudioDecoder::new_with_channels(file, Some(44100), ChannelMode::KeepStereo)
                    .map_err(|e| format!("{e:?}"))?;
            let mut state: Any<()> = Ok(());
            let mut count = 0;
            reader
                .visit_channels(|ch| {
                    state = (|| {
                        check()?;
                        count += ch[0].len();
                        if ch.len() == 1 {
                            stream.push(&ch[0], &mut emit)
                        } else {
                            let mono: Vec<_> = ch[0]
                                .iter()
                                .zip(&ch[1])
                                .map(|(&a, &b)| f32::midpoint(a, b))
                                .collect();
                            stream.push(&mono, &mut emit)
                        }
                    })();
                    state.is_ok()
                })
                .map_err(|e| format!("{e:?}"))?;
            state?;
            if count == 0 {
                return Err("No audio frames".into());
            }
            stream.finish(&mut emit)?;
            bytes[..8].copy_from_slice(&(count as u64).to_le_bytes());
            bytes
        };
        let duration = u64::from_le_bytes(
            bytes
                .get(..8)
                .ok_or("Incomplete pitch evidence")?
                .try_into()?,
        ) as f64
            / 44100.;
        let mut result = Report {
            duration,
            notes: notes(unpack(&bytes[8..])),
            ..Default::default()
        };
        for n in &mut result.notes {
            n.end = n.end.min(duration)
        }
        result.finish();
        check()?;
        let tx = c.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO evidence VALUES(?,?,?,?)",
            params![id, bytes, LABELS, serde_json::to_vec(&result)?],
        )?;
        tx.execute("DELETE FROM terms WHERE id=?", [&id])?;
        for t in result.terms() {
            tx.execute("INSERT INTO terms VALUES(?,?)", params![id, t])?;
        }
        tx.commit()?;
        result
    };
    if super::file_stamp(file)? != stamp {
        return Err("Audio changed during analysis".into());
    }
    c.execute(
        "INSERT OR REPLACE INTO files VALUES(?,?,?)",
        params![path, stamp, id],
    )?;
    Ok((id, out))
}
pub(crate) fn matches(
    p: &Path,
    c: &Catalog,
    query: &str,
) -> Any<Option<BTreeMap<String, BTreeSet<String>>>> {
    let mut terms = query
        .split_whitespace()
        .filter(|s| is_term(s))
        .map(term)
        .collect::<Result<Vec<_>>>()?;
    if terms.is_empty() {
        return Ok(None);
    }
    if !backend::path(p).is_file() || !p.join(DB).exists() {
        return Err("Enable harmonic indexing for a library first".into());
    }
    let db = Connection::open_with_flags(p.join(DB), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let enabled = enabled(p);
    let mut found: Option<BTreeMap<String, BTreeSet<String>>> = None;
    let mut q=db.prepare("SELECT lib,path,stamp FROM terms JOIN members USING(id) JOIN evidence USING(id) WHERE term=? AND version=? AND id LIKE ?")?;
    for t in terms.drain(..) {
        let mut rows = q.query(params![t, LABELS, format!("{}:%", backend::REV)])?;
        let mut set = BTreeMap::<String, BTreeSet<String>>::new();
        while let Some(row) = rows.next()? {
            let l: String = row.get(0)?;
            let path: String = row.get(1)?;
            let stamp: String = row.get(2)?;
            if !enabled.contains(&l)
                || found
                    .as_ref()
                    .is_some_and(|m| !m.get(&l).is_some_and(|s| s.contains(&path)))
            {
                continue;
            }
            let Ok(lib) = c.get(&l) else { continue };
            if c.owns(lib, &path)
                && lib
                    .file_stamps
                    .as_ref()
                    .and_then(|s| s.get(&path))
                    .and_then(|x| serde_json::to_string(x).ok())
                    == Some(stamp)
            {
                set.entry(l).or_default().insert(path);
            }
        }
        found = Some(set);
    }
    Ok(found)
}
