# Find matching library files and hits

In Libraries, choose **Match…** beside a file. For a selected region, use **Region → Find Similar** on macOS and Windows to choose its original source file or the detected hit containing its source offset. Region processing does not change the reference. Choose **Similar**, **Contrast**, **Layer**, **Similar Rhythm** or **Interlocking Rhythm**, select a result, then audition the reference, candidate, or both together. Together aligns the two interval starts and applies the same preview gain to both. Back returns to the browser. Searching and auditioning leave the arrangement, playhead, assignments and undo history unchanged.

## Derived library features

The local analysis database uses stable table names. `library_filter` holds compact search facts such as duration, attack, tail, onset density and hit notes. Its row revision tracks the filter calculation independently of the audio analysis version. `derived_revision` tracks the derived calculations and their upstream versions. These are internal cache revisions, independent of any public API version. The old suffixed tables are renamed in place on opening the database.

The local analysis database stores one rebuildable `derived_features` row per indexed sample. This combines family and folder, dominant frequency band, estimated key when available, and eligible loop timing, bar count, activity, strongest positions, accent strings, band patterns and full-precision Roll steps. Authored metadata and original measurements remain separate. Pairwise scores depend on the reference and are calculated on demand.

After the metadata, analysis and rhythm workers finish, the analysis worker fills missing entries from existing database records without opening audio files. Search and project assets use the same derived record and can calculate missing details during backfill. Roll keeps family and folder in memory and reads indexed rhythm steps for candidates. Search limits the band patterns returned per page independently of what is stored.

Local timing edits and resets replace the affected record in the same transaction. Refresh follows existing library ID, relative path and file stamp rules. Moving a file inside a library still counts as a removal and addition. Relocating a registered library preserves matching relative paths and updates the folder name for files at its root. Changes to the derived revision or upstream reader versions invalidate the derived cache.

## Layer and rhythm

**Layer** starts at Brighter and Shorter. Click either preference to cycle through the opposite direction and Any. Keep at least one preference active. Centroid describes spectral brightness, and decay is the time from peak to the last crossing 20 dB below peak. Quiet tails can influence the whole-file centroid. These preferences affect ranking. A selected candidate shows how its values compare and which preferences it missed.

**Similar Rhythm** compares normalized sixteenth-note energy using cosine similarity. **Interlocking Rhythm** measures how well a candidate fills the reference's gaps, discounted by accent overlap. Neither tests harmony. Each loop starts at its inferred or corrected first beat. Shorter patterns repeat to a common bar boundary, with a maximum comparison of 16 bars. The panel shows the first bar and the full compared grids are available in result intervals under `rhythm.steps` on a 0–100 scale.

Use whole 4/4 loops. The matcher checks a local correction first, then an embedded BPM or Apple beat count, then an unambiguous BPM in the filename. It checks duration against whole bars within 35 ms. Untimed, silent, insufficiently accented and explicitly marked one-shot files are skipped. File start is an inference. To correct timing, enter BPM and first beat in seconds, for example `120 0.125`. Submit an empty field to clear. Corrections follow the local library ID, relative path and file stamp. Source tags and FluCoMa measurements stay intact.

Select **Search all approved libraries** to explicitly search registered roots. Use the Scope field to return to `song`, `track TRACK_ID` or a library folder. A missing pool never triggers a wider search. The original three presets still support hits. Rhythm matches operate on the whole source.

**Together** plays at original speeds. **Together aligned** starts each loop at its first beat and changes only the candidate's preview rate by reference BPM divided by candidate BPM. The displayed pitch change is in semitones. This is a preview with resampling. It leaves placed regions and source files untouched.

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
* `set-library-match-search JSON` shows the same query in the open browser. With no argument it leaves the match view. `get-library-browser` reports the displayed search and selection. `select-library-match-result ID INDEX` selects without playing. Use `audition-library-match ID reference|candidate|together|aligned|stop [--result INDEX]` to listen. Result indexes are zero-based. Audition rechecks the file stamp and local access.

