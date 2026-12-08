//! Reproducible warm, filtered SQLite scan benchmark without loading model weights.
use fframes_embeddings::{
    DIM, Result, cosine,
    storage::{Row, Store},
};
#[test]
fn filtered_exact_scan() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut db = Store::open(dir.path())?;
    let mut v = vec![0.; DIM];
    v[0] = 1.;
    let mut row = Row {
        slice: -1,
        start: 0,
        end: 48000,
        vector: v.clone(),
    };
    for i in 0..4096 {
        row.vector.rotate_right(1);
        db.replace(
            "pack",
            &i.to_string(),
            "v1",
            "[true,false,[]]",
            std::slice::from_ref(&row),
            None,
        )?;
    }
    drop(db);
    let db = Store::reader(dir.path())?;
    for _ in 0..2 {
        let start = std::time::Instant::now();
        let mut best = Vec::new();
        for i in (1..4096).step_by(2) {
            let rows = db.rows("pack", &i.to_string(), "v1", false)?;
            let score = cosine(&rows[0].vector, &v);
            if score > 0.99 {
                best.push(i);
            }
        }
        assert_eq!(best.len(), 8);
        eprintln!(
            "filtered exact scan 2048/4096 vectors: {:?}",
            start.elapsed()
        );
    }
    Ok(())
}
