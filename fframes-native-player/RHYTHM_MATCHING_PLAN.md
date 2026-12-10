# Sample Editor matching, library search and Roll

Status — implemented. See [Library matches](LIBRARY_MATCHES.md) for usage and [the timeline guide](TIMELINE.md) for Roll. Verification notes below distinguish automated tests from listening and manual checks.

## Implementation

Sample Editor and Libraries use the same search, results and audition controls. Similar and Contrast retain their existing measurements. Layer has independent brightness and decay preferences. Similar Rhythm and Interlocking Rhythm operate on whole loops. Only Similar Rhythm is a Roll filter.

The versioned SQLite rhythm index stores one normalized RMS byte per 10 ms block. The background worker derives it from cached profiles. Search and Roll read the compact envelope and apply current timing when grouping it into sixteenths. This keeps the index independent of BPM and avoids rewriting it for timing corrections. Corrections live in a separate local table keyed by library and relative path and checked against the file stamp. The first bar is visible in the panel. Full compared patterns are in the result data.

## 1. Layer controls in Sample Editor

- [x] Keep Similar and Contrast unchanged. Selecting Layer reveals two independent choices.

  | Control | Choices | Initial choice | Existing measurement |
  | --- | --- | --- | --- |
  | Brightness | Any, Brighter, Darker | Brighter | Mean spectral centroid in Hz |
  | Decay | Any, Shorter, Longer | Shorter | Time from peak to last crossing 20 dB below peak |

- [x] Keep the current Layer ranking as the initial combination. Any removes that preference. Require at least one preference. Allow bright and long or dark and short. Brightness describes spectral balance, not musical pitch.
- [x] Use the existing weighted higher/lower rules. Show how the candidate compares to the reference and make clear when the closest result misses a preference. Preserve reference, scope and hit selection when switching options. Return the effective criteria to chat and the session.
- [x] Verify all eight combinations on controlled examples, including a bright sustained sample and a short dark hit. Check the default against existing rankings. Audition together and verify that the arrangement and transport stay unchanged.

## 2. Rhythm matching in the same view

- [x] Add **Similar Rhythm** and **Interlocking Rhythm** alongside the existing presets. Keep Contrast for timbre. Start with whole loops in a chosen folder or pool. Keep hit matching available for the original presets.
- [x] Derive a normalized sixteenth-note accent pattern from the stored profile. Use reliable tempo metadata or an unambiguous filename BPM supported by a whole-bar duration. Label inferred downbeat alignment. Allow tempo and first-beat corrections, stored separately from embedded metadata and FluCoMa measurements. Show the tempo and alignment used. Preserve bar order and downbeats. Compare different loop lengths over whole bars by repeating the shorter pattern over a common window capped at 16 bars. Start with 4/4. Skip uncertain timing, insufficient activity and one-shots with a reason. Never assume every file starts on a downbeat or has the song tempo.
- [x] Similar Rhythm rewards accents at the same steps. Interlocking Rhythm rewards accents in gaps and penalizes collisions. Require meaningful activity so silence cannot win. Neither score claims harmonic compatibility. Show the two grids and explain the score.
- [x] Keep existing Together audition for unmodified audio. For different tempos, label the original speeds clearly. Add tempo-aligned Together audition using temporary playback-rate adjustments. Clearly indicate the resulting pitch change. Do not change source files or region playback rates.
- [x] Test known aligned, offbeat, sparse, silent, shifted and half/double-length loops, including different BPMs. Confirm identical ranking through Sample Editor, Libraries, session and Plan/Edit. Use the Change of Phase loops for a listening check.

## 3. Scale to whole libraries

- [x] Use the same scorer as phase 2. Index compact patterns from cached profiles in the background. Rebuild only affected entries when audio, tempo, alignment or algorithm version changes. Do not require an audio rescan for existing profiles.
- [x] Offer an explicit **All approved libraries** scope. Keep existing folder, track pool and song pool defaults, permissions and exclusions. Show eligible, pending and skipped counts. Preserve cancellation and deterministic ordering. Do not silently widen an empty search.
- [x] Compare indexed results with direct scoring. Benchmark cold and repeated searches on a Logic bundle copy, measure index size and check restart, stale entries and cancellation. Keep full profile reads out of the interactive search loop.

### Keep playback and editing responsive

