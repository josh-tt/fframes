use super::super::library::Catalog;
use super::*;
use rusqlite::{Connection, params};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize},
    },
    time::Instant,
};
fn request() -> Query {
    serde_json::from_value(json!({"source":"root/a","scope":"root","criteria":[{"field":"duration_seconds","direction":"match"}]})).unwrap()
}
fn database(dir: &Path) -> Connection {
    let db = Connection::open(dir.join("audio-file-analysis.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE records(library TEXT,path TEXT,stamp TEXT,version INTEGER,data TEXT,PRIMARY KEY(library,path));").unwrap();
    index::init(&db).unwrap();
    db
}
fn catalog(dir: &Path, paths: &[String]) -> Arc<Catalog> {
    let stamp = json!({"bytes":1,"modified_ns":1});
    let m: serde_json::Map<_, _> = paths.iter().map(|p| (p.clone(), stamp.clone())).collect();
    Arc::new(serde_json::from_value(json!({"libraries":[{"id":"root","root":dir,"name":"test","files":paths,"file_stamps":m}],"grants":{}})).unwrap())
}
fn input(dir: &Path, q: Query, cat: Arc<Catalog>) -> search::Input {
    search::Input {
        source: Source::parse(q.source.as_ref().unwrap()).unwrap(),
        q,
        inc: vec![Source::parse("root").unwrap()],
        exc: vec![],
        offset: None,
        catalog: cat,
        prefs: dir.into(),
    }
}
fn search(input: search::Input, c: &mut search::Cache) -> Value {
    search::run(input, c, &AtomicBool::new(false), &AtomicUsize::new(0)).unwrap()
}
#[test]
fn ranks_filters_cache_offline_hits_and_radius() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let db = database(dir);
    let stamp = r#"{"bytes":1,"modified_ns":1}"#;
    for (p, d) in [("a", 1.), ("b", 1.1), ("c", 1.1), ("d", 4.)] {
        let f = json!({"timing":{"duration_seconds":d},"timbre":{"mean_mfcc":[]}});
        let a = json!({"families":f,"slices":[{"start_seconds":0.1,"end_seconds":0.2,"families":f},{"start_seconds":0.2,"end_seconds":0.3,"families":f}]});
        db.execute(
            "INSERT INTO records VALUES('root',?, ?,4,'{}')",
            params![p, stamp],
        )
        .unwrap();
        index::store(&db, "root", p, stamp, 4, &a).unwrap();
    }
    let cat = catalog(dir, &["a", "b", "c", "d"].map(str::to_owned));
    let mut cache = search::Cache::default();
    let run = |q, c: &mut search::Cache| search(input(dir, q, cat.clone()), c);
    let mut q = request();
    let v = run(q.clone(), &mut cache);
    assert_eq!(v["results"][0]["interval"]["source"]["path"], "b");
    assert_eq!(v["results"][0]["audition_available"], false);
    assert_eq!(v["coverage"]["matched"], 3);
    let warm = run(q.clone(), &mut cache);
    assert_eq!(warm["reused_scaling"], true);
    assert_eq!(warm["results"], v["results"]);
    assert_eq!(warm["coverage"], v["coverage"]);
    q.radius = Some(0.);
    assert_eq!(run(q.clone(), &mut cache)["coverage"]["matched"], 0);
    q.radius = None;
    q.criteria.as_mut().unwrap()[0].direction = Direction::Contrast;
    let v = run(q.clone(), &mut cache);
    assert_eq!(v["results"][0]["interval"]["source"]["path"], "d");
    assert_eq!(v["reused_scaling"], true);
    q.criteria.as_mut().unwrap().push(serde_json::from_value(json!({"field":"duration_seconds","direction":"range","required":true,"min":1.,"max":2.})).unwrap());
    assert_eq!(run(q.clone(), &mut cache)["coverage"]["matched"], 2);
    q.criteria = request().criteria;
    q.slice = Some(0);
    let v = run(q.clone(), &mut cache);
    assert_eq!(v["results"][0]["interval"]["start"], 0.2);
    assert_eq!(v["coverage"]["ready_rows"], 8);
    let mut i = input(dir, q, cat);
    i.offset = Some(0.);
    assert!(search::run(i, &mut cache, &false.into(), &0.into()).is_err());
}
#[test]
fn rejects_disabled_evidence_and_invalid_rules() {
    for (analysis, metadata) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut q = request();
        q.use_analysis = analysis;
        q.use_metadata = metadata;
        q.tag = Some("warm".into());
        assert_eq!(q.validate().is_ok(), analysis && metadata);
    }
    let mut q = request();
    q.radius = Some(-1.);
    assert!(q.validate().is_err());
    q.radius = None;
    q.criteria.as_mut().unwrap()[0].field = "title".into();
    assert!(q.validate().is_err());
}
/// Builds a real disposable SQLite index, with ten hits per file. Set FFRAMES_BENCH_FILES to 1000000 for the stress run.
#[test]
#[ignore = "explicit disk and timing benchmark"]
fn scale() {
    let n = std::env::var("FFRAMES_BENCH_FILES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(100_000usize);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut db = database(dir);
    db.execute_batch("PRAGMA journal_mode=OFF;PRAGMA synchronous=OFF")
        .unwrap();
    let paths = (0..n).map(|i| format!("{i:07}")).collect::<Vec<_>>();
    let cat = catalog(dir, &paths);
    let t = Instant::now();
    let stamp = r#"{"bytes":1,"modified_ns":1}"#;
    {
        let tx = db.transaction().unwrap();
        {
            let mut file = tx
                .prepare("INSERT INTO match_files VALUES('root',?,?,4)")
                .unwrap();
            let mut row = tx
                .prepare("INSERT INTO match_rows VALUES('root',?,?,?,?,?)")
                .unwrap();
            let mut status = tx
                .prepare("INSERT INTO match_status VALUES('root',?,?,4,NULL)")
                .unwrap();
            for (i, p) in paths.iter().enumerate() {
                file.execute(params![p, stamp]).unwrap();
                status.execute(params![p, stamp]).unwrap();
                for ix in -1i32..10 {
                    let mut bytes = [0u8; index::DIM * 4];
                    for (k, b) in bytes.chunks_exact_mut(4).enumerate() {
                        b.copy_from_slice(
                            &(((i % 1021 + k) as f32 + ix as f32) / 1024.).to_le_bytes(),
                        )
                    }
                    row.execute(params![p, ix, 0., 1., &bytes[..]]).unwrap();
                }
            }
        }
        tx.commit().unwrap();
    }
    println!(
        "{n} files index_ms={} disk_bytes={}",
        t.elapsed().as_millis(),
        std::fs::metadata(dir.join("audio-file-analysis.sqlite"))
            .unwrap()
            .len()
    );
    let mut cache = search::Cache::default();
    for hits in [false, false, true, true] {
        let mut q = request();
        q.source = Some("root/0000000".into());
        q.hits = Some(hits);
        let t = Instant::now();
        let v = search(input(dir, q, cat.clone()), &mut cache);
        assert_eq!(v["results"].as_array().unwrap().len(), 8);
        println!(
            "hits={hits} warm={} rows={} elapsed_ms={}",
            v["reused_scaling"],
            v["coverage"]["ready_rows"],
            t.elapsed().as_millis()
        )
    }
}

#[test]
#[cfg(feature = "audio")]
fn auditions_align_nonzero_source_offsets_and_keep_the_longer_tail() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("mono.wav");
    let samples = [0i16, 8192, 16384, -8192, -16384, 24576, 0, 0];
    let bytes = (samples.len() * 2) as u32;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(44100u32.to_le_bytes());
    wav.extend(88200u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    for s in samples {
        wav.extend(s.to_le_bytes())
    }
    std::fs::write(&p, wav).unwrap();
    let source = Source::parse("root/mono.wav").unwrap();
    let a = (p.clone(), 1. / 44100., 3. / 44100., source.clone());
    let b = (p, 3. / 44100., 6. / 44100., source);
    let v = super::preview(&[a, b]).unwrap();
    for ch in [v.channels().0, v.channels().1] {
        assert_eq!(ch.len(), 3);
        for (got, want) in ch.iter().zip([0., 0., 0.375]) {
            assert!((got - want).abs() < 0.00001)
        }
    }
}

#[test]
fn nested_and_disjoint_folder_ranges_preserve_ownership_and_evidence_filters() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let db = database(dir);
    let paths = [
        "A/kick",
        "A/sub/kick",
        "A/sub/snare",
        "A0/lookalike",
        "B/hat",
        "C/hat",
    ]
    .map(str::to_owned);
    let cat = catalog(dir, &paths);
    let stamp = r#"{"bytes":1,"modified_ns":1}"#;
    let tags = Connection::open(dir.join("audio-file-metadata.sqlite")).unwrap();
    tags.execute_batch("CREATE TABLE records(library TEXT,path TEXT,stamp TEXT,data TEXT)")
        .unwrap();
    for path in &paths {
        db.execute(
            "INSERT INTO records VALUES('root',?,?,4,'{}')",
            params![path, stamp],
        )
        .unwrap();
        index::store(
            &db,
            "root",
            path,
            stamp,
            4,
            &json!({"families":{"timing":{"duration_seconds":1.}}}),
        )
        .unwrap();
        let data = json!({"audio_file_metadata":{"tags":{"genre":if path=="A/sub/snare"{"bright"}else{"warm"}}}});
        tags.execute(
            "INSERT INTO records VALUES('root',?,?,?)",
            params![path, stamp, data.to_string()],
        )
        .unwrap();
    }
    let mut q = request();
    q.source = Some("root/A/kick".into());
    q.tag = Some("warm".into());
    q.use_analysis = false;
    q.criteria = Some(vec![]);
    let mut i = input(dir, q, cat);
    i.inc = ["root/A", "root/A/sub", "root/C"]
        .map(|s| Source::parse(s).unwrap())
        .to_vec();
    let v = search(i, &mut search::Cache::default());
    assert_eq!(v["coverage"]["eligible_files"], 4);
    assert_eq!(v["coverage"]["text_filter_rejections"], 1);
    assert_eq!(v["coverage"]["matched"], 2);
    assert_eq!(v["evidence_used"]["measurements"], false);
    assert_eq!(v["results"][0]["interval"]["source"]["path"], "A/sub/kick");
    assert_eq!(v["results"][1]["interval"]["source"]["path"], "C/hat");
}

