# Inspect a library sound

Open Libraries and choose **Inspect** next to a sample. In the arrange view, select one region and choose **Inspect source** to inspect the library hit containing its original source offset. A region without a library origin cannot identify a source. File, previous hit, next hit and Back change the view. Audition plays the displayed interval on the preview output. It leaves the song, assignments, undo history and playhead alone. Match opens the existing search with the file or detector hit as its reference.

## Measurements and evidence

| Record | Meaning |
| --- | --- |
| Embedded metadata | Publisher tags, including any claimed key. |
| File and hit families | Version 4 measurements. Timing, level, timbre and pitch are measured independently for each interval. |
| Musical estimate | A versioned machine-local inference for the whole file. It can disagree with the publisher or return unknown. |

The time range uses source seconds and an exclusive end. Choose **Range** and enter two numbers separated by a space. A custom range has its own summary and audition. Matching currently accepts named hits and whole files. Choose a curve to graph a measurement, change component for vector measurements, and page through up to 256 frames at a time. Page statistics summarize valid numeric observations per component. Sinusoidal frames carry up to 16 peaks with frequency and magnitude. Their ordering can change between frames.

The inventory returned by `get-library-analysis-capabilities` lists all 20 channels. MFCC, chroma and spectral shape use the upstream clients and their centered padding. Other curves use forward 1024-sample frames at a 256-sample hop, including a final zero-padded frame. The envelope is a PCM peak calculated by fframes. The separate amplitude_change curve samples upstream AmpFeature’s fast-minus-slow envelope every 256 samples. Loudness, YINFFT, alternative pitch estimators, Mel, onset, novelty and sinusoidal features call FluCoMa. Upstream Stats supplies the seven page statistics.

## Live examples

Substitute a registered library ID and indexed relative path. Hit indexes and page numbers start at zero. Wait for inspection.detail.status to become ready or failed before requesting the next page.

```sh
session set-library-inspection 'LIBRARY_ID/Drums/loop.wav' --slice 5
session set-library-inspection --region REGION_ID
session audition-library-inspection true
session audition-library-inspection false
session set-library-inspection-detail '{"channel":"mfcc","component":3,"start":0.2,"end":0.4,"page":0}'
session get-library-browser
session set-library-inspection-detail '{"set":{"detector":"gate","sensitivity":0}}'
session set-library-inspection 'LIBRARY_ID/Drums/loop.wav' --slice 0 --slice-set '{"detector":"gate","sensitivity":0}'
```

Omit the detail request to cancel. Omit the inspection source to go back. Changing a detector calculates and opens its whole-file hit list. Alternate match queries accept the same `slice_set` and search only sources indexed with those settings. Unmeasured candidates cannot contribute hits. A gate returns activity intervals with gaps. The other detectors return attack-to-next-attack intervals.

## Cache and verification

Default summaries still run automatically for every owned file. The default onset indices remain unchanged. Requested waveforms, range summaries and curve pages are cached separately by source revision and parameters. Amplitude, novelty, transient and gate segmentations each have their own versioned cache and matching index. Alternate passes run on request. No curve or alternate pass is enabled for an entire library by default. Decode runs on a background worker. A long source still requires a full decoded buffer. Cancellation suppresses publication and is checked between processing steps. It cannot interrupt an FFmpeg decode already in progress.

On Cooh Chipbeat, the default set contains 87 hits. At sensitivity zero the amplitude, novelty, transient and gate sets contained 268, 235, 134 and 105 intervals. Their boundaries were checked against the official CLI on the same mono input. We also compared 962 frames from the whole loop and 9 from a short hit against the official MFCC, chroma and spectral shape outputs, including across page boundaries (absolute and relative tolerance 0.00003). These checks do not establish parity with the CLI presets for the other curve types.

The experimental key estimator uses Krumhansl–Kessler major/minor profiles. If mean chroma is inconclusive on a file of at least one second, it tries a separate 22.05 kHz YINFFT pitch-class histogram with a 4096-sample window and 1024-sample hop. Both inputs use the same abstention criteria. At least 18% voiced coverage, best correlation of 0.65 and a margin of 0.08 are required. A near-single pitch class is rejected. The returned confidence is the difference between the two highest correlations. It is not a probability. Search does not currently rank by estimated key.

The [synthetic fixture generator](experiments/tonal_fixtures.py) produces 12 development tonal phrases, 12 held-out tonal phrases with a different contour, register and timbre, and four abstention cases. The estimator identified all 24 labeled phrases and withheld a key on drums, a single note, silence and a chromatic exercise. No accuracy claim is made for commercial mixes or polyphonic material. Key results live in their own table and include their input, estimator version and v4 analysis version. They are never written to the source or project.

For a repeatable curve comparison, run [verify_inspection_curves.py](experiments/verify_inspection_curves.py) against an inspected file in a disposable preview. The test covers native mono tone, impulse and silence fixtures as well as the downmixed stereo Cooh loop. On that 5.58-second loop, the JSON values and page metadata for all four MFCC pages took 248,004 bytes before SQLite overhead. Chroma took 241,413 bytes. This is why frame curves are retained on request.

The pitch family returned by `get-library-sample-analysis` and `get-library-browser` includes `nearest_note`, `nearest_midi_note` and `nearest_note_cents_offset`. Each describes the median voiced pitch of the inspected file, hit or range. A4 is 440 Hz, MIDI 60 is C4, and positive cents are sharp. Labels use sharps. Unknown pitch returns three nulls. These are computed on read, including for existing caches. For ranked searches use the existing numeric criterion `median_voiced_pitch_hz`. For example, to find A4 hits within 10 cents use a required range from 437.466 to 442.549 Hz with hit candidates. In Libraries and `search-library --query`, a whole query such as `A4` matches text or measured nearest note. Use `note:A4` for measured whole-file pitch only. Case, sharps and flats are supported. A missing or unreliable pitch cannot match the measured filter. For note searches within the default hits use `hit-note:`. Existing cached measurements become searchable on startup without rescanning audio.

### Search library files and their hits

The Libraries search box, `set-library-browser true --query TEXT` and `search-library --query TEXT` share one grammar. Combine filters and a text phrase. For example, `snare duration:..350ms attack:..12ms tail:20ms..200ms` filters short, fast-attack samples whose paths or tags match “snare”. Time defaults to seconds. Each bound can specify s or ms. All numeric bounds are inclusive.

- `note:F#2` searches measured whole-file pitch. `note:Gb` accepts any octave. Bare `A4` still finds both text and measured pitch.
- `hit-note:F# density:3.. bpm:170..174` finds files with a measured F-sharp hit, at least three detected onsets per second and a matching publisher BPM tag. Results contain `first_matching_slice_index` for the first matching default hit in each file. Click its row to audition that hit, or click Inspect. The AI can use `audition-library-sample SOURCE --scope LIBRARY_ID --slice INDEX` or `set-library-inspection SOURCE --slice INDEX`. All other filters still describe the whole file.
- `key:F minor` uses the publisher key. `estimated-key:Fmin` uses the experimental tonal estimate. Unknown evidence never satisfies that filter. Attack means time to peak, and tail means peak to the last −20 dB crossing. Density counts detected onsets per second. These measurements can describe loops as well as one-shots.

Use `get-library-analysis-capabilities` and read `library_search` for the supported fields, sources and units. Browser typing errors appear in `get-library-browser.search_error`. Scope, ownership and project import behavior are unchanged.