Treat this as preventive work. The earlier stalls overlapped rhythm backfill, but their cause was never confirmed. Keep the library queues and serialize database writes. See [library scan scheduling](FLUCOMA.md#library-scan-scheduling) for the subsequent multi-worker implementation.

- [x] Lower the priority of background library analysis, metadata extraction, render analysis and rhythm indexing where a supported thread-level API is already available. Leave priority unchanged elsewhere. Never change process, audio or UI thread priority.
- [x] During playback, let bulk scans, backfill and indexing take short, interruptible breaks between files or batches. Resume normal throughput when playback stops. Keep explicit user and chat requests responsive. Never wait while holding a workspace lock or database transaction.
- [x] Bound the time spent applying analysis updates on the UI thread. The existing 256-message limit can include many batches of rows. Start with a shared 2 ms budget per frame, check between batches and leave remaining work queued. Preserve progress counts, completion events and cancellation.
- [x] Compare idle and playback throughput on a Logic library copy with pending work. Measure UI response times and audio underruns during playback, browsing and chat searches. Verify full-speed recovery after Stop, correct final counts and prompt quit mid-scan. Keep any temporary stall tracing developer-only and off by default.

Defer queue redesign, automatic folder reprioritization, database write changes and new settings until measurements justify them.

## 4. Roll integration

- [x] Add **Filter by Similar → Rhythm** for similar timing. Default off. Keep Interlocking Rhythm in Match for finding another part to layer. Replacing a groove with one that fills its gaps is a different operation.
- [x] Apply folder and pool restrictions first, then existing Filename and Tags filters. Rank the remaining candidates by rhythm and optionally Character with equal initial weights on comparable scores. Retain random selection among the top-ranked alternatives. Keep current behavior when Rhythm is off. Explain missing timing or no eligible candidates without falling back to unrestricted random selection.
- [x] Reuse indexed candidate data across rolls and score against the current sample each time. No work on selection. Respect locks and repeated-hit behavior. Verify that one undo restores the previous samples and redo restores the exact picks.
- [x] Test each filter combination in the UI and Edit chat on a copy. Verify readback in Plan, scoped results, first and repeat latency, and playback.

## Interfaces

| Capability | UI | Live session | AI Plan | AI Edit |
| --- | --- | --- | --- | --- |
| Layer preferences, rhythm matching and library-wide search | Yes | Yes | Yes | Yes |
| Results, explanations, timing and filter readback | Yes | Yes | Yes | Yes |
| Audition and Stop on explicit request | Yes | Yes | No | Yes |
| Save timing corrections | Yes | Yes | No | Yes |
| Change filters and Roll | Yes | Yes | No | Yes |

Extend `find_library_matches`, result readback and the corresponding live commands. Let Edit audition only on explicit request. Preserve stable source references for follow-ups like “play the second one”. Use the `filter` action of `set_track_roll_state` for rhythm and read it back with `get_track_roll_source`.

## Delivery checks for every phase

Extend existing match queries, result readback and Roll controls. Use the same validation and scoring in the UI, live session and chat. Update the TOML catalog, generated guide, command help and relevant user guides with each implementation. Check schemas, exercise UI and session in both directions, and run macOS and Windows tests. No extra prompt rules.

Use disposable Change of Phase and representative Logic library copies. Verify saved timing corrections after reopening. Test real Plan and Edit searches, follow-up audition, Stop, filter changes and Roll. Verify Plan cannot start sound or modify the song. Run Windows CI including catalog and Agent tests.

## Verification — 7 December 2026

- The macOS release suite passed 159 unit tests, three command reference tests and 15 portable project tests. Five existing optional tests were ignored. A native layout and hit test exercised both tabs. Both the Edit draft test and a live session ran all 16 combinations of Filename, Tags, Character and Rhythm on tagged fixtures. The draft test excluded a candidate outside the assigned folder. The live pass verified one undo and exact redo for every combination during playback with zero unfilled frames. Plan rejected audition and timing writes.
- All eight Layer combinations picked the expected controlled tones with tails trimmed after four decay constants. The default ranking matched explicit Brighter and Shorter. With two-second padded files, near-silence and quantization biased the existing mean centroid on some short tones. The UI correctly reported missed preferences. No change to the underlying measurement was made.
- On a disposable Change of Phase copy, all eight Layer combinations ran. Similar Rhythm found Loop12 and Loop15 for Loop04. Interlocking Rhythm returned a different ranking. Plan and Edit used the same matcher. A follow-up played the second result and Stop ended the audition. One Plan search tried combining Layer preferences with custom rules, received a validation error and retried successfully. A saved 120 BPM, 0.125 s correction survived reopening. Edit also saved and cleared the correction and verified both states using separate searches.
- Two live Rhythm plus Character rolls during playback took 91 ms and 84 ms including CLI calls, polling and the wait for publication. All nine hits shared one replacement. Undo and redo reproduced the exact region data. Edit also rolled the nine hits with Rhythm alone. These times cover a small track pool.
- The disposable Logic catalog had 38,806 files, 38,805 indexed and one pre-existing analysis failure. The index used 79,998,976 SQLite bytes including keys and pages, of which 45,102,991 bytes were envelopes. On restart, a whole-library query for Hollow Echoes 808 Bass 01 returned 15,374 eligible alternatives and 23,431 skipped with zero pending. The first search took 320 ms and the repeat 313 ms including session polling. Cancellation took 41 ms. These are first and repeated queries after restart with the OS cache intact.
- Three-second samples of backfill throughput measured 2,551 files/s idle, 100 during playback and 2,729 after Stop. While browsing and searching via chat during playback, 181 session reads had a 14.7 ms median and a 31.1 ms maximum including process startup. The audio output reported zero unfilled frames. These are local measurements. They do not establish the cause of earlier stalls.
- A native Quit with 38,314 outstanding backfill entries exited cleanly in about 70 ms. On reopening, backfill finished with the same counts. No diagnostic logging was added.
- A 130 BPM candidate auditioned against a 146 BPM reference reported 0 semitones in Together and +2.01 semitones aligned. These checks verify playback and rate changes. Musical fit still needs a listening decision.
- [Windows portable project CI](https://github.com/josh-tt/fframes/actions/runs/47797939415) passed on the separate CI branch, including the player build, project and Agent tests, schema checks, the four-filter fixture, undo, webview and sidebar checks. The optional million-file benchmark was skipped. Native hit testing was run on macOS. The 16-way matrix used live commands and Edit drafts, without manually clicking all combinations.

Defer procedural composition, a general rule editor, automatic downbeat detection and frequency-specific rhythm matching. They are separate decisions and do not block the four phases.
