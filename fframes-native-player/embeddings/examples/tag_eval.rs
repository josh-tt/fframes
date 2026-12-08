//! Run with a profile path and a disposable output database. Never write to the input profile.
use fframes_embeddings::{Result, storage::Store, tags::*};
use rusqlite::Connection;
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let prefs = std::path::Path::new(&args[1]);
    let mut db = Connection::open(&args[2])?;
    let recipes = prepare(&db, prefs, pilot(), || Ok(()))?;
    let store = Store::reader(prefs)?;
    let lib = &args[3];
    let src = Connection::open_with_flags(
        prefs.join("audio-file-embeddings.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut q = src
        .prepare("SELECT path,stamp FROM files WHERE library=? AND error IS NULL ORDER BY path")?;
    let tx = db.transaction()?;
    tx.execute_batch(
        "DROP TABLE IF EXISTS predictions;CREATE TABLE predictions(path,stamp,single,term,score)",
    )?;
    let mut n = 0;
    for row in q.query_map([lib], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (p, s) = row?;
        for v in store.rows(lib, &p, &s, false)? {
            n += 1;
            for single in [true, false] {
                for (id, score) in classify(&recipes, &v.vector, single) {
                    tx.prepare_cached("INSERT INTO predictions VALUES(?,?,?,?,?)")?
                        .execute(rusqlite::params![p, s, single, id, score])?;
                }
            }
        }
    }
    tx.commit()?;
    println!("{n} files");
    Ok(())
}
