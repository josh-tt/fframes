# fframes Sample Editor · design brief

Give this document to the mockup designer. Design a desktop audio editor embedded above a song arrangement. The musician’s main question is “What will this change sound like, and where will it go if I keep it?” The editor works offline. Moving a parameter changes a recipe. Rendering makes a temporary take, audition plays it, and Apply is the deliberate project edit.

## The objects on screen

| Object | What it means |
|---|---|
| Source | The original audio for an effect. It may be a library file, a detected hit, a project-owned sample, or the source interval of a placed region. An instrument can generate sound from notes alone. |
| Region | A timed placement in Arrange. Several regions can share one source file. Selecting a region highlights its source interval on the full waveform. |
| Draft | Current plug-in, ordered effects, notes, parameters, automation and render settings. The draft can differ from the last rendered audio. |
| Take | A temporary rendered result. A separation job may have several named outputs. Choosing a take or an output must never implicitly apply it. |
| Applied asset | An ordinary project-owned WAV. A plug-in take also retains its recipe and patch so it can be revised later. |

## Opening and navigating

- From a single selected Arrange region, open Sample Editor from the inspector or use the track’s processing action. Selection can follow a different region. From Project Media, open file details and choose Open in Sample Editor to see the whole asset. A library file’s menu offers the same destination. From hit inspection, carry the selected hit bounds into processing.
- Chat can reveal a specific temporary result in Sample Editor. Revealing it does not play it, apply it, or move the song playhead. The lower pane shares Harmony and Sample Editor tabs. Expand replaces the main workspace until Split View is selected.
- Libraries and Project Media stay in the left media browser. The Arrange inspector and chat remain separate. Changing a source, choosing a parameter and selecting an audition target are independent operations.
- Display the human-readable source filename, duration in seconds, and partial range when applicable. Show a useful empty state with no selection. Distinguish loading, missing project media, unavailable library audio, and a missing plug-in. A project-owned sample can still work when its original library is offline.

## Waveform, notes and automation

- Display the whole file with a seconds ruler. Shade the selected source span, mark its edges and dim the rest. A region uses its source offset and rate-adjusted length. Processing reads the unprocessed source interval. Track mix and region effects are not baked into that input.
- The current waveform is a peak overview. An applied instrument recipe can show note positions, pitches, durations and velocity beneath it. This is a readout of authored notes. Do not label it as a transcription or a MIDI editor.
- Display one automation curve at a time. Touch or keyboard-focus a parameter to follow it. A parameter selector allows inspection without moving a value. Disambiguate identical names by chain stage. If a parameter has no points, show a static guide, not an invented envelope.
- Points use clip-relative beats and normalized values. Step holds a value until the next point. Linear ramps at a constant rate. Smooth eases in and out. A lane can contain mixed shapes. Setting a lane-wide shape preserves all beats and values. The last point holds through the tail. Show the focused parameter, curve type, and an explicit way to add or edit points.
- The large curve and note display are read-only today. Editing points or notes goes through the settings editor. Render again to hear changes. The waveform of a saved file remains that recording even when the draft curve changes.

## Effects and instruments

- Offer Add plug-in and Sample tools when beginning with a sample. Discovery lists installed AU or VST3 versions where supported. The installation key matters. Two formats with the same display name must remain distinguishable.
- Searching the listed choices, searching the full catalog and backing out must be possible. Loading a plug-in may fail independently of listing it. Keep the source available and offer another choice. Preserve diagnostic details. Never imply the audio file is broken because a helper failed.
- The primary stage is a source effect or an instrument. Later stages are effects in processing order, including built-in reverb. Add a stage, open its controls, move an eligible stage earlier, or remove it. Make the active stage obvious. All stages render together.
- Continuous parameters have a slider and exact numeric entry. Use host-reported units and ranges when available, normalized percentages otherwise. A boolean is a switch or checkbox. A discrete choice needs named options. Plug-ins can expose dozens of parameters with generic names. Keep every parameter accessible through All parameters and search. A large instrument must not push Apply offscreen.
- Instruments accept authored notes with MIDI pitch, start beat, duration in beats, velocity and channel. Support adding and editing notes. Render settings include tempo, release tail and optional take name. The tail allows delay or reverb to finish. A default take name comes from the plug-in.
- A temporary take can be revised. An applied plug-in asset can reopen its saved recipe. Revision starts from the original audio or notes with the saved settings. Missing plug-ins are named in chain order. The saved WAV still plays. Re-rendering needs the installed plug-in and its licensed content.

