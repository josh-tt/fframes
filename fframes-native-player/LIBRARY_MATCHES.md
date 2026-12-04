# Find matching library files and hits

In Libraries, choose **Match…** beside a file. For a selected region, use the track menu to choose its original source file or the detected hit containing its source offset. Region processing does not change the reference. Choose **Similar**, **Contrast**, or **Layer**, select a result, then audition the reference, candidate, or both together. Together aligns the two interval starts and applies the same preview gain to both. Back returns to the browser. Searching and auditioning leave the arrangement, playhead, assignments and undo history unchanged.

## Live commands

Pass a single JSON argument to `find-library-matches` to run a background search. Substitute the library ID from `list-libraries` and an actual relative path. In this example the candidate must have a shorter tail, and the ranking favors a similar attack.

```sh
fframes-projects session find-library-matches '{"source":"LIB/Kicks/01.wav","scope":"LIB/Kicks","k":8,"criteria":[{"field":"peak_to_last_minus20db_seconds","direction":"lower","required":true},{"field":"time_to_peak_seconds","direction":"match","weight":2}]}'
fframes-projects session get-library-matches REQUEST_ID
```

* Use `source` with optional zero-based `slice`, or `region` with optional `source_hit:true`. A missing origin, stale reference or missing hit yields an error. Candidate granularity defaults to the reference granularity. Set `hits` explicitly to change it.
* Supply one of `scope:"LIB[/folder]"`, `track:"TRACK_ID"` or `song_pool:true`. A region defaults to its track pool. A file with no explicit scope uses the song pool. The Libraries file button starts in the folder being browsed.
* Choose a `preset` or replace its preferences with `criteria`. Scalars support match, contrast, higher, lower and range. Vectors support match and contrast. Required match/contrast rules take a standardized `threshold`. Range takes inclusive `min` and `max` in the measurement's own units. Set `required:true` for a hard filter. Other rules contribute to ranking with positive weights.
* Searchable scalars are duration_seconds, time_to_peak_seconds, peak_to_last_minus20db_seconds, mean_centroid_hz, mean_spread_hz, mean_skewness, mean_kurtosis, mean_rolloff95_hz, mean_flatness_db, mean_crest_db, median_voiced_pitch_hz, voiced_frame_fraction, sample_peak_dbfs, maximum_frame_loudness_db and onset_count. Vectors are mean_mfcc (13), mean_mel_power (40) and chroma (12).
* Set `k` from 1 to 200. For match-only preferences an optional `radius` limits standardized distance. Scaling uses the eligible indexed population for the chosen granularity. Constant dimensions have no preference weight. Missing requested measurements exclude a candidate. Equal scores sort by library ID, relative path and slice index.
* Embedded tag substring (`tag`) and path substring (`name`) are optional hard filters. `use_metadata`, `use_names` and `use_analysis` default to true. For an unranked lookup without acoustic evidence, explicitly set `criteria:[]`. This search still enumerates indexed intervals. Use the ordinary library browser for unanalysed files.
* Poll the ID for completion, failure or cancellation. Results report source-relative boundaries in seconds, contributions, evidence used, audition availability and coverage. A score expresses the query preferences and is not a probability. `cancel-library-matches ID` stops a request.
* `set-library-match-search JSON` shows the same query in the open browser. With no argument it leaves the match view. `get-library-browser` reports the displayed search and selection. `select-library-match-result ID INDEX` selects without playing. Use `audition-library-match ID reference|candidate|together|stop [--result INDEX]` to listen. Result indexes are zero-based. Audition rechecks the file stamp and local access.

## Scale and remaining work

The exact scorer streams compact SQLite rows on a background thread and retains at most k results. FluCoMa supplies the measurements. fframes performs the ranking. A changed catalog snapshot or analysis generation invalidates cached scaling. A KDTree is a future option for repeated searches with fixed transformations.

On the development Mac, a synthetic release fixture with **100,000 files and 1,000,000 hits** occupied 461,455,360 bytes for its SQLite database. File queries took 461 ms with fresh scaling and 279 ms with reused scaling. Hit queries took 943 ms and 515 ms respectively. These are local query timings over generated descriptors. They exclude audio decoding and analysis and do not measure cold-disk startup. Reproduce with the ignored `projects::matching::tests::scale` test. Set `FFRAMES_BENCH_FILES=1000000` for ten million hits on a machine with sufficient free disk.

The [Windows CI scale run](https://github.com/josh-tt/fframes/actions/runs/47287408613) built a 4,614,275,072-byte synthetic index for **1,000,000 files and 10,000,000 hits** in 33.4 seconds. Whole-file lookup took 15.09 seconds with fresh scaling and 8.86 seconds with reused scaling. Hit lookup took 24.35 and 13.32 seconds respectively. These were full-scope queries on a hosted runner. For repeated interactive searches over millions of hits, evaluate a fitted index against these exact results. Folder and pool searches can restrict the scanned path ranges.

The existing catalog still holds file paths and stamps in memory. Interval audition retains only the requested audio and decodes forward to preserve sample alignment. Previewing a late hit in a long recording can still delay the window. Before promising terabyte-scale interactive performance, measure indexing and cancellation during playback, peak process memory, startup and disk use with realistic paths, long recordings and many hits. Page the catalog and stream interval decoding if measurements demand it. A source library's byte size alone does not predict the number of searchable rows.

The [library TODO](LIBRARY_TODO.md) tracks follow-up tests for real-library scale and late-hit audition.

## Shorter-tail matching acceptance test

On a disposable project, search RDAM’s Kicks_and_Alternatives folder using Analogue Heavy Kick as the reference. Require a lower peak_to_last_minus20db_seconds value, prefer matching time_to_peak_seconds with weight 0.2, and weight mean_mfcc at 2. Set k to 3. Compare the displayed Match results with an independent live query. Click the mean_mfcc direction row to switch to Contrast, then repeat the comparison with only that property changed.

In the tested 47-file folder, both modes admitted six candidates. Forty failed the tail filter and the reference was excluded. The reference tail measured 318 ms. Match ranked Tech Kick 2, Fast Attack Kick and Tech Kick 1 first. Contrast ranked Short Kick, Sine Kick and Box Kick first. The browser and live query returned identical ordered results and contributions in both modes. These tail values measure time from the peak to the last −20 dB crossing. The automated test `timbre_direction_changes_ranking_but_preserves_required_shorter_tail` uses synthetic measurements so it runs without RDAM samples.
