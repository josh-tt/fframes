use fframes_native_player::projects::{
    Workspace,
    document::{self, Loaded},
};
use std::{fs, path::Path};

fn wave(p: &Path, value: i16) {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(1636u32.to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(1600u32.to_le_bytes());
    for _ in 0..800 {
        bytes.extend(value.to_le_bytes());
    }
    fs::write(p, bytes).unwrap();
}

#[test]
fn imported_assets_survive_moves_missing_files_and_independent_save_as() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let src = root.join("kick.wav");
    wave(&src, 200);
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    w.open(document::new_project(&root.join("Song")).unwrap())
        .unwrap();
    let track = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    let asset = w.import(&src, None).unwrap();
    let rid = w.place(&asset, &track, 33.01).unwrap();
    assert!((w.song().unwrap().doc.duration_seconds - 33.11).abs() < 1e-8);
    w.replay(false).unwrap();
    assert_eq!(w.song().unwrap().doc.duration_seconds, 32.);
    assert_eq!(w.song().unwrap().doc.assets.len(), 1);
    w.replay(true).unwrap();
    let cloned = document::save_as(w.song().unwrap(), &root.join("Copy")).unwrap();
    assert_ne!(cloned.doc.id, w.song().unwrap().doc.id);
    fs::remove_file(src).unwrap();
    fs::rename(root.join("Song"), root.join("Moved")).unwrap();
    let id = w.song().unwrap().doc.id.clone();
    w.locate_recent(&id, &root.join("Moved")).unwrap();
    let p = root
        .join("Moved")
        .join(&w.song().unwrap().doc.assets[0].path);
    fs::remove_file(p).unwrap();
    w.open(Loaded::open(&root.join("Moved")).unwrap()).unwrap();
    assert!(w.song().unwrap().media.audio.is_empty());
    assert!(w.place(&asset, &track, 1.).is_err());
    let replacement = root.join("different.wav");
    wave(&replacement, 400);
    w.import(&replacement, Some(&asset)).unwrap();
    let d = &w.song().unwrap().doc;
    assert_eq!(d.assets[0].id, asset);
    let r = &d.arrangement.tracks[0].regions[0];
    assert_eq!((&r.id, &r.sample), (&rid, &asset));
    assert_eq!(r.start, 33.01);
    assert!(
        Loaded::open(&root.join("Copy"))
            .unwrap()
            .media
            .audio
            .contains_key("kick.wav")
    );
}

#[test]
fn validate_before_switching_and_preserve_external_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("Song");
    let mut a = document::new_project(&p).unwrap();
    let mut b = Loaded::open(&p).unwrap();
    let mut d = a.doc.clone();
    d.title = "Changed".into();
    a.save(d).unwrap();
    let before = fs::read(&a.path).unwrap();
    assert!(b.save(b.doc.clone()).is_err());
    assert_eq!(fs::read(&a.path).unwrap(), before);
    let mut d = a.doc.clone();
    d.version += 1;
    assert!(d.validate().is_err());
    let mut d = a.doc.clone();
    d.assets.push(document::Asset {
        origin: None,
        id: "a".into(),
        name: "x.wav".into(),
        path: "Samples/../x.wav".into(),
    });
    assert!(d.validate().is_err());
    assert!(document::new_project(&p).is_err());
}

#[test]
fn recents_are_local_bounded_and_removal_keeps_document() {
    let tmp = tempfile::tempdir().unwrap();
    let prefs = tmp.path().join("prefs");
    let mut w = Workspace::new(prefs.clone()).unwrap();
    for i in 0..11 {
        w.open(document::new_project(&tmp.path().join(format!("Song{i}"))).unwrap())
            .unwrap();
    }
    assert_eq!(w.recents.len(), 10);
    let r = w.recents[0].clone();
    assert!(w.locate_recent(&r.id, &w.recents[1].path.clone()).is_err());
    w.remove_recent(&r.id).unwrap();
    assert!(r.path.exists());
    assert_eq!(Workspace::new(prefs).unwrap().recents.len(), 9);
}

