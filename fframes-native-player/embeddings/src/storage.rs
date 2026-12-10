//! Derived local data. File revisions and interval bounds are authoritative.
use crate::{DIM, Result, pack};
use rusqlite::{Connection, params};
use std::{path::Path, time::Duration};
const PREPROCESS: u32 = 1;
pub const FILE_BATCH: usize = 300;

fn decode_vector(blob: &[u8]) -> rusqlite::Result<Vec<f32>> {
    if blob.len() != DIM * 4 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let vector = blob
        .as_chunks::<4>()
        .0
        .iter()
        .map(|x| f32::from_le_bytes(*x))
        .collect::<Vec<_>>();
    if vector.iter().any(|v| !v.is_finite()) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(vector)
}
pub struct Store(Connection);
#[derive(Debug, Clone)]
pub struct Row {
    pub slice: i64,
    pub start: usize,
    pub end: usize,
    pub vector: Vec<f32>,
}

impl Store {
    pub fn open(prefs: &Path) -> Result<Self> {
        let db = Connection::open(prefs.join("audio-file-embeddings.sqlite"))?;
        db.busy_timeout(Duration::from_secs(3))?;
        db.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE IF NOT EXISTS libraries(library TEXT PRIMARY KEY, files INTEGER NOT NULL,hits INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS files(library TEXT,path TEXT,stamp TEXT,model TEXT,preprocess INTEGER,intervals TEXT,error TEXT,PRIMARY KEY(library,path));
        CREATE TABLE IF NOT EXISTS vectors(library TEXT,path TEXT,detector TEXT,slice INTEGER,start INTEGER,end INTEGER,vector BLOB NOT NULL,PRIMARY KEY(library,path,detector,slice)) WITHOUT ROWID;")?;
        Ok(Self(db))
    }
    pub fn reader(prefs: &Path) -> Result<Self> {
        let path = prefs.join("audio-file-embeddings.sqlite");
        if !path.is_file() {
            return Err("No semantic index. Enable indexing for a library first.".into());
        }
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(3))?;
        db.execute_batch("BEGIN DEFERRED")?;
        Ok(Self(db))
    }
    pub fn compact(&self) -> Result<()> {
        self.0
            .execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE)")?;
        Ok(())
    }
    pub fn forget(&self, library: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM libraries WHERE library=?", [library])?;
        Ok(())
    }
    pub fn retry_errors(&self) -> Result<()> {
        self.0
            .execute("DELETE FROM files WHERE error IS NOT NULL", [])?;
        Ok(())
    }
    pub fn configure(&self, lib: &str, files: bool, hits: bool) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO libraries VALUES(?,?,?)",
            params![lib, files, hits],
        )?;
        Ok(())
    }
    pub fn libraries(&self) -> Result<Vec<(String, bool, bool)>> {
        let mut q = self
            .0
            .prepare("SELECT library,files,hits FROM libraries ORDER BY library")?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    /// File headers with usable cached vectors. Never reads the vector blobs.
    pub fn cached_paths(&self, lib: &str) -> Result<Vec<(String, String)>> {
        let mut q = self.0.prepare("SELECT f.path,f.stamp FROM files f WHERE f.library=?1 AND f.model=?2 AND f.preprocess=?3 AND f.error IS NULL AND EXISTS(SELECT 1 FROM vectors v WHERE v.library=f.library AND v.path=f.path)")?;
        Ok(q.query_map(params![lib, pack::REVISION, PREPROCESS], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn cached_failure(
        &self,
        lib: &str,
        path: &str,
        stamp: &str,
        intervals: &str,
    ) -> Result<Option<bool>> {
        use rusqlite::OptionalExtension;
        Ok(self.0.prepare_cached("SELECT error IS NOT NULL FROM files WHERE library=? AND path=? AND stamp=? AND model=? AND preprocess=? AND intervals=?")?.query_row(params![lib,path,stamp,pack::REVISION,PREPROCESS,intervals],|r|r.get(0)).optional()?)
    }
    pub fn current(&self, lib: &str, path: &str, stamp: &str, intervals: &str) -> Result<bool> {
        Ok(self.0.query_row("SELECT EXISTS(SELECT 1 FROM files WHERE library=? AND path=? AND stamp=? AND model=? AND preprocess=? AND intervals=?)",params![lib,path,stamp,pack::REVISION,PREPROCESS,intervals],|r|r.get(0))?)
    }
    pub fn replace(
        &mut self,
        lib: &str,
        path: &str,
        stamp: &str,
        intervals: &str,
        rows: &[Row],
        error: Option<&str>,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute(
            "DELETE FROM vectors WHERE library=? AND path=?",
            params![lib, path],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO files VALUES(?,?,?,?,?,?,?)",
            params![
                lib,
                path,
                stamp,
                pack::REVISION,
                PREPROCESS,
                intervals,
                error
            ],
        )?;
        for r in rows {
            if r.vector.len() != DIM || r.vector.iter().any(|v| !v.is_finite()) || r.end <= r.start
            {
                return Err("Invalid embedding row".into());
            }
            let bytes: Vec<u8> = r.vector.iter().flat_map(|v| v.to_le_bytes()).collect();
            tx.execute(
                "INSERT INTO vectors VALUES(?,?,?,?,?,?,?)",
                params![
                    lib,
                    path,
                    if r.slice < 0 { "file" } else { "default_onset" },
                    r.slice,
                    r.start,
                    r.end,
                    bytes
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn rows(&self, lib: &str, path: &str, stamp: &str, hits: bool) -> Result<Vec<Row>> {
        let mut q=self.0.prepare_cached("SELECT slice,start,end,vector FROM vectors JOIN files USING(library,path) WHERE library=? AND path=? AND stamp=? AND model=? AND preprocess=? AND detector=? AND error IS NULL ORDER BY slice")?;
        let rows = q
            .query_map(
                params![
                    lib,
                    path,
                    stamp,
                    pack::REVISION,
                    PREPROCESS,
                    if hits { "default_onset" } else { "file" }
                ],
                |r| {
                    let vector = decode_vector(r.get_ref(3)?.as_blob()?)?;
                    Ok(Row {
                        slice: r.get(0)?,
                        start: r.get(1)?,
                        end: r.get(2)?,
                        vector,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<Row>>>()?;
        Ok(rows)
    }

    /// Fetch only the requested whole-file rows, preserving input positions and misses.
    /// Three bound parameters per entry keep each statement below SQLite's legacy limit.
    pub fn whole_files(&self, keys: &[(&str, &str, &str)]) -> Result<Vec<Option<Row>>> {
        let mut output = vec![None; keys.len()];
        for (chunk, slots) in keys.chunks(FILE_BATCH).zip(output.chunks_mut(FILE_BATCH)) {
            let values = (0..chunk.len())
                .map(|i| format!("({i},?,?,?)"))
                .collect::<Vec<_>>()
                .join(",");
            let mut statement = self.0.prepare_cached(&format!(
                "WITH wanted(idx,library,path,stamp) AS (VALUES {values})
                 SELECT w.idx,v.start,v.end,v.vector FROM wanted w
                 JOIN files f ON f.library=w.library AND f.path=w.path AND f.stamp=w.stamp
                 JOIN vectors v ON v.library=w.library AND v.path=w.path
                 WHERE f.model=? AND f.preprocess=? AND f.error IS NULL
                 AND v.detector='file' AND v.slice=-1"
            ))?;
            let mut args: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(chunk.len() * 3 + 2);
            for (lib, path, stamp) in chunk {
                args.extend([lib as &dyn rusqlite::ToSql, path, stamp]);
            }
            args.push(&pack::REVISION);
            args.push(&PREPROCESS);
            let mut rows = statement.query(args.as_slice())?;
            while let Some(row) = rows.next()? {
                let index: usize = row.get(0)?;
                slots[index] = Some(Row {
                    slice: -1,
                    start: row.get(1)?,
                    end: row.get(2)?,
                    vector: decode_vector(row.get_ref(3)?.as_blob()?)?,
                });
            }
        }
        Ok(output)
    }
    pub fn details(&self, lib: &str) -> Result<(usize, usize)> {
        Ok(self.0.query_row("SELECT (SELECT coalesce(sum(length(vector)),0) FROM vectors WHERE library=?1),count(*) FROM files WHERE library=?1 AND error IS NULL AND json_extract(intervals,'$[1]')=1 AND json_array_length(intervals,'$[2]')=0",[lib],|r|Ok((r.get(0)?,r.get(1)?)))?)
    }
    pub fn counts(&self, lib: &str) -> Result<(usize, usize, usize)> {
        Ok(self.0.query_row("SELECT count(*),(SELECT count(*) FROM vectors WHERE library=?),count(error) FROM files WHERE library=?",params![lib,lib],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?)
    }
    pub fn paths(&self, lib: &str) -> Result<Vec<String>> {
        let mut q = self.0.prepare("SELECT path FROM files WHERE library=?")?;
        Ok(q.query_map([lib], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn retire(&mut self, lib: &str, path: Option<&str>) -> Result<()> {
        let tx = self.0.transaction()?;
        for table in ["files", "vectors"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE library=? AND (?2 IS NULL OR path=?2)"),
                params![lib, path],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bulk_whole_files_keep_order_scope_and_snapshot() -> Result<()> {
        let prefs = tempfile::tempdir()?;
        let mut writer = Store::open(prefs.path())?;
        let mut row = Row {
            slice: -1,
            start: 0,
            end: 48000,
            vector: vec![0.25; DIM],
        };
        writer.replace("a", "kick", "v1", "sig", &[row.clone()], None)?;
        row.slice = 0;
        writer.replace("b", "kick", "v1", "sig", &[row.clone()], None)?;
        writer.replace("a", "failed", "v1", "sig", &[], Some("bad"))?;
        let reader = Store::reader(prefs.path())?;
        let mut keys = vec![("a", "missing", "v1"); FILE_BATCH + 1];
        keys[0] = ("a", "kick", "v1");
        keys[1] = ("a", "kick", "v2");
        keys[2] = ("b", "kick", "v1");
        keys[3] = ("a", "failed", "v1");
        keys[FILE_BATCH] = keys[0];
        let rows = reader.whole_files(&keys)?;
        assert_eq!(rows[0].as_ref().unwrap().end, 48000);
        assert!(rows[1..FILE_BATCH].iter().all(Option::is_none));
        assert_eq!(rows[FILE_BATCH].as_ref().unwrap().vector, row.vector);
        writer.retire("a", None)?;
        assert!(reader.whole_files(&keys[..1])?[0].is_some());
        assert!(Store::reader(prefs.path())?.whole_files(&keys[..1])?[0].is_none());
        Ok(())
    }

    #[test]
    fn revision_and_slice_list_survive_restart_and_clear() -> Result<()> {
        let prefs = tempfile::tempdir()?;
        let mut s = Store::open(prefs.path())?;
        s.configure("lib", true, true)?;
        let row = Row {
            slice: 2,
            start: 48,
            end: 960,
            vector: vec![0.25; DIM],
        };
        s.replace("lib", "a", "v1", "cuts1", &[row], None)?;
        drop(s);
        let mut s = Store::open(prefs.path())?;
        assert_eq!(s.libraries()?, vec![("lib".into(), true, true)]);
        assert!(s.current("lib", "a", "v1", "cuts1")?);
        assert!(!s.current("lib", "a", "v1", "cuts2")?);
        assert!(s.rows("lib", "a", "v2", true)?.is_empty());
        assert_eq!(s.rows("lib", "a", "v1", true)?[0].end, 960);
        s.retire("lib", Some("a"))?;
        assert_eq!(s.counts("lib")?, (0, 0, 0));
        Ok(())
    }
}