* For Layer, use `{"source":"LIB/a.wav","preset":"layer","brightness":"darker","decay":"longer"}`. Both preferences also accept `any`. Custom rules replace the preset controls.
* For rhythm, use `{"source":"LIB/a.wav","preset":"similar_rhythm","all_libraries":true}` or `interlocking_rhythm`. The coverage object includes pending counts and reasons for skipped files. Use `set-library-rhythm-timing LIB/a.wav 120 0.125` to correct timing or omit the numbers to clear. Rerun the search to see the new scores.
* Both chat modes can search. An explicit folder mention takes precedence over all libraries. Edit can audition on request by job ID and zero-based index, stop and save timing corrections. Chat searches survive follow-up turns within the same open project. Rerun an expired search after reopening or job eviction.

## Scale and remaining work

The exact scorer streams compact SQLite rows on a background thread and retains at most k results. FluCoMa supplies the measurements. fframes performs the ranking. A changed catalog snapshot or analysis generation invalidates cached scaling. A KDTree is a future option for repeated searches with fixed transformations.

On the development Mac, a synthetic release fixture with **100,000 files and 1,000,000 hits** occupied 461,455,360 bytes for its SQLite database. File queries took 461 ms with fresh scaling and 279 ms with reused scaling. Hit queries took 943 ms and 515 ms respectively. These are local query timings over generated descriptors. They exclude audio decoding and analysis and do not measure cold-disk startup. Reproduce with the ignored `projects::matching::tests::scale` test. Set `FFRAMES_BENCH_FILES=1000000` for ten million hits on a machine with sufficient free disk.

