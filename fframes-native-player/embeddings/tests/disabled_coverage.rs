use fframes_embeddings::{
    DIM, Result,
    storage::{Row, Store},
};

#[test]
fn disabling_indexing_retains_only_files_with_usable_vectors_in_coverage() -> Result<()> {
    let prefs = tempfile::tempdir()?;
    let mut db = Store::open(prefs.path())?;
    db.configure("kit", true, true)?;
    let row = Row {
        slice: 0,
        start: 0,
        end: 200,
        vector: vec![0.1; DIM],
    };
    db.replace("kit", "Hits/snare.wav", "v1", "cuts", &[row], None)?;
    db.replace("kit", "empty.wav", "v1", "cuts", &[], None)?;
    db.replace(
        "kit",
        "failed.wav",
        "v1",
        "cuts",
        &[],
        Some("decode failed"),
    )?;
    db.configure("kit", false, false)?;
    drop(db);
    let reader = Store::reader(prefs.path())?;
    assert_eq!(
        reader.cached_paths("kit")?,
        vec![("Hits/snare.wav".into(), "v1".into())]
    );
    assert!(reader.cached_paths("other")?.is_empty());
    Ok(())
}
