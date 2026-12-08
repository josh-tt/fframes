//! Derived local data. File revisions and interval bounds are authoritative.
use crate::{DIM, Result, pack};
use rusqlite::{Connection, params};
use std::{path::Path, time::Duration};
const PREPROCESS: u32 = 1;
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
                    let blob: Vec<u8> = r.get(3)?;
                    if blob.len() != DIM * 4 {
                        return Err(rusqlite::Error::InvalidQuery);
                    }
                    let vector = blob
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|x| f32::from_le_bytes(*x))
                        .collect();
                    Ok(Row {
                        slice: r.get(0)?,
                        start: r.get(1)?,
                        end: r.get(2)?,
                        vector,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<Row>>>()?;
        if rows
            .iter()
            .any(|r| r.vector.len() != DIM || r.vector.iter().any(|v| !v.is_finite()))
        {
            return Err("Invalid cached vector length".into());
        }
        Ok(rows)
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
