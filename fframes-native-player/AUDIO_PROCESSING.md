# Audio processing jobs

Open **Sample Editor** from the media tabs. In Libraries, a sample’s **…** menu offers **Open in Sample Editor**, **Inspect Analysis**, **Find Matches…** and **Import into Project Media**. In Project, open the sample’s details and choose **… → Open in Sample Editor**. Project sources use the project-owned file even if the original library is offline. **Find Matches…** opens results in Libraries. File and hit analysis uses registered library sources. From inspection, **Process this sound…** carries the selected bounds into processing. The track menu also offers **Process selected region…**. No work runs until requested. Choose a method, listen to individual results, then explicitly import, place at the playhead, or replace a selected region. The original recording stays available. A second sound can come from registered libraries or project media. The custom request accepts the same JSON as the live command.

| Method | Audible result |
|---|---|
| hpss | Harmonic and percussive layers |
| sines | Tracked sinusoids and their residual |
| transients | Attack and body. Providing another sound adds a third preview mixing it with the body at time zero. Trim the second input to the desired attack. |
| nmf | A chosen number of recurring spectral components. An optional second input seeds the first component with a learned example spectrum. Other components adapt. An output index is never an instrument label. |
| nmf_cross | Rebuilds the first sound using spectral material from the second. Short textures are practical for the second input. |
| audio_transport | Interpolates between two sounds. The second input must cover the first input's duration. |
| nmf_filter | Learns spectral templates from the second sound, then filters the first sound into a component for each template. |
| nmf_morph | Learns templates from both sounds and morphs them using the first input's activations. |

All eight use clients from the pinned FluCoMa C++ core. The app handles decoding, job management, gain summing, attack replacement, activation peak picking and arrangement edits. No Python, separate FluCoMa installation or Demucs model is required. These operations make no promise of isolated instrument stems.

## Live requests

Submit one JSON string to `run-audio-processing`. Read `get-audio-processing JOB` until ready, failed or cancelled. Audition with `audition-audio-processing JOB OUTPUT` or omit the output to stop. `cancel-audio-processing JOB` discards the pending result. Progress reports completed stages and channels. An in-flight upstream client call can finish before the worker stops. A newer accepted job or a project switch discards the previous temporary files.

```json
{"method":"nmf","input":{"library":"LIBRARY_ID/break.wav"},"other":{"library":"LIBRARY_ID/snare.wav"},"components":3,"iterations":30,"seed":0,"gains_db":[-6,0,0]}
```

The four output indices in this example are components 0, 1, 2 and their remix. Listen to the first component before assuming it contains the snare. The source selector accepts exactly one of `library`, `asset` (project asset ID), or `region` (region ID). Add `slice` to select a current default-onset hit, or specify an explicit original-file interval using `start` and exclusive `end` in seconds. A region uses its original media, source offset and rate-adjusted source span. Region or track effects are not rendered into the input. Previewing a slice from another detector uses its explicit source bounds.

Controls include 2–8 components (default 3), 1–100 learning iterations (default 30), a nonnegative 16-bit seed (default 0), interpolation from 0 to 1 (default 0.5), and optional per-output gains from −120 to +24 dB. The remix is floating-point and can exceed full scale. NMF reports activation peaks in source-relative seconds and normalized strengths per component. `event_threshold` (default 0.12) and `min_gap_seconds` (default 0.035) control ghost-note sensitivity and repeated peaks. Peak timing is on a 256-sample hop and may fall after the physical attack. The event list is editable musical material, not verified drum transcription.

Use `apply-audio-processing JOB JSON` for the explicit project actions.

```json
{"action":"import","output":0}
{"action":"place","output":0,"track":"TRACK_ID","start":8.0}
{"action":"replace","output":3,"region":"REGION_ID"}
{"action":"groove","component":0,"track":"TRACK_ID","asset":"PROJECT_CLICK_ASSET","start":8.0}
```

Groove creates a region per detected peak, using the chosen project sample and peak strength as region gain. Place extends the song if needed. Replace preserves the region's start, duration, rate and mix and sets source offset to zero for the new output. An arrangement action checks the destination lock and creates one undo entry. Imported audio stays in Project Media on arrangement undo, so redo uses the identical audio. Import alone creates no timeline region. The asset retains the request, source revision, processed interval, channel count, backend version, and output index. Temporary jobs do not survive a relaunch.

## Processing limits

Decoding converts to 48 kHz. Mono stays mono and stereo stays stereo. Multichannel inputs follow the existing stereo downmix. Stereo NMF uses shared templates learned from the mid signal to keep component indices aligned across left and right. Other operations run per output channel. The worker accepts up to 60 seconds per input, with additional bounds for NMF memory and cross-synthesis cost. For long recordings, choose a hit, region or interval. Library scanning and existing exact matching are unaffected.

## Repeatable acceptance checks

Run the native `projects::processing::tests` suite. The synthetic mono signal combines a sustained tone with short impulses. Check output lengths, finite nonzero samples and reconstruction error for the four separation methods. The stereo portable-project test checks cancellation, offline input, locked edits, saved provenance and undo/redo. NMF event tests check minimum separation and relative strength.

For a musical check, use two bars of Cooh Chipbeat, guide the first NMF component with a short backbeat excerpt, audition it in isolation, then compare the original with a remix at `[-6,0,0]` dB. Use that component’s groove with an RDAM one-shot. In the local demonstration a 2.79 s excerpt produced 20 peaks on that component at threshold 0.2 and a 55 ms minimum gap. These are candidate playing positions, not a ground-truth snare count. The other demonstrations replace the attack of MetallicYeld1 and resynthesize Chipbeat using Metallic Drone. The musical quality of each result is a listening decision.
