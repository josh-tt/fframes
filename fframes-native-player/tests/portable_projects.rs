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
    assert!(w.song().unwrap().media.is_empty());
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
            .get("kick.wav")
            .is_some()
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
        roll_sha256: None,
        loop_bpm: None,
        origin: None,
        processing: None,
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
    assert!(!loaded.media.is_empty());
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
        w.finish_scans();
        if w.catalog.get(&child).is_ok() {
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

#[test]
fn roll_is_atomic_groups_repeated_hits_and_replays_exact_assets() {
    use fframes_native_player::projects::library::Source;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let folder = dir.join("Pack");
    fs::create_dir(&folder).unwrap();
    wave(&folder.join("one.wav"), 100);
    wave(&dir.join("external.wav"), 100);
    let mut w = Workspace::new(dir.join("prefs")).unwrap();
    w.open(document::new_project(&dir.join("Song")).unwrap())
        .unwrap();
    let t = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    let other = w.add_audio_tracks(1, None).unwrap().remove(0);
    let old = w.import(&dir.join("external.wav"), None).unwrap();
    let a = w.place(&old, &t, 0.01).unwrap();
    let b = w.place(&old, &t, 1.01).unwrap();
    let c = w.place(&old, &other, 0.).unwrap();
    let root = w.register_library(&folder).unwrap();
    w.set_pool(
        Some(&t),
        Some(vec![Source {
            library: root,
            path: "".into(),
        }]),
    )
    .unwrap();
    let original = w.song().unwrap().bytes.clone();
    assert!(w.roll(&t, true, &[]).is_err());
    assert!(w.roll(&t, false, &[c]).is_err());
    assert_eq!(w.song().unwrap().bytes, original);
    wave(&folder.join("two.wav"), 300);
    w.register_library(&folder).unwrap();
    w.begin_generation();
    let change = w.roll(&t, false, &[a, b]).unwrap();
    assert!(!w.needs_reload());
    assert_eq!(change["pool_origin"], "track");
    assert!(change.get("scope").is_none());
    let changes = change["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["new_asset_id"], changes[1]["new_asset_id"]);
    assert_ne!(changes[0]["new_asset_id"], old);
    let new = changes[0]["new_asset_id"].as_str().unwrap().to_string();
    let check = |w: &Workspace, key: &str| {
        let d = &w.song().unwrap().doc;
        let rs = &d.arrangement.tracks[0].regions;
        assert_eq!(rs[0].sample, key);
        assert_eq!(rs[0].start, 0.01);
        assert_eq!(rs[1].sample, key);
        assert_eq!(d.arrangement.tracks[1].regions[0].sample, old);
    };
    check(&w, &new);
    fs::rename(&folder, dir.join("offline")).unwrap();
    assert!(w.roll(&t, true, &[]).is_err());
    w.replay(false).unwrap();
    assert!(!w.needs_reload());
    check(&w, &old);
    assert!(!w.song().unwrap().doc.assets.iter().any(|a| a.id == new));
    w.replay(true).unwrap();
    assert!(w.song().unwrap().doc.assets.iter().any(|a| a.id == new));
    assert!(!w.needs_reload());
    check(&w, &new);
    assert_eq!(
        Loaded::open(&dir.join("Song"))
            .unwrap()
            .doc
            .arrangement
            .tracks[0]
            .regions[0]
            .sample,
        new
    );
}

#[test]
fn original_library_folder_roll_uses_direct_siblings_per_asset_without_a_pool() {
    use fframes_native_player::projects::library::TrackRollSource::{
        AssignedPool, OriginalLibraryFolder,
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let pack = root.join("Pack");
    for (folder, level) in [("Kicks", 10), ("Claps", 20), ("Kicks/Sub", 30)] {
        let folder = pack.join(folder);
        fs::create_dir_all(&folder).unwrap();
        wave(&folder.join("a.wav"), level);
        if level != 20 {
            wave(&folder.join("b.wav"), level + 1);
        }
    }
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    w.open(document::new_project(&root.join("Song")).unwrap())
        .unwrap();
    w.register_library(&pack).unwrap();
    let t = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    let kick = w.import(&pack.join("Kicks/a.wav"), None).unwrap();
    let clap = w.import(&pack.join("Claps/a.wav"), None).unwrap();
    for (i, id) in [&kick, &kick, &clap].into_iter().enumerate() {
        w.place(id, &t, i as f64).unwrap();
    }
    assert_eq!(w.track_roll_source(&t).unwrap(), AssignedPool);
    let pool = w.pool_info(Some(&t), None).unwrap();
    w.set_track_roll_state(
        std::slice::from_ref(&t),
        &fframes_native_player::projects::library::RollChange::Source {
            source: OriginalLibraryFolder,
        },
    )
    .unwrap();
    w.replay(false).unwrap();
    assert_eq!(w.track_roll_source(&t).unwrap(), AssignedPool);
    w.replay(true).unwrap();
    assert_eq!(w.pool_info(Some(&t), None).unwrap(), pool);
    let before = w.song().unwrap().bytes.clone();
    assert!(
        w.roll(&t, true, &[])
            .unwrap_err()
            .contains("No alternative")
    );
    assert_eq!(before, w.song().unwrap().bytes);
    wave(&pack.join("Claps/b.wav"), 21);
    w.register_library(&pack).unwrap();
    let reply = w.roll(&t, true, &[]).unwrap();
    assert_eq!(reply.get("pool_origin"), Some(&serde_json::Value::Null));
    assert_eq!(reply["roll_source"], "original-library-folder");
    let changes = reply["changes"].as_array().unwrap().clone();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0]["new_asset_id"], changes[1]["new_asset_id"]);
    for c in changes {
        let a = w
            .song()
            .unwrap()
            .doc
            .assets
            .iter()
            .find(|a| c["new_asset_id"] == a.id)
            .unwrap();
        assert_eq!(
            a.origin.as_ref().unwrap().path,
            if c["old_asset_id"] == kick {
                "Kicks/b.wav"
            } else {
                "Claps/b.wav"
            }
        );
    }
    assert_eq!(
        Loaded::open(&root.join("Song"))
            .unwrap()
            .doc
            .pools
            .track_roll_sources[&t],
        OriginalLibraryFolder
    );
    fs::rename(&pack, root.join("offline")).unwrap();
    assert!(w.roll(&t, true, &[]).unwrap_err().contains("offline"));
}

#[test]
fn drill_down_rules_inherit_exclude_and_follow_new_files() {
    use fframes_native_player::projects::library::{LibraryLayout, Source};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let pack = root.join("Pack");
    for (dir, level) in [("Drums/Kicks", 20), ("Drums/Snares", 30)] {
        let p = pack.join(dir);
        fs::create_dir_all(&p).unwrap();
        wave(&p.join("hit.wav"), level);
    }
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    let song = root.join("Song");
    w.open(document::new_project(&song).unwrap()).unwrap();
    let id = w.register_library(&pack).unwrap();
    let t = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    let loc = |path: &str| Source {
        library: id.clone(),
        path: path.into(),
    };
    w.set_folder_included(None, loc("Drums"), true).unwrap();
    w.set_folder_included(Some(&t), loc("Drums/Kicks"), true)
        .unwrap();
    assert_eq!(w.pool_info(Some(&t), None).unwrap()["mode"], "song");
    w.set_folder_included(Some(&t), loc("Drums/Snares"), false)
        .unwrap();
    w.set_folder_included(Some(&t), loc("Drums/Snares"), false)
        .unwrap();
    assert_eq!(w.search_pool(None, None, "", 0, 20).unwrap()["total"], 2);
    assert_eq!(
        w.search_pool(Some(&t), None, "", 0, 20).unwrap()["total"],
        1
    );
    let snare = loc("Drums/Snares/hit.wav");
    assert!(w.candidate_path(Some(&t), None, &snare).is_err());
    assert!(w.candidate_path(Some(&t), Some(&[loc("")]), &snare).is_ok());
    fs::create_dir(pack.join("Drums/Toms")).unwrap();
    wave(&pack.join("Drums/Toms/hit.wav"), 40);
    w.register_library(&pack).unwrap();
    assert_eq!(
        w.search_pool(Some(&t), None, "", 0, 20).unwrap()["total"],
        2
    );
    w.library_browser(true, Some(t.clone()), "".into()).unwrap();
    let entries = |w: &Workspace| {
        w.browser
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .map(|e| (e.name.clone(), e.membership))
            .collect::<Vec<_>>()
    };
    assert_eq!(entries(&w), vec![("Pack".into(), Some("partial"))]);
    w.navigate_folder(Some(loc(""))).unwrap();
    assert_eq!(entries(&w), vec![("Drums".into(), Some("partial"))]);
    w.browser.as_mut().unwrap().scroll = 12.;
    w.browser.as_mut().unwrap().layout = LibraryLayout::Grid;
    w.navigate_folder(Some(loc("Drums"))).unwrap();
    assert_eq!(
        entries(&w),
        vec![
            ("Kicks".into(), Some("full")),
            ("Snares".into(), Some("none")),
            ("Toms".into(), Some("full"))
        ]
    );
    w.navigate_folder(Some(loc(""))).unwrap();
    let b = w.browser.as_ref().unwrap();
    assert_eq!(b.scroll, 12.);
    assert_eq!(b.selected, Some(loc("Drums")));
    assert_eq!(b.layout, LibraryLayout::Grid);
    w.replay(false).unwrap();
    assert_eq!(w.pool_info(Some(&t), None).unwrap()["mode"], "song");
    w.replay(true).unwrap();
    assert_eq!(entries(&w), vec![("Drums".into(), Some("partial"))]);
    w.library_browser(true, Some(t.clone()), "hit".into())
        .unwrap();
    assert_eq!(entries(&w).len(), 3);
    w.open(Loaded::open(&song).unwrap()).unwrap();
    assert_eq!(
        w.search_pool(Some(&t), None, "", 0, 20).unwrap()["total"],
        2
    );
    w.set_folder_included(Some(&t), loc("Drums"), true).unwrap();
    assert_eq!(
        w.search_pool(Some(&t), None, "", 0, 20).unwrap()["total"],
        3
    );
}

#[test]
fn excluded_sample_cannot_be_rolled_or_reapproved_by_editing_the_document() {
    use fframes_native_player::projects::library::Source;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let pack = dir.join("Drums");
    fs::create_dir_all(pack.join("Snares")).unwrap();
    wave(&pack.join("a.wav"), 10);
    wave(&pack.join("Snares/b.wav"), 20);
    let song = dir.join("Song");
    let mut w = Workspace::new(dir.join("prefs")).unwrap();
    w.open(document::new_project(&song).unwrap()).unwrap();
    let id = w.register_library(&pack).unwrap();
    let track = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    let a = w.import(&pack.join("a.wav"), None).unwrap();
    w.place(&a, &track, 0.).unwrap();
    let folder = |path: &str| Source {
        library: id.clone(),
        path: path.into(),
    };
    w.set_folder_included(None, folder(""), true).unwrap();
    w.set_folder_included(None, folder("Snares"), false)
        .unwrap();
    assert!(
        w.roll(&track, true, &[])
            .unwrap_err()
            .contains("No alternative")
    );
    let path = song.join("Project.json");
    let mut edited: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    edited["pools"]["song"]
        .as_object_mut()
        .unwrap()
        .remove("exclusions");
    fs::write(&path, serde_json::to_vec(&edited).unwrap()).unwrap();
    w.open(Loaded::open(&song).unwrap()).unwrap();
    assert_eq!(w.pool_info(None, None).unwrap()["approved"], false);
    assert!(w.roll(&track, true, &[]).is_err());
}

#[test]
fn embedded_metadata_is_shared_searchable_and_independent_of_analysis() {
    use fframes_native_player::projects::library::Source;
    use std::time::{Duration, Instant};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let pack = root.join("Pack");
    fs::create_dir(&pack).unwrap();
    let prefs = root.join("prefs");
    let file = pack.join("hit.wav");
    fn tagged(path: &Path, title: &str) {
        wave(path, 24);
        let mut b = fs::read(path).unwrap();
        fn chunk(b: &mut Vec<u8>, k: &[u8], v: &[u8]) {
            b.extend(k);
            b.extend((v.len() as u32).to_le_bytes());
            b.extend(v);
            if v.len() % 2 == 1 {
                b.push(0)
            }
        }
        let mut info = b"INFO".to_vec();
        chunk(&mut info, b"INAM", title.as_bytes());
        chunk(&mut info, b"IKEY", b"metallic");
        chunk(&mut b, b"LIST", &info);
        let mut bw = vec![0; 602];
        bw[256..262].copy_from_slice(b"Studio");
        bw[338..346].copy_from_slice(&48000u64.to_le_bytes());
        bw[346] = 1;
        chunk(&mut b, b"bext", &bw);
        let len = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&len.to_le_bytes());
        fs::write(path, b).unwrap();
    }
    fn settle(w: &mut Workspace, index: usize, count: usize) {
        let now = Instant::now();
        loop {
            w.finish_scans();
            let libraries = w.list_libraries();
            let lib = &libraries["libraries"][index];
            let metadata = &lib["audio_file_metadata_progress"];
            let analysis = &lib["audio_file_analysis_progress"];
            if metadata["total"] == count && metadata["pending"] == 0 && analysis["pending"] == 0 {
                break;
            }
            // Both workers compete with parallel portable-project tests on Windows CI.
            let timeout = Duration::from_secs(if cfg!(windows) { 30 } else { 5 });
            assert!(
                now.elapsed() < timeout,
                "Expected {count} files, metadata {metadata}, analysis {analysis}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    tagged(&file, "Copper");
    wave(&pack.join("untagged.wav"), 24);
    fs::write(pack.join("broken.wav"), b"not audio").unwrap();
    let mut w = Workspace::new(prefs.clone()).unwrap();
    w.open(document::new_project(&root.join("song")).unwrap())
        .unwrap();
    let id = w.register_library(&pack).unwrap();
    let source = |p: &str| Source {
        library: id.clone(),
        path: p.into(),
    };
    settle(&mut w, 0, 3);
    let read = |w: &Workspace, p: &str| w.library_sample_metadata(&source(p)).unwrap();
    let r = read(&w, "hit.wav");
    assert_eq!(r["audio_file_metadata"]["tags"]["title"], "Copper");
    assert_eq!(r["audio_file_metadata"]["tags"]["keywords"], "metallic");
    assert_eq!(
        r["audio_file_metadata"]["broadcast_wave"]["originator"],
        "Studio"
    );
    assert_eq!(
        r["audio_file_metadata"]["broadcast_wave"]["time_reference_samples"],
        "48000"
    );
    assert_eq!(r["audio_file_properties"]["sample_rate_hz"], 8000);
    assert_eq!(r["audio_file_properties"]["channels"], 1);
    assert_eq!(r["audio_file_properties"]["duration_seconds"], 0.1);
    let measured = w.library_sample_analysis(&source("hit.wav")).unwrap();
    assert_eq!(
        measured["audio_file_analysis_status"], "ready",
        "{measured}"
    );
    assert_eq!(
        measured["audio_file_analysis"],
        w.library_sample_analysis(&source("untagged.wav")).unwrap()["audio_file_analysis"]
    );
    assert_eq!(
        w.library_sample_analysis(&source("broken.wav")).unwrap()["audio_file_analysis_status"],
        "failed"
    );
    assert!(r["audio_file_analysis"].is_null());
    assert_eq!(
        read(&w, "untagged.wav")["audio_file_metadata_status"],
        "ready"
    );
    assert_eq!(
        read(&w, "broken.wav")["audio_file_metadata_status"],
        "failed"
    );
    let results = w
        .search_pool(None, Some(&[source("")]), "Copper", 0, 10)
        .unwrap();
    assert_eq!(results["total"], 1);
    assert_eq!(results["audio_file_metadata_progress"]["failed"], 1);
    // Reopening another song reads the cache even with the source drive offline.
    drop(w);
    fs::rename(&pack, root.join("detached")).unwrap();
    let mut w = Workspace::new(prefs).unwrap();
    w.open(document::new_project(&root.join("second")).unwrap())
        .unwrap();
    settle(&mut w, 0, 3);
    assert_eq!(read(&w, "hit.wav"), r);
    assert_eq!(
        w.library_sample_analysis(&source("hit.wav")).unwrap(),
        measured
    );
    fs::rename(root.join("detached"), &pack).unwrap();
    tagged(&file, "New title");
    fs::remove_file(pack.join("broken.wav")).unwrap();
    w.register_library(&pack).unwrap();
    settle(&mut w, 0, 2);
    assert_eq!(
        read(&w, "hit.wav")["audio_file_metadata"]["tags"]["title"],
        "New title"
    );
    assert!(w.library_sample_metadata(&source("broken.wav")).is_err());
    assert_eq!(w.song().unwrap().doc.assets.len(), 0);
}

#[test]
fn filtered_pool_and_browser_agree_after_cache_reopen() {
    use fframes_native_player::projects::library::Source;
    use std::time::{Duration, Instant};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let pack = root.join("pack");
    fs::create_dir(&pack).unwrap();
    let path = pack.join("tone.wav");
    wave(&path, 0);
    let mut bytes = fs::read(&path).unwrap();
    bytes.truncate(44);
    let n = 44100u32;
    bytes[4..8].copy_from_slice(&(36 + n * 2).to_le_bytes());
    bytes[24..28].copy_from_slice(&n.to_le_bytes());
    bytes[28..32].copy_from_slice(&(n * 2).to_le_bytes());
    bytes[40..44].copy_from_slice(&(n * 2).to_le_bytes());
    for i in 0..n {
        let amplitude = if i % 22050 < 4000 { 0. } else { 14000. };
        bytes.extend(
            ((amplitude * (std::f64::consts::TAU * 440. * i as f64 / n as f64).sin()) as i16)
                .to_le_bytes(),
        );
    }
    fs::write(&path, bytes).unwrap();
    wave(&pack.join("unpitched.wav"), 0);
    let prefs = root.join("prefs");
    let mut w = Workspace::new(prefs.clone()).unwrap();
    let song = root.join("song");
    w.open(document::new_project(&song).unwrap()).unwrap();
    let id = w.register_library(&pack).unwrap();
    let scope = Source {
        library: id,
        path: String::new(),
    };
    let q = "hit-note:A duration:900ms..1s density:1.. attack:..1s";
    let check = |w: &mut Workspace| {
        let start = Instant::now();
        loop {
            w.finish_scans();
            let p = &w.list_libraries()["libraries"][0]["audio_file_analysis_progress"];
            if p["ready"] == 2 {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{p}");
            std::thread::sleep(Duration::from_millis(10));
        }
        let result = w
            .search_pool(None, Some(std::slice::from_ref(&scope)), q, 0, 10)
            .unwrap();
        assert_eq!(result["total"], 1, "{result}");
        let hit = result["results"][0]["first_matching_slice_index"]
            .as_u64()
            .unwrap() as usize;
        let s = Source {
            library: scope.library.clone(),
            path: "tone.wav".into(),
        };
        assert!(w.library_sample_analysis(&s).unwrap()["audio_file_analysis"]["slices"][hit]["families"]["pitch"]["median_voiced_pitch_hz"].as_f64().is_some_and(|hz|(hz-440.).abs()<12.));
        w.library_browser(true, None, q.into()).unwrap();
        let b = w.browser.as_ref().unwrap();
        assert_eq!(b.entries.len(), 1);
        assert_eq!(b.entries[0].first_matching_slice_index, Some(hit));
        assert!(
            w.search_pool(
                None,
                Some(std::slice::from_ref(&scope)),
                "duration:bad",
                0,
                10
            )
            .is_err()
        );
        assert_eq!(
            w.search_pool(None, Some(std::slice::from_ref(&scope)), "bpm:172", 0, 10)
                .unwrap()["total"],
            0
        );
    };
    check(&mut w);
    drop(w);
    let mut w = Workspace::new(prefs).unwrap();
    w.open(Loaded::open(&song).unwrap()).unwrap();
    check(&mut w);
}

#[test]
fn imported_pool_diagnosis_and_track_repair_preserve_song() {
    use fframes_native_player::projects::library::Source;
    let tmp = tempfile::tempdir().unwrap();
    let song = tmp.path().join("Song");
    let first = document::new_project(&song).unwrap();
    let path = first.path.clone();
    let mut w = Workspace::new(tmp.path().join("original-prefs")).unwrap();
    w.open(first).unwrap();
    let pack = tmp.path().join("Pack");
    fs::create_dir(&pack).unwrap();
    wave(&pack.join("kick.wav"), 20);
    let old = Source {
        library: w.register_library(&pack).unwrap(),
        path: String::new(),
    };
    w.set_pool(None, Some(vec![old])).unwrap();
    let track = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    drop(w);
    let mut w = Workspace::new(tmp.path().join("other-prefs")).unwrap();
    w.open(Loaded::open(&path).unwrap()).unwrap();
    let before = w.pool_info(None, None).unwrap();
    assert_eq!(before["approved"], false);
    assert_eq!(before["scopes"][0]["status"], "unknown_library");
    assert_eq!(w.pool_info(Some(&track), None).unwrap()["inherited"], true);
    let local = Source {
        library: w.register_library(&pack).unwrap(),
        path: String::new(),
    };
    w.set_pool(Some(&track), Some(vec![local])).unwrap();
    let repaired = w.pool_info(Some(&track), None).unwrap();
    assert_eq!(repaired["approved"], true);
    assert_eq!(repaired["scopes"][0]["status"], "online");
    assert_eq!(w.pool_info(None, None).unwrap(), before);
    fs::rename(&pack, tmp.path().join("Offline")).unwrap();
    assert_eq!(
        w.pool_info(Some(&track), None).unwrap()["scopes"][0]["status"],
        "library_offline"
    );
}

#[test]
fn pool_checkbox_allows_other_approved_folders_to_be_offline() {
    use fframes_native_player::projects::library::Source;
    let tmp = tempfile::tempdir().unwrap();
    let mut w = Workspace::new(tmp.path().join("prefs")).unwrap();
    w.open(document::new_project(&tmp.path().join("Song")).unwrap())
        .unwrap();
    let mut register = |name: &str| {
        let path = tmp.path().join(name);
        fs::create_dir(&path).unwrap();
        wave(&path.join("hit.wav"), 20);
        Source {
            library: w.register_library(&path).unwrap(),
            path: String::new(),
        }
    };
    let old = register("Old pack");
    let alpha = register("Alpha Waves");
    w.set_folder_included(None, old.clone(), true).unwrap();
    fs::rename(tmp.path().join("Old pack"), tmp.path().join("Offline")).unwrap();
    let track = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    w.set_folder_included(Some(&track), alpha.clone(), true)
        .unwrap();
    assert_eq!(
        w.pool_info(Some(&track), None).unwrap()["scopes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        w.pool_info(None, None).unwrap()["scopes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    w.set_folder_included(Some(&track), old.clone(), false)
        .unwrap();
    let err = w.set_folder_included(Some(&track), old, true).unwrap_err();
    assert!(err.contains("Old pack") && err.contains("refresh"), "{err}");
}

#[test]
fn offline_library_reports_location_and_removes_only_the_registration() {
    use fframes_native_player::projects::library::{Catalog, Source};
    let tmp = tempfile::tempdir().unwrap();
    let prefs = tmp.path().join("prefs");
    let song = tmp.path().join("Song");
    let source = tmp.path().join("LE05_Cooh");
    fs::create_dir(&source).unwrap();
    wave(&source.join("hit.wav"), 20);
    let mut w = Workspace::new(prefs.clone()).unwrap();
    w.open(document::new_project(&song).unwrap()).unwrap();
    let lib = w.register_library(&source).unwrap();
    let root = Source {
        library: lib.clone(),
        path: String::new(),
    };
    w.set_folder_included(None, root.clone(), true).unwrap();
    let project = fs::read(song.join("Project.json")).unwrap();
    let moved = tmp.path().join("Moved");
    fs::rename(&source, &moved).unwrap();
    w.library_browser(true, None, "".into()).unwrap();
    let entry = &w.browser.as_ref().unwrap().entries[0];
    assert_eq!(entry.folder_progress.as_ref().unwrap().state, "offline");
    let error = w.start_scan(&source).unwrap_err();
    assert!(error.contains(source.to_str().unwrap()) && error.contains("reconnect"));
    w.navigate_folder(Some(root)).unwrap();
    let file = &w.browser.as_ref().unwrap().entries[0];
    assert!(file.library_offline && file.metadata_summary.starts_with("Offline"));
    assert!(file.folder_progress.is_none());
    fs::rename(&moved, &source).unwrap();
    w.refresh_browser().unwrap();
    let file = &w.browser.as_ref().unwrap().entries[0];
    assert!(!file.library_offline && !file.metadata_summary.contains("Offline"));
    fs::rename(&source, &moved).unwrap();
    w.remove_library(&lib).unwrap();
    assert!(w.browser.as_ref().unwrap().entries.is_empty());
    assert!(w.browser.as_ref().unwrap().location.is_none());
    assert_eq!(project, fs::read(song.join("Project.json")).unwrap());
    assert!(moved.join("hit.wav").is_file());
    drop(w);
    assert!(Catalog::load(&prefs).unwrap().get(&lib).is_err());
}

#[test]
fn relocate_library_preserves_pool_grants_and_relative_samples_after_reopen() {
    use fframes_native_player::projects::library::Source;
    let tmp = tempfile::tempdir().unwrap();
    let prefs = tmp.path().join("prefs");
    let song = tmp.path().join("Song");
    let original = tmp.path().join("LE05_Cooh");
    let moved = tmp.path().join("Moved pack");
    let other = tmp.path().join("Other");
    fs::create_dir_all(original.join("Kicks")).unwrap();
    fs::create_dir(&other).unwrap();
    wave(&original.join("Kicks/hit.wav"), 20);
    let mut w = Workspace::new(prefs.clone()).unwrap();
    w.open(document::new_project(&song).unwrap()).unwrap();
    let key = w.register_library(&original).unwrap();
    w.register_library(&other).unwrap();
    let folder = |p: &str| Source {
        library: key.clone(),
        path: p.into(),
    };
    let track = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
    w.set_pool(None, Some(vec![folder("")])).unwrap();
    w.set_pool(Some(&track), Some(vec![folder("Kicks")]))
        .unwrap();
    let saved = fs::read(song.join("Project.json")).unwrap();
    fs::rename(&original, &moved).unwrap();
    assert!(w.relocate_library(&key, &original).is_err());
    assert!(w.relocate_library(&key, &other).is_err());
    assert_eq!(
        w.catalog.get(&key).unwrap().root,
        original.canonicalize().unwrap_or_else(|_| tmp
            .path()
            .canonicalize()
            .unwrap()
            .join("LE05_Cooh"))
    );
    assert_eq!(w.relocate_library(&key, &moved).unwrap(), key);
    for _ in 0..300 {
        w.finish_scans();
        if !w.pending.contains_key(&key) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        w.catalog.get(&key).unwrap().root,
        moved.canonicalize().unwrap()
    );
    drop(w);
    let mut w = Workspace::new(prefs).unwrap();
    w.open(Loaded::open(&song.join("Project.json")).unwrap())
        .unwrap();
    for scope in [None, Some(track.as_str())] {
        assert_eq!(w.pool_info(scope, None).unwrap()["approved"], true);
        assert_eq!(
            w.candidate_path(scope, None, &folder("Kicks/hit.wav"))
                .unwrap(),
            moved.join("Kicks/hit.wav").canonicalize().unwrap()
        );
    }
    assert_eq!(saved, fs::read(song.join("Project.json")).unwrap());
}