#[test]
fn library_pools_are_scoped_portable_and_undoable() {
    use fframes_native_player::projects::library::Source;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let lib = root.join("Pack");
    for d in ["Kick", "Kicks", "Snare"] {
        fs::create_dir_all(lib.join(d)).unwrap();
        wave(&lib.join(d).join("hit.wav"), 42);
    }
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    let id = w.register_library(&lib).unwrap();
    assert_eq!(id, w.register_library(&lib).unwrap());
    let song = root.join("Song");
    w.open(document::new_project(&song).unwrap()).unwrap();
    let t = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    let src = |p: &str| Source {
        library: id.clone(),
        path: p.into(),
    };
    assert_eq!(w.search_pool(None, None, "", 0, 20).unwrap()["total"], 0);
    w.set_pool(None, Some(vec![src("Snare")])).unwrap();
    assert_eq!(w.pool_info(Some(&t), None).unwrap()["mode"], "song");
    w.set_pool(Some(&t), Some(vec![src("Kick")])).unwrap();
    assert_eq!(
        w.search_pool(Some(&t), None, "hit", 0, 20).unwrap()["total"],
        1
    );
    assert!(
        w.import_candidate(Some(&t), None, src("Kicks/hit.wav"))
            .is_err()
    );
    assert!(
        w.import_candidate(Some(&t), Some(&[src("")]), src("../escape.wav"))
            .is_err()
    );
    let asset = w
        .import_candidate(Some(&t), None, src("Kick/hit.wav"))
        .unwrap();
    assert_eq!(
        asset,
        w.import_candidate(Some(&t), None, src("Kick/hit.wav"))
            .unwrap()
    );
    assert!(
        w.import_candidate(Some(&t), Some(&[src("Snare")]), src("Snare/hit.wav"))
            .is_ok()
    );
    assert_eq!(w.pool_info(Some(&t), None).unwrap()["mode"], "track");
    w.set_pool(Some(&t), Some(vec![])).unwrap();
    assert_eq!(
        w.search_pool(Some(&t), None, "", 0, 20).unwrap()["total"],
        0
    );
    w.replay(false).unwrap();
    assert_eq!(
        w.search_pool(Some(&t), None, "", 0, 20).unwrap()["total"],
        1
    );
    fs::rename(&lib, root.join("Offline")).unwrap();
    assert_eq!(
        w.search_pool(Some(&t), None, "", 0, 20).unwrap()["total"],
        0
    );
    let loaded = Loaded::open(&song).unwrap();
    assert_eq!(loaded.doc.assets[0].origin, Some(src("Kick/hit.wav")));
    assert!(!loaded.media.audio.is_empty());
    let mut other = Workspace::new(root.join("other")).unwrap();
    other.open(loaded).unwrap();
    assert_eq!(other.pool_info(Some(&t), None).unwrap()["approved"], false);
}

#[test]
fn registered_child_owns_search_tree_and_file_resolution() {
    use fframes_native_player::projects::library::Source;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let root = dir.join("pack");
    let sub = root.join("nested");
    fs::create_dir_all(&sub).unwrap();
    wave(&sub.join("private.wav"), 10);
    let mut w = Workspace::new(dir.join("prefs")).unwrap();
    w.open(document::new_project(&dir.join("song")).unwrap())
        .unwrap();
    let parent = w.register_library(&root).unwrap();
    let child = w.start_scan(&sub).unwrap();
    for _ in 0..200 {
        if w.finish_scans() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let source = |library: &str, path: &str| Source {
        library: library.into(),
        path: path.into(),
    };
    let scopes = [source(&parent, "")];
    assert_eq!(
        w.search_pool(None, Some(&scopes), "", 0, 12).unwrap()["total"],
        0
    );
    assert!(
        w.candidate_path(None, Some(&scopes), &source(&parent, "nested/private.wav"))
            .is_err()
    );
    assert!(!w.tree().contains(&source(&parent, "nested")));
    assert!(
        w.candidate_path(
            None,
            Some(&[source(&child, "")]),
            &source(&child, "private.wav")
        )
        .is_ok()
    );
}