## Sample tools

| Tool | Behavior the mockup must account for |
|---|---|
| Separate harmonic / percussive | Produces two auditionable layers. |
| Separate sines / residual | Separates tracked sinusoids from remaining audio. |
| Separate attack / body | Produces an attack and a body. An optional second sound can supply an alternate attack mix. |
| Find recurring components | Estimates spectral components. Results are numbered, not guaranteed instrument identities. Activations can provide candidate groove events. |
| Rebuild rhythm with second sound | Uses spectral material from the second input to reconstruct the first sound. |
| Morph with second sound | Interpolates between two sounds. The second input must cover the first input’s duration. |
| Filter using second sound’s templates | Learns templates from the second sound and produces component outputs from the first. |
| Morph spectral templates | Learns from both inputs and morphs templates with the first input’s activations. |
| Choose second sound / custom request | Pick another registered library or project source, or enter an advanced processing request. Advanced options include component count, iterations, seed, interpolation, per-output remix gains and event sensitivity. |

Library sources can also lead to **Inspect file and hits** and **Find matches**. These open dedicated library views. Similar and Contrast compare sound characteristics. Layer can prefer brighter/darker and shorter/longer. Similar Rhythm compares accents. Interlocking Rhythm looks for gaps. Rhythm matching does not guarantee harmonic compatibility. Respect the chosen folder or pool. Match auditions can play the reference, candidate, both together, or tempo-aligned where supported. None of these listening actions changes the arrangement.

## Preview, compare and apply

1. **Render preview** starts an offline job. Show progress, cancellation, failure with a useful recovery path, and ready. A first render is a normal state, not a warning. Jobs with multiple outputs need an output selector. FluCoMa processing has bounded input durations and computational limits. Suggest a shorter interval when appropriate.
2. **Audition** uses its own playback path. In the wide rack, Source and Take choose a target. Play starts the selected target; Stop ends the audition. Selection alone does not start playback. Allow the original, the current output and a previous take when one exists. Leave the song transport and region selection alone.
3. **Out of date** means settings changed after rendering. Let the user hear the last render, distinguish it visually from the current draft, and require a fresh render before Apply. Do not suggest a slider is a live insert.
4. **Apply take** reveals only valid destinations. Import adds an asset to Project Media without placing a region. Place adds it at the playhead on the destination track. Replace targets one selected region, retains its timeline placement, duration, rate and mix, and resets the source offset. Play groove uses eligible component events and a chosen project sample to create multiple placements.
5. Respect track locks and destination validation. An arrangement edit is undoable in one step. Imported media remains available for redo. A rejected Apply leaves the draft available. Applying queues analysis of the saved WAV. Merely previewing does not.
6. A preview is temporary and can expire on eviction or project close. Apply to retain it with the project. Song playback from an applied WAV does not require the original plug-in.

## Mockup request

Draw the wide desktop state first. Use a quiet filename header, an ordered effects list in the left column. Place the waveform, seconds ruler and one focused automation lane to its right, with horizontal parameter controls below. Keep a persistent bottom audition strip and one unmistakable Apply action. Put less frequently used controls in named menus. Reserve mint for audio and selection, orange for commitment or playhead, and warnings for actionable problems.

Use **Deep Dive Synth Bass 03.caf**, **15.738 s**, **Bucket Delay**, **Delay time 480 ms**, **Feedback 62%**, and **Wet mix 38%** for the hero state. Also draw a short window, a many-parameter instrument, a long plug-in catalog with a failed choice, a two-input separation with multiple outputs, and a modified draft with an older take. Show how focus, hover and disabled states look at actual size.

The concept’s separate stereo waveforms, draggable selection handles, draggable curve nodes and synchronized audition playhead are design proposals. The current overview does not promise those interactions. Likewise, avoid implying live effects, a vendor plug-in window, track automation or piano-roll editing. Keep these proposals visibly distinct from tested behavior.