#[test]
fn timbre_direction_changes_ranking_but_preserves_required_shorter_tail() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let db = database(dir);
    let stamp = r#"{"bytes":1,"modified_ns":1}"#;
    let fixture = [
        ("reference", Some(0.40), 0.00),
        ("short-near", Some(0.20), 0.05),
        ("short-far", Some(0.15), 1.00),
        ("equal-near", Some(0.40), 0.00),
        ("long-far", Some(0.50), 2.00),
        ("unknown-tail", None, 0.50),
    ];
    for (path, tail, timbre) in fixture {
        let families = json!({"timing":{"duration_seconds":1.0},"level":{"time_to_peak_seconds":0.01,"peak_to_last_minus20db_seconds":tail},"timbre":{"mean_mfcc":vec![timbre;13]}});
        db.execute(
            "INSERT INTO records VALUES('root',?,?,4,'{}')",
            params![path, stamp],
        )
        .unwrap();
        index::store(&db, "root", path, stamp, 4, &json!({"families":families})).unwrap();
    }
    let mut paths = fixture.map(|(path, _, _)| path.to_owned());
    paths.sort();
    let cat = catalog(dir, &paths);
    let mut q: Query =
        serde_json::from_value(json!({"source":"root/reference","scope":"root","criteria":[
            {"field":"peak_to_last_minus20db_seconds","direction":"lower","required":true},
            {"field":"time_to_peak_seconds","direction":"match","weight":0.2},
            {"field":"mean_mfcc","direction":"match","weight":2.0}
        ]}))
        .unwrap();
    let mut cache = search::Cache::default();
    for (direction, expected) in [
        (Direction::Match, ["short-near", "short-far"]),
        (Direction::Contrast, ["short-far", "short-near"]),
    ] {
        q.criteria.as_mut().unwrap()[2].direction = direction;
        q.validate().unwrap();
        let result = search(input(dir, q.clone(), cat.clone()), &mut cache);
        let rows = result["results"].as_array().unwrap();
        assert_eq!(
            rows.iter()
                .map(|r| r["interval"]["source"]["path"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(result["coverage"]["matched"], 2);
        assert_eq!(result["coverage"]["required_filter_rejections"], 2);
        assert_eq!(result["coverage"]["missing_measurement_rows"], 1);
    }
}

#[test]
fn character_ranks_only_eligible_analyzed_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let db = database(dir);
    let paths = ["kick", "near", "far", "outside", "pending"].map(str::to_owned);
    let cat = catalog(dir, &paths);
    for (path, value) in [
        ("kick", 0.1),
        ("near", 0.11),
        ("far", 0.9),
        ("outside", 0.1),
    ] {
        let analysis = json!({"families":{"timing":{"time_to_peak_seconds":value,"peak_to_last_minus20db_seconds":value},"timbre":{"mean_mfcc":vec![value;13]}}});
        index::store(
            &db,
            "root",
            path,
            r#"{"bytes":1,"modified_ns":1}"#,
            super::super::file_analysis::VERSION,
            &analysis,
        )
        .unwrap();
    }
    let refs = paths.map(|path| Source {
        library: "root".into(),
        path,
    });
    let ranked = rank_roll(
        dir,
        &cat,
        Some(&refs[0]),
        dir,
        vec![&refs[2], &refs[4], &refs[1]],
        true,
        false,
        &super::super::roll_cache::Cache::default().snapshot(dir),
        &|_| "Missing".into(),
        &|| false,
    )
    .unwrap();
    assert_eq!(ranked, [&refs[1], &refs[2]]);
}

#[test]
fn independent_layer_choices() {
    for brightness in ["brighter", "darker", "any"] {
        for decay in ["shorter", "longer", "any"] {
            let q: Query = serde_json::from_value(
                json!({"preset":"layer","brightness":brightness,"decay":decay}),
            )
            .unwrap();
            assert_eq!(q.validate().is_ok(), brightness != "any" || decay != "any");
            for enabled in [true, false] {
                let mut tagged = q.clone();
                tagged.semantic.enabled = enabled;
                tagged.property_filter = Some("auto:hat acoustic:bright".into());
                assert_eq!(
                    tagged.validate().is_ok(),
                    brightness != "any" || decay != "any"
                );
                assert_eq!(json!(tagged.rules()), json!(q.rules()));
            }
            let rules = q.rules();
            assert_eq!(
                rules.len(),
                usize::from(brightness != "any") + usize::from(decay != "any")
            );
            for r in &rules {
                let high = if r.field == "mean_centroid_hz" {
                    brightness == "brighter"
                } else {
                    decay == "longer"
                };
                assert_eq!(
                    r.direction,
                    if high {
                        Direction::Higher
                    } else {
                        Direction::Lower
                    }
                );
            }
            if brightness == "brighter" && decay == "shorter" {
                assert_eq!(json!(rules), json!(Preset::Layer.rules()))
            }
        }
    }
}

#[test]
fn rhythm_index_scope_ranking_roll_and_invalidation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let db = database(dir);
    super::super::rhythm::init(&db, true).unwrap();
    Connection::open(dir.join("audio-file-metadata.sqlite"))
        .unwrap()
        .execute_batch("CREATE TABLE records(library TEXT,path TEXT,stamp TEXT,data TEXT);")
        .unwrap();
    let paths = ["a120bpm", "b120bpm", "c120bpm", "d120bpm", "skip/e120bpm"].map(String::from);
    let cat = catalog(dir, &paths);
    for (i, path) in paths.iter().enumerate() {
        let mut data = vec![0.; 88200];
        if i != 3 {
            for j in 0..4 {
                data[j * 22050 + if i == 2 { 11025 } else { 0 }] = 1.;
            }
        }
        let profile = super::super::rhythm::Profile::new(&data);
        super::super::rhythm::store(
            &db,
            "root",
            path.as_bytes(),
            r#"{"bytes":1,"modified_ns":1}"#,
            &profile,
        )
        .unwrap();
    }
    let run = |preset: &str| {
        let q = serde_json::from_value(json!({"source":"root/a120bpm","preset":preset})).unwrap();
        let mut i = input(dir, q, cat.clone());
        i.exc.push(Source::parse("root/skip").unwrap());
        search(i, &mut Default::default())
    };
    let v = run("similar_rhythm");
    assert_eq!(v["results"][0]["interval"]["source"]["path"], "b120bpm");
    assert_eq!(v["coverage"]["matched"], 2);
    assert_eq!(
        run("interlocking_rhythm")["results"][0]["interval"]["source"]["path"],
        "c120bpm"
    );
    let sources: Vec<_> = paths
        .iter()
        .map(|p| Source {
            library: "root".into(),
            path: p.clone(),
        })
        .collect();
    let ranked = rank_roll(
        dir,
        &cat,
        Some(&sources[0]),
        dir,
        vec![&sources[2], &sources[1]],
        false,
        true,
        &super::super::roll_cache::Cache::default().snapshot(dir),
        &|_| "Missing".into(),
        &|| false,
    )
    .unwrap();
    assert_eq!(ranked[0], &sources[1]);
    db.execute(
        "UPDATE rhythm_index SET stamp='old' WHERE path='b120bpm'",
        [],
    )
    .unwrap();
    assert_eq!(run("similar_rhythm")["coverage"]["pending_files"], 1);
}
