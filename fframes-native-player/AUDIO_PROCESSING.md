# Audio processing jobs

Open **Sample Editor** in the upper display. On macOS and Windows, a wide upper display puts the effects rack below the waveform. Smaller displays retain a side panel. **Add plug-in** and **Sample tools** start processing the displayed source. See the [Sample Editor design brief](SAMPLE_EDITOR_DESIGN_BRIEF.md) for the full interaction inventory. In Libraries, a sample’s **…** menu offers **Open in Sample Editor**, **Inspect Analysis**, **Find Matches…** and **Import into Project Media**. In Project, open the sample’s details and choose **… → Open in Sample Editor**. Project sources use the project-owned file even if the original library is offline. **Find Matches…** opens results in Libraries. File and hit analysis uses registered library sources. From inspection, **Process this sound…** carries the selected bounds into processing. On macOS and Windows, choose **Region → Open in Sample Editor…** for a selected region. No work runs until requested. Choose a method, listen to individual results, then explicitly import, place at the playhead, or replace a selected region. The original recording stays available. A second sound can come from registered libraries or project media. The custom request accepts the same JSON as the live command.

The **Processing** panel shows the displayed sample name and the plug-ins in signal order. Parameter sliders support exact numeric entry. When a plug-in reports a linear scale, the panel shows its values and units. Other continuous controls use normalized percentages. Switches and choice parameters use their reported options. Changing a control edits the draft. **Render preview** creates a take. Audition the source or take in the footer, then use **Apply take…** to choose an available destination. After a parameter change, render again before applying.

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

Submit one JSON string to `run-audio-processing`. Read `get-audio-processing JOB` until ready, failed or cancelled. Audition with `audition-audio-processing JOB OUTPUT` or omit the output to stop. `cancel-audio-processing JOB` discards the pending result. Progress reports completed stages and channels. An in-flight upstream client call can finish before the worker stops. Temporary outputs expire when evicted from the recent jobs or when the project closes.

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

## Offline effects and instruments

In Sample Editor, choose **Choose offline plug-in…**, filter by name and pick the AU or VST3 installation you want. Select a project sample or region first for an effect. An instrument can start with no source. Edit a note as five numbers in order (MIDI pitch, start beat, duration in beats, velocity, channel). Set tempo, release tail, normalized parameters, or automation points, then choose **Render preview**. Listen, stop, revise, or use the existing import, place and replace actions. Only Apply changes the song.

Applying an output to Project Media or Arrange queues FluCoMa analysis of the saved WAV. In chat, `get_project_asset_analysis` reads its summary or a single hit by project asset ID. Previewing or cancelling a take starts no analysis. For a chat edit, analysis starts when the edit commits. Measurements live in the local preferences cache (`project-render-analysis.sqlite`). Opening a project reuses matching measurements and queues older renders that have none. This does not register a library or change a Roll pool. To browse these WAVs as library sounds, register their folder normally.

Set **Take name** in Sample Editor or supply `render_name` in chat or a live render request. Apply uses that label for the project WAV and its regions. Omit it to use the plug-in name. Revisions retain the name unless changed. Duplicate names use the usual project numbering.

The helper requires a local Python environment with `pedalboard==0.9.26`. Install it in a virtual environment named `pedalboard` inside the player's preferences directory or set `FFRAMES_PEDALBOARD_PYTHON` to its Python executable. Plug-ins and their licenses and sample content must be installed on that machine. The app does not redistribute Python, Pedalboard, or plug-ins.

Pedalboard is the only plug-in host. The helper requests stereo for instrument renders. Pedalboard does not expose a separate audio input for an external sidechain. A plug-in with a fixed mono main input and stereo output can fail during loading, before MIDI is sent.

Use `list-audio-plugins` and `inspect-audio-plugin` to discover exact installation keys and parameter names. `render-audio-plugin` takes a JSON request. For an instrument specify `kind`, `plugin`, `tempo`, `tail_seconds`, and `notes` such as `[{"id":"lead","pitch":60,"velocity":96,"channel":1,"start":0,"duration":1}]`. For an effect set `kind` to `effect` and provide `input` with a project asset or region ID. The region input uses its unprocessed source interval. Neither region effects nor mix levels are baked in. An automation point has a clip-relative `beat`, parameter key and normalized `value`. Output is stereo at 48 kHz.

In Sample Editor, choose **Add chain effect…** to append an installed effect or Pedalboard’s built-in Reverb. Open an effect row to edit its normalized parameters and beat-relative automation, move it earlier, or remove it. The source and effects share one release tail, one preview and one Apply. Allow enough release time for the reverb to decay.

In chat or a live render request, supply `effects` in signal order. For example, append `{"id":"space","plugin":"builtin/Reverb","parameters":{"room_size":0.75,"wet_level":0.3}}` after an installed EQ stage. Omit the array on revision to keep it, send an empty array to remove all effects, or replace it with the complete ordered list. Keep the returned stage IDs for existing effects so their patches follow them when reordered. The saved take includes the source and all effect states; revisions render from the original notes or source audio.

Pass `from_job` or `from_asset` to revise an existing recipe. Omitted fields retain their values. A supplied note list replaces the list, so retain IDs for unchanged notes. `get-plugin-clip ASSET` reads the applied recipe. Each take has an ordinary project-owned WAV, immutable patch under `PluginStates/`, and recipe in the asset’s version 1 `processing` record in `Project.json`. The region references that asset. Playback, Undo and Redo reuse the recording even without the instrument. Keep the whole project directory when moving a song. A fresh render requires the installation and any external content its patch uses.

Opening an applied take in Sample Editor checks the instrument or source effect and each chain effect against the local plug-in list. Missing stages are named in signal order. The saved WAV can still play. Opening the project alone does not trigger this check. Presence in the list does not verify licenses, presets or external samples.

This pass is offline. There is no piano roll, live insert, track automation, or plug-in vendor window.

The opt-in native test `offline_plugins_from_sample_editor_controls` drives the picker, note and parameter editors, Render, Listen and Stop using AngleEQ and Absynth 6. Set `FFRAMES_PLUGIN_TEST_PROJECT` to a project containing a short audio sample. The test uses Save As to work on a temporary copy and needs an audio device. The Windows integration uses CHOWTapeModel and Magical 8bit Plug in the same render and Agent workflow.

Render one take at a time. Every successful preview created in an active Agent turn stays available through that turn. After the turn, the current job and the eight most recent previous successful jobs can be inspected, auditioned and applied by their original IDs while this project remains open. Apply can omit the output index for a single-output take. A rejected Apply leaves the draft untouched and can be corrected at the same destination. An unresolved rejection still prevents committing a partial arrangement.

Chat renders run in the background. Choose **Show in Sample Editor** beside a take in the reply to inspect that exact job, then **Listen** to audition it. Opening a result neither starts its audio nor changes the arrangement or transport.


Each automation point’s optional `interpolation` controls the segment to the next point on the same parameter. `step` (default) holds the value, `linear` ramps at a constant rate and `smooth` eases in and out. Set a point at beat zero to start a ramp immediately. The last value holds through the tail. Source and chain effects use the same rules. The offline helper updates ramps every 64 samples at 48 kHz and keeps the authored boundaries. The main Sample Editor display is read-only. Render a new preview to hear changes.

Live Sample Editor audition additionally requires Python `sounddevice` in the Pedalboard environment and an available stereo output device at 48 kHz. The isolated worker keeps each effect loaded while looping. The live control rate is one update per 256 frames. Offline rendering retains its finer automation resolution. Instruments continue to use Render preview. The built-in Pitch effect runs the player's Signalsmith engine and compensates its latency in the rendered take.
