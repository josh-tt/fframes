# Offline plug-in rendering with Pedalboard

**Status — implemented for the development helper.** See [setup, editing and storage](AUDIO_PROCESSING.md#offline-effects-and-instruments). The current format stores each clip revision in its rendered asset’s processing record. Packaged distribution and a graphical piano roll remain future work. The original design and acceptance criteria follow.

## 1. Run effects and synths in a helper

Start with a local Python environment containing [Pedalboard](https://github.com/spotify/pedalboard). Launch it as a child process with a small, versioned request protocol. fframes owns project access, source resolution, job IDs and temporary output files. The helper discovers plug-ins, describes their exposed parameters, restores a patch, renders and returns audio and the resulting plug-in state. A helper crash, timeout or cancellation should end the job and leave the editor usable.

- Discover AU effects and instruments on macOS and VST3 on macOS and Windows. Identify each by format and plug-in ID and record its vendor, version and load status. The user chooses between duplicate formats. Keep the installed binary path local to the machine.
- For an effect, start with a project asset or the source interval of a selected region. State the input bounds and whether existing region processing is included. For a synth, accept MIDI notes, tempo, patch state and parameter automation. Render a stereo WAV with an explicit release-tail length. Check sample rate, channel count, timing and reported latency.
- Test saving and restoring the patch in a fresh helper instance. Some instruments rely on separately installed sample content. Report missing content or unsupported state restoration when detectable and preserve the last successful render.
- Before distributing the helper, review [Pedalboard’s license](https://github.com/spotify/pedalboard/blob/master/LICENSE) and its dependencies against the intended release model. Test a packaged runtime on clean Mac and Windows machines. The same protocol can support a native helper later.

## 2. Store editable data with the song

| Owner | Proposed contents |
| --- | --- |
| Instrument clip in `Project.json` | Stable clip and note IDs. Each note stores MIDI pitch, velocity, channel, start and duration in clip-relative beats. Save the plug-in identity, patch reference, render tempo and settings, and current rendered asset ID. |
| Clip automation in `Project.json` | Identify each target by plug-in instance and stable parameter identifier where available. Store the value convention, clip-relative beat, and interpolation between points. Validate parameter identity on reload before replaying automation. Moving the clip carries its automation with it. |
| Project-relative plug-in state file | Store the plug-in’s opaque patch data under a proposed `PluginStates/` directory. Reference immutable versions so changing a patch preserves earlier revisions for Undo. |
| Project Media | Keep the rendered WAV under `Samples/` as an ordinary project asset. An instrument region references its editable clip and plays that clip’s saved render. For an applied effect, retain source asset, source bounds, plug-in state and render settings as provenance. |

The song document is authoritative for notes and automation. Reopening plays the saved audio even if the plug-in is unavailable. Re-rendering requires a compatible installation. Load existing audio-only projects with empty clip collections. Define project-version handling before writing the first editable clip. Keep future track automation in arrangement time so a track fade stays at its song position when a clip moves.

## 3. Share preview and Apply between Sample Editor and chat

Reuse the existing [audio job and audition workflow](AUDIO_PROCESSING.md). Sample Editor needs a plug-in picker, parameter controls, and a compact note and automation event editor for the first pass. Give Plan and Edit read access to plug-in capabilities and clip contents. Give Edit the same render, revise, audition, stop, cancel and Apply actions as the UI. Record the implemented operations and permissions in the command catalog.

A preview needs an identity that survives a chat follow-up. For example, “move the last note up an octave” resolves the preview clip and note ID, preserves the other notes and patch, and starts a new render. Keep the last playable preview available while its revision renders. Bind jobs to the open project and revision so an older completion cannot replace a newer take.

Apply publishes the chosen WAV, patch state, editable data and region together in one undo step. Applying a revision to an existing clip updates its notes and asset reference together. Handle track locks, failed publication and project switches through the same project transaction as other edits. Redo restores the stored audio, including any nonrepeatable synth variation. Keep files needed by Undo or Redo until their history entries expire.

## 4. Acceptance on a disposable project

1. **Effect.** Render a known WAV through AngleEQ with a recorded parameter change. Check the output differs from the source, audition and stop it, then cancel a second render. Verify original audio, project document, playhead and undo history through those steps.
2. **Instrument and revision.** Select the Absynth 6 instrument, capture its initial patch, and send D3, A3 and C4 with explicit beat positions, velocities and durations. Audition the first take. Ask chat to move C4 to C5. Read the notes back through the live API and Sample Editor, verify that single pitch change, and audition the revised take including its release. The project and its undo history should still match the baseline.
3. **Apply, Undo and Redo.** Apply the revised preview once. Verify a single editable region and a playable asset. Record the WAV hash and clip data. One Undo should restore the baseline project. Redo should restore the same clip, patch reference, automation and WAV hash without invoking Absynth again.
4. **Reopen.** Close and reopen the project, verify the note data and WAV hash, and play the region. Repeat playback with the helper unavailable. With the helper available again, revise a saved note and confirm the patch restores. Undo that revision and verify the previous notes and audio return together.
5. **Automation and portability.** Use a known automatable parameter, save a two-point change, and check the rendered response and the reloaded points. Exercise a failed plug-in load and a crashed render. Run a parallel effects and MIDI smoke test on Windows with redistributable VST3 fixtures. The licensed Absynth check runs on a machine where it is installed.

A graphical piano roll, live inserts, whole-track bounces and track-level automation are later milestones. The clip data and render operations above give a future piano roll the same editing and undo behavior as chat.