The [Windows CI scale run](https://github.com/josh-tt/fframes/actions/runs/47287408613) built a 4,614,275,072-byte synthetic index for **1,000,000 files and 10,000,000 hits** in 33.4 seconds. Whole-file lookup took 15.09 seconds with fresh scaling and 8.86 seconds with reused scaling. Hit lookup took 24.35 and 13.32 seconds respectively. These were full-scope queries on a hosted runner. For repeated interactive searches over millions of hits, evaluate a fitted index against these exact results. Folder and pool searches can restrict the scanned path ranges.

The existing catalog still holds file paths and stamps in memory. Interval audition retains only the requested audio and decodes forward to preserve sample alignment. Previewing a late hit in a long recording can still delay the window. Before promising terabyte-scale interactive performance, measure indexing and cancellation during playback, peak process memory, startup and disk use with realistic paths, long recordings and many hits. Page the catalog and stream interval decoding if measurements demand it. A source library's byte size alone does not predict the number of searchable rows.

The [library TODO](LIBRARY_TODO.md) tracks follow-up tests for real-library scale and late-hit audition.

## Shorter-tail matching acceptance test

On a disposable project, search RDAM’s Kicks_and_Alternatives folder using Analogue Heavy Kick as the reference. Require a lower peak_to_last_minus20db_seconds value, prefer matching time_to_peak_seconds with weight 0.2, and weight mean_mfcc at 2. Set k to 3. Compare the displayed Match results with an independent live query. Click the mean_mfcc direction row to switch to Contrast, then repeat the comparison with only that property changed.

In the tested 47-file folder, both modes admitted six candidates. Forty failed the tail filter and the reference was excluded. The reference tail measured 318 ms. Match ranked Tech Kick 2, Fast Attack Kick and Tech Kick 1 first. Contrast ranked Short Kick, Sine Kick and Box Kick first. The browser and live query returned identical ordered results and contributions in both modes. These tail values measure time from the peak to the last −20 dB crossing. The automated test `timbre_direction_changes_ranking_but_preserves_required_shorter_tail` uses synthetic measurements so it runs without RDAM samples.

## Local semantic matching

In Libraries, open a library and use its actions menu to install the semantic model. The first installation downloads 625,238,267 bytes. Verify or repair uses the pinned SHA-256 manifest. Removal leaves library preferences and cached vectors intact. Each library separately opts into whole files and detected hits. Hit vectors reuse available default onset boundaries. Whole files do not need acoustic analysis. Clear the library’s semantic index to reclaim space and turn both options off.

Choose **Search by sound description** in the library menu for a text-only query. Open **Find Similar** or **Layer** on a sample or region for a reference query. Enable **Semantic matching** and optionally add a description. The property filter accepts the Libraries grammar, including `duration:..350ms`, `tag:metal` and `bpm:110..130`. Measured properties need current acoustic analysis. Text, whole-file and hit searches keep the selected folder or pool restrictions. Results carry the exact interval for placement and audition.

Use `set-library-match-search` with a single JSON argument. For example:

```json
{"all_libraries":true,"semantic":{"enabled":true,"strength":100,"description":"a short metallic percussion hit"},"use_analysis":false,"property_filter":"duration:..2s","k":8}
```

Semantic strength defaults to 50% when enabled. At zero the original matching path runs unchanged. With both kinds of evidence, the player blends percentile ranks across eligible candidates. At 100%, cosine alone determines order, with required filters still applied. The displayed semantic cosine can be negative. Combined queries use the normalized sum of audio and text vectors. Results report indexed and eligible file counts. Missing vectors cannot supply semantic matches. Contrast and the two rhythm presets retain their original algorithms.

The [model and license notes](embeddings/NOTICE.md) identify the pinned export and runtime. No user audio or descriptions leave the machine.

## Derived tags

Open a library and choose **…**. Options apply to that entire registered library, including its subfolders. Nested libraries have separate settings. New libraries default to acoustic measurements. CLAP auto-labeling is opt-in even when whole-file embeddings are available for similarity search.

* For CLAP, enable **Semantic · Index whole files** or **Index detected hits**, then turn on the matching **Auto** option and **Allow experimental predictions**. A detected hit needs existing default onset boundaries. No prediction has passed independent listening validation yet. Without experimental permission there are zero pilot predictions.
* **Acoustic · measured properties** reads cached measurements. V1 uses centroid ≤1200 Hz for dark and ≥3500 Hz for bright, voiced pitch ≤150 Hz for low and ≥600 Hz for high, time to peak ≤10 ms for fast attack and ≥100 ms for slow attack, and peak to last −20 dB crossing ≤150 ms for short release and ≥1 s for long release. Missing and intermediate measurements abstain.
* **Publish Corpus classifications** accepts saved classifier IDs separated by spaces. Submit an empty list to withdraw. Only rows in this library qualify. Changed dataset membership or measurements invalidate publication. Regression, PCA and clustering outputs are excluded.
* **Edit custom auto tag** accepts e.g. `industrial=metal machinery grinding|a harsh mechanical drone`. Reuse the ID to edit prompts. Enter `-industrial=` to remove it. The selected file review accepts `+kick`, `-kick` or `~kick` to confirm, reject or reset. Corrections survive refresh and cache clearing and follow the exact stamped interval.
* **Refresh tags** and **Clear this library’s derived tags** affect local labels. **Pause tagging**, **Resume tagging**, **Stop tagging** and **Start tagging** are in the indexing controls at the top of the Libraries menu. Clearing also disables this library’s providers. The model, embeddings, authored metadata, measurements, Corpus models and songs stay untouched.

Use **Tags / properties** in Find Similar or Layer or type in library search. Examples include `auto:BD`, `auto:closed_hat`, `auto:drums acoustic:bright`, `auto:kick auto:distorted` and `trained:industrial`. Use underscores for spaces. Parent terms include descendants. Use a full ID such as `auto:instrument.kick` for disambiguation. All terms must match one interval. An ordinary search prefers the whole file, then the earliest matching hit. Matching uses the requested file or hit mode. The existing `tag:` syntax stays authored. Semantic strength controls ranking independently. An empty result can mean missing coverage.

Inspection lists provenance and raw values. Cosine similarity is not a probability. The [pilot report](tag-research/README.md#pilot-v1--offline-evaluation) describes current limitations. The local database is `audio-file-derived-tags.sqlite`. Prompt vectors are cached by exact text and model revision. Prompt changes use cached audio vectors.
