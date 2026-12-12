# Song creation and audio editing ideas from Scarlet

Working notes for the native player. The audit describes fframes at `fe416721` and Scarlet at `7ab7752d`. The features below are proposals. See also [Audio ideas](AUDIO_IDEAS.md) and [Rhythm matching](RHYTHM_MATCHING_PLAN.md).

The production workflow to aim for is simple. Give the Agent a reference song and an eight-bar loop. Ask for a five-minute arrangement with a similar energy progression, complementary sounds from the user's library, fills and transitions. Audition the draft, inspect the decisions and keep the arrangement, automation and mix editable.

## Energy audit

**We already measure energy.** Today you can inspect a loop's accents, compare the loudness of marked sections and measure the spectral balance of the master. The missing link is a time series for the entire mix or reference, aligned to musical time, that can suggest where the arrangement changes.

| Existing capability | Where it lives | What reaches the user or Agent |
| --- | --- | --- |
| Source energy | [Rhythm profile and cache](src/projects/rhythm.rs) | At 44.1 kHz each 441-sample block stores mono mean square plus five frequency bands split at 60, 160, 500 and 4,000 Hz. Library profiles are cached separately from descriptive tags. |
| Rhythm Grid | [Grid and region analysis](src/projects/rhythm.rs), [feel](src/projects/rhythm/feel.rs), [controls](TIMELINE.md#mix-analysis-and-rhythm-grid) | Select a region for audio before the track mixer, or a file in Libraries or Project Media for the original. The panel previews 128 sixteenths. Agent tool `analyze_rhythm_grid` pages through longer material and returns RMS dBFS, relative accents, density and feel. Request `bands:true` for band levels. |
| Live playback | [Audio meters](src/audio.rs) | Three-band feedback during playback. The meter does not retain a song history. |
| Stereo loudness curves | [Core loudness analysis](../fframes/src/audio_analysis.rs), [CLI waveform drawing](../fframes/src/renderer/cli.rs) | The core computes 400 ms momentary and 3 s short-term LUFS every 100 ms. The CLI already plots momentary loudness. The standard report retains maxima, integrated loudness, loudness range, peaks, clipping and silence. |
| Mix and section summaries | [Mix measurement](src/projects/measurements.rs), [Agent schema](src/agent/tools.rs) | Arrange → Analyze Mix… or `analyze_mix` measures the master, cycle, section, time range or selected tracks. The report includes integrated LUFS and true peak for existing section ranges. Five band shares and stereo correlation cover the requested span. `listen_to_mix` auditions up to 20 seconds. |
| Musical alignment | [Timing resolution](src/projects/rhythm.rs), [library capabilities](analysis_capabilities.json) | Grids use supplied or saved timing, applicable source metadata or naming hints, or project tempo. Straight, swing and triplet estimates use a known grid. The library lists audio-derived tempo, beat grid and downbeats as unimplemented. |

### Where information is lost

1. The core already creates both LUFS curves. `analyze_audio` reduces each to its maximum for the report. A single maximum cannot tell the Agent *when* a chorus lifts.
2. The native mix job computes a profile for each channel, then sums every frame into five totals. That preserves the overall spectrum but loses the bar where the bass disappears. Repeated range queries can approximate a curve, at the cost of repeatedly warming the effects and limiter from song start.
3. The mix job takes boundaries from the song's existing section list. A blank marker lane leaves no musical boundaries to compare. Silence detection still works.
4. Relative accents are normalized to the loudest step of the input. Two loops can have identical accents and very different levels. Density counts active cells within 20 dB of peak RMS. A sustained pad can fill every cell with few attacks. Neither metric alone measures musical intensity.

### First implementation to try

Start with a song whose tempo and bar origin are known. Use the existing mix pass to produce an optional per-bar series, retaining seconds and bar numbers. For an unaligned reference, start with fixed time windows and allow manual alignment.

- Accumulate left and right power separately before combining. A mono sum can cancel wide bass or stereo effects. Keep absolute band power alongside relative shares. A larger bass share can mean the hats stopped.
- Reuse the loudness windows and retain their timestamps. Keep section integrated LUFS from the existing gated calculation. Avoid averaging decibel readings. Add attack counts separately from sustained activity.
- Show a compact curve above Arrange with a reference overlay. Let the user select and hear a change. Expose the same scoped series to the Agent and live session with paging. Preserve the current summary as the inexpensive default response.
- Detect sustained steps and ramps, rank candidate boundaries, and show the measured change and confidence. Snap only when timing is reliable. Let the user accept, move or reject proposed markers in one undoable edit. Preserve authored sections.
- Add beat tracking for unknown references later. Scarlet's `apps/server/src/services/musicBeats.ts` uses spectral flux, autocorrelation, dynamic programming, low-end accents in groups of three or four, and sustained level changes. It reports ambiguous half/double tempos. Its level segments provide evidence for a build or drop. Verse and chorus recognition would also need evidence such as repetition or instrumentation.

**Acceptance checks.** Try a constant pad, a single loud fill, a gradual build, a sustained 6 dB step, a bass entrance at constant total level, opposite-polarity stereo, silence, and an off-grid pickup. A fill should not create a lasting boundary. Verify window times against source samples, compare the same mix before and after adding markers, and check that UI, session and Agent agree. Keep uncertain results unlabeled.

## Production ideas in suggested order

### 1. Arrange from a reference

Compare energy, drum activity and band balance across phrases. Align the reference by bars, scale the arrangement to the desired length and map changes onto the user's material. For example, thin an eight-bar intro, add percussion over eight bars, bring in bass for sixteen, then remove drums for a breakdown. Preserve locked tracks and let the user audition individual transitions.

### 2. Production skills

Give focused instructions to the Agent using existing sample search, Roll, groove application, analysis, automation and audition tools. Each skill should explain what to inspect, what to preserve, how to edit and how to check the result.

| Area | Candidate skills |
| --- | --- |
| Composition | Build groove, drum programming, bassline, chord progression, sample selection |
| Arrangement | Arrange song, create variation, create fill, build tension, transition, breakdown, drop |
| Mix | Gain staging, mix balance, sidechain, reference matching, mix review |

For **Create Variation**, inspect an eight-bar loop, identify rhythmic and harmonic anchors, preserve the kick and bass relationship, vary percussion every four bars and offer a fill at the end of bar eight. Audition across the loop seam. Keep the changes editable and grouped for undo.

### 3. Learn a production profile

Adapt Scarlet's Learn workflow (`packages/mcp/src/learn-tools.ts`) to several user-selected references. Save a sound profile separately from an arrangement skill.

- **Sound profile.** Capture spectral balance, drum textures, dynamics, stereo width by band and harmonic tendencies. Use these to rank library candidates alongside Roll, similar and interlocking rhythms, and JIT-MPE chord and note search.
- **Arrangement skill.** Describe entry and exit patterns, phrase length, variation, fills, transitions and tension. Show supporting examples and let the producer correct the interpretation.

An illustrative profile might suggest 126–130 BPM, a 16-bar intro, 32-bar main section, 16-bar breakdown, dense drums, 56% swing, syncopated bass, changes every eight bars, fills every sixteen, narrow lows and wide percussion. Flag uncertain inferences from a stereo master. Let the user apply just the palette to selected tracks while preserving the groove, or just the structure to their own sounds.

### 4. Generate editable automation

Scarlet's `packages/mcp/src/music-dips.ts` turns speech intervals into volume keyframes, merging short gaps. Adapt that idea to transients, beats and section boundaries. Preserve existing automation outside the selection and preview overlaps before replacing points.

| Request | Proposed edit |
| --- | --- |
| Make space for the kick | Draw bass gain dips around actual kick attacks with adjustable recovery |
| Create a pumping groove | Repeat a tempo-synced gain shape |
| Build tension before the drop | Raise filter cutoff and reverb, then reset at the boundary |
| Widen the chorus | Automate width and audition in mono |
| Leave room for vocals | Ride competing instruments around vocal phrases |
| Intensify the last four bars | Increase sends or modulation |
| Humanize percussion | Vary timing and gain within limits while preserving anchors |

### 5. Review the arrangement and mix

Use Scarlet's picture review and evaluation approach (`packages/mcp/src/picture-check.ts` and `evals/README.md`). Attach an audition range, measurements and a proposed edit to each finding. Allow accept, reject or keep with a reason. Separate measurable faults from taste.

| Evidence | What to audition |
| --- | --- |
| Coincident kick and bass energy, overlapping transients | Envelope, sidechain or timing changes |
| Increased sub power or poor correlation | Low-end balance and mono compatibility |
| Sample discontinuity or sudden level jump | Crossfade or gain ride |
| Repeated percussion over many bars | A fill or alternate rhythm |
| Conflicting pitched material | A harmonically compatible alternative |

Build repeatable cases from disposable songs and human-approved edits. Compare timing, preserved anchors, clipping, transition continuity, undo and listening preferences across Agent changes. Keep multiple musically valid outcomes possible.

## Rendering and playback experiments

Measure actual bottlenecks before adding caches. Test a 50-track project where replacing one snare affects that region, its effects, drum bus, master and any dependent sends or sidechains. Reuse unaffected PCM and keep processing workers warm. Prioritize the playhead, audition completed ranges early and freeze expensive processing in the background where useful.

Fingerprint source revisions, timing, parameters, automation and routing. Account for compressor history, latency, effect tails and feedback. Compare cached playback with an uninterrupted render across edit boundaries. Start with expensive offline sample processing, where the player already supports [auditionable takes](AUDIO_PROCESSING.md), harmonic/percussive separation, transients, NMF and spectral transformations.
