# Plan for automatic sample library analysis

**Complete — automatic library analysis, version 4.** Reviewed 2026-12-04. The sections below preserve the original plan and trial results. Future work starts in the [FluCoMa access and library search plan](FLUCOMA_ACCESS_PLAN.md). See the [shipped output inventory](FLUCOMA.md) for the current contract.

## Completion evidence

| Original milestone | Evidence at closeout |
| --- | --- |
| Catalog, discovery and ownership | The [library implementation](src/projects/library.rs) publishes successful scans, resolves nested roots and exposes scoped coverage. [Portable project tests](tests/portable_projects.rs) exercise nested ownership, approvals and refresh. |
| Metadata and analysis for every owned sample | The [cache workers](src/projects/file_metadata.rs) store separate SQLite records. The integration fixture checks identical signal measurements for tagged and untagged audio and independent failures for a broken file. Live readback reported 1,441 of 1,441 ready, zero pending, stale or failed. |
| Incremental work and offline reuse | Workers check the file stamp before committing, reuse current records and pick up missing or outdated work. The integration test reopens a different song with the drive offline, reads cached values, reconnects, refreshes a changed file and retires a removed file without importing assets. |
| Browser and AI | The Libraries browser shows readiness from the same cache used by live list, refresh, search, capability and sample-detail operations. The [command inventory](AI_COMMANDS.md) documents those reads and actions. Whole-file and individual slice measurements are available separately. |
| Measurement quality and portability | The [Cooh reference check](FLUCOMA.md#reference-check-on-cooh-chipbeat) compared 2,816 stored means against the official CLI. All 84 native macOS tests passed at closeout. The [Windows build and tests](https://github.com/josh-tt/fframes/actions/runs/47275370923) passed on the implementation commit. |

**Verification limits.** This closeout did not repeat a physical drive disconnect mid-scan, a forced quit mid-write or an instrumented playback-underrun test. Offline reopen and refresh are covered by tests. Worker isolation and stamp checks were reviewed in code. Those stress cases remain release-regression checks in the follow-on plan. There is no measured guarantee of glitch-free playback under all loads.

Adding a library should prepare every supported audio file for future browsing, Roll and AI queries, including kicks and other one-shots. Discovery makes the library usable. Analysis continues in the background without a user or AI request.

## What can ship independently

The catalog and metadata reader can be built and tested first. Editroom’s `LibraryIndex.metadata` reads embedded audio tags through `AudioFileMetadata.read`, extracts tagged BPM and musical key if present, reads duration through AVFoundation, and caches the record by file stamp. Use its supported fields and fixtures as references when choosing a cross-platform reader.

Completing the analysis milestone requires a working analyzer that measures decoded audio. Evaluate FluCoMa before choosing the backend for onset and spectral measurements. Other passes can use a different backend. Track metadata readiness separately from each analysis pass. A file with readable tags and no analyzer available must never count as analyzed.

Test this distinction with a tagged loop and an untagged copy of the same audio. Both should receive equivalent waveform measurements. Only the tagged copy should report embedded BPM. The original tags and derived results should remain independently queryable.

## 1. Extend the shared catalog

Keep registered roots, stable library IDs, approvals and portable pool assignments working as they do today. Extend the existing [library catalog](src/projects/library.rs) with machine-local per-file records. SQLite is a candidate for this growing dataset. Editroom’s shared catalog is a reference for incremental writes and searches during indexing. Opening another song should reuse the same records without a full rescan. Existing registered libraries should be queued automatically on upgrade.

Identify a file by its owning library and relative path. Keep size, modification time and analyzer version to decide whether results are current. Preserve the deepest-root ownership rule when libraries overlap. Project documents continue to own their imported audio and pool assignments. Library scanning must never import, edit, or roll a region.

## 2. Discover, read metadata, then analyze every file

- **Discover.** On Add or Refresh, enumerate supported files. Publish the folder and file list as soon as discovery succeeds. Allow browsing, audition, import and ordinary Roll while analysis runs.
- **Read metadata.** Store duration, format, channel count, sample rate and available embedded tags. Keep filename hints, publisher tags, user tags and measured values distinguishable. For example, preserve both a pack’s 172 BPM label and an uncertain half-time estimate.
- **Analyze.** Queue every file for each enabled analysis pass. Initial candidates are peak and loudness, attack and decay, onset positions in source time, spectral measurements, and pitch or tempo estimates where meaningful. Store whole-file summaries separately from slice positions. The exact algorithms and useful measurements will be chosen by testing.
- **Record the outcome.** Distinguish pending, running, complete and failed work. A completed measurement may yield no reliable BPM or pitch. A short kick with no reliable BPM is an analyzed file. A decode failure gets its own reason and does not stop the folder.

## 3. Refresh and resume without disrupting playback

Use bounded background workers outside the playback callback. Persist completed work incrementally and resume unfinished or interrupted jobs on launch. Keep the previous successful index usable during discovery. On a successful refresh, add new files, retire missing entries and queue new or changed files. An offline drive or incomplete scan must not erase the last good index. Recheck the file stamp before saving results so an older worker cannot overwrite data for a changed file.

A new analyzer version queues the affected measurements again. Label older results as stale until replaced. Start with explicit Refresh for external file changes. Filesystem watchers, cross-machine sync and deduplication across unrelated roots can wait.

## 4. Give the browser and live AI the same answers

Extend existing registration, listing and search operations where possible. Expose per-library progress and errors, sample metadata, measurement source and version, and per-file or per-slice results. Provide a direct live equivalent of the browser’s Refresh action. Report search coverage for the requested scope. An empty list of matches while half the pool is pending is different from a completed search with zero matches.

Keep existing scope and approval rules for AI searches and Roll. Verify UI actions through live readback and session actions in the open UI. Document shipped commands in session help and the [command inventory](AI_COMMANDS.md).

## Acceptance checks

- Register a disposable folder with a tagged loop, a one-shot and an unreadable sample. All three reach a recorded outcome. Browse and audition an available file before analysis finishes.
- Interrupt analysis, reopen with a different project and confirm completed files are reused and pending work resumes. Check playback stays responsive during scanning.
- Refresh after adding, changing and removing files. Unchanged current results survive. Disconnect a root mid-scan and verify its catalog survives. Register a nested root and verify each file appears under its correct owner.
- Compare UI and AI status and filtered search results before and after completion. Verify that assignments, existing region edits and project-owned samples remain unchanged.

## FluCoMa trial on Night Carrier source material

The [repeatable offline experiment](experiments/flucoma_samples.py) uses the [official FluCoMa CLI 1.0.10](https://github.com/flucoma/flucoma-cli/releases/tag/1.0.10) on eight Cooh drum loops and eight RDAM one-shots used in Night Carrier’s percussion edits. It writes a JSON report and two audition WAVs outside the project. The trial ran independently of the app.

| Check | Observed on macOS arm64 |
| --- | --- |
| OnsetSlice, default settings | 24–65 returned markers per loop and 1–4 per one-shot. Of 96 energetic sixteenth-cell cuts from the Night Carrier method, 71 had a FluCoMa marker within 20 ms. Median nearest distance was 5.6 ms. This measures agreement with earlier creative choices, not accuracy against labeled drum hits. |
| Six off-grid control hits, including a quiet hit and a 29 ms flam | Default threshold 0.5 found five hits, including both flam hits. Threshold 0.15 also caught the quiet hit. All six landed within 6 ms of their known positions. This does not establish a universal threshold for noisy material. |
| Identical PCM with and without an embedded BPM tag | The two FLAC files had different tags and produced exactly equal onset lists and spectral summaries after decoding. Digital silence produced no usable onsets. |
| Whole-file spectral comparison | Seven spectral measures were finite for all 16 files. Comparing standardized median centroid, spread, rolloff and flatness on the first channel ranked StormShadow Perc 16, StormShadow Perc 8, and Cwejman Clap nearest to AnalogueMesh Snare among the other seven one-shots. The audition WAV plays the reference then these three. It is a shortlist for listening, not a validated classifier. |

Integration findings: pass decoded PCM to the analyzer. In the tested CLI, direct FLAC input could exit successfully without writing output. Never accept a previous file as a fresh result. Do not discard the first and last indices by position: on the click control these were real hits. A sole negative index on silence means no detected hits.

**Trial outcome.** The native integration shipped and supersedes the prototype proposal. Derived BPM remains a separate detector decision. Signalsmith Stretch and Plot remain independent experiments for playback, export and visualization. See [Audio ideas](AUDIO_IDEAS.md).
