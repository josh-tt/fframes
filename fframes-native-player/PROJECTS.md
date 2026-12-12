# Portable song projects

See [Find matching library files and hits](LIBRARY_MATCHES.md) for the Libraries browser and live search commands.


Build the native player with `cargo build --release -p signal-lab --bin fframes-projects`. Launch `fframes-projects` to see New Project, Open Project and the ten most recently opened songs. Pass a project folder or its Project.json to open it directly. On macOS and Windows, **File → Project Chooser…** returns to the list. **File → Open Recent** opens a song directly. Opening another song reuses the project window and starts the new song paused.

## First song

1. Choose **New Project** and give the new folder a name. The song starts with one empty audio track, 120 BPM, 4/4 and 32 seconds.
2. Open **Media**, click the **+** beside Project Media and pick a sample. The project owns its copy. Select the file, select the destination track in Regions view, and locate the playhead.
3. On the sample detail page, choose **… → Place on Selected Track at Playhead**. Use **Track → Add Audio Track** for one track or **Add Audio Tracks…** to enter a count. Missing samples also show **Relink…** beside the file name. Placement extends the song if necessary. Undoing placement leaves the imported file available.
4. Edits autosave. **Save As** makes an independent project including its available samples. To move a song, move its entire folder. Open the document at its new location or use Locate in Recent Projects. Remove only forgets the recent entry.

## Files and recovery

Project.json stores a version, project identity, title, duration, master gain, arrangement and asset catalog. Regions reference stable asset IDs. Audio files live under Samples with project-relative paths. Two files with the same display name can be imported independently. The app keeps recent paths in per-user preferences outside the song. No source-library access or platform-specific bookmark is required after import.

Missing samples remain listed in Media with their region usage. Choose the file and **Relink** to copy a replacement into the project. Every region referring to that ID keeps its timing and processing. Export reports missing used media. An unused missing asset does not block export. Relinking leaves the previous physical file in place if it still exists.

Saves replace the document atomically. An edit that would overwrite an external change fails and leaves the file untouched. Reopen to load the changed document. Undo history belongs to the open song and resets when switching projects.

## AI access and rendering

Read `fframes-projects session get-project` first. For a write, pass the returned identity as `session --session-id TOKEN COMMAND`. Opening another song gives it a fresh session identity. An old request cannot edit the new song. During a mixer rebuild the endpoint may briefly be unavailable. Read back the result before retrying a write. See the [command inventory](AI_COMMANDS.md) and `session --help`.

```sh
fframes-projects migrate-metro "/path/to/Editable Arrangement" "/new/Metro Contact"
fframes-projects export "/new/Metro Contact" audio render -o mix.wav
```

Migration copies the standalone six-minute Metro Contact demo and leaves its arrangement, binary and source samples in place.

## Shared sample libraries

Use **+** in Libraries to register or rescan a folder. On macOS you can select a package directory or browse inside it to choose a sample subfolder. The scanner indexes supported audio files, including CAF, without modifying the package. Click a library or folder to browse its immediate children in List or Grid. Folder badges include audio in all descendant folders. A clock means queued, a spinner means working, a check means complete, and a warning indicates a failure. Hover over the folder row for analysis, metadata, pending and failure counts. MIDI-only folders keep the plain folder icon. Search includes descendants. Back and the breadcrumb path restore earlier folder positions. A file click auditions audio independently of the song. Import copies that file into Project Media.

Choose Song pool or the selected track’s pool. Folder checkboxes show full, partial, or no inclusion. Click an empty or partial checkbox to include the whole subtree. Click a full checkbox to exclude the subtree. The closest folder rule determines membership, including for files added later. Edits on an inherited track start from the song’s rules. Each effective change is undoable. The **…** menu contains pool replacement, clearing, track inheritance and the track’s Roll source.

The machine-local catalog stores registered roots, its index and approved rules. Separately registered nested roots own their descendants. Rescanning retains the previous index until successful. Drag a folder onto the window or choose Link Splice Download Folder to register it. Missing or unapproved pools never fall back to a broader pool. Project-owned audio remains playable offline.

## Roll

In Regions and Tracks, the track-header dice replaces the selected hits on that row. If none on that row are selected it rolls the entire track, even when another row has selected hits. Hover to see the target count. The adjacent menu offers explicit selection, whole-track and library actions. Packed lanes have no dice.

Roll chooses one alternative per distinct source from the effective track pool by default. In the track-header **… → Track Libraries** menu, open a registered library and its subfolders on macOS or Windows. Toggle **Entire library** or **Use this folder** to combine scopes, or choose **Use only this folder** to replace the track pool. Choose **Use Song Pool** to inherit. **Track → Track Sample Libraries…** opens the folder browser. In the track-header Roll Source submenu or Libraries → Selected track pool, choose **Each sample’s library folder** to draw a sibling for each distinct source. This uses the original registered directory for that asset, excludes subfolders, and requires no pool assignment. Missing provenance, offline folders, or no eligible alternative cancel the entire Roll. Switching back to **Assigned pool** resumes the saved assignment. Region properties and timing are preserved. Imports and changes are committed together. Undo restores all original region sources in one step and redo restores the same choices, even with the library offline. Imported assets remain project-owned. AI clients use `roll-regions TRACK --entire-track` or repeat `--region ID` for an explicit target and inspect the returned changes.

Roll prepares the new sample off the window thread. Roll, undo, and redo publish source changes to the open preview without restarting playback or resetting Cycle. A hit already playing finishes with its original sound. Subsequent hits and the next Cycle traversal use the replacement. Concurrent changes to the project during preparation cancel the pending edit.

**Media** shows or hides the upper-left pane. **Libraries** browses registered folders and **Project** shows song-owned samples with the existing + import button. The track inspector and track menu open Libraries in that same pane. Click Search to type a filter, and scroll within the pane to reach assignment actions. The arrangement remains available on either tab.

## Feature TODOs

- [ ] **Expose master limiter bypass for playback and export.** The Rust mixer already supports bypass via `AudioMixOptions::limiter = None`. The project already stores `master_gain_db`. Both preview and CLI export use that gain and enable the limiter by default. No new limiter DSP is needed.
  - When adding master controls, expose gain and limiter enabled state in the UI and live session. Let the AI read both and set either directly. Use the same undoable project edits for both interfaces and preserve the current sound when opening older songs.
  - Have export follow the project setting by default. Allow a per-export limiter bypass in the CLI and eventual export UI so stems can be rendered before limiting without changing playback or the saved mix.
  - Verify with a signal above the limiter ceiling that live bypass and export bypass take effect, and that an export override leaves the project setting untouched.

## Exploratory ideas

See [Audio ideas to revisit](AUDIO_IDEAS.md) for candidate libraries (Signalsmith Stretch, Signalsmith Plot and FluCoMa), sample analysis, similarity-aware Roll, mix comparisons, MIDI export and sampler possibilities.

## Library file metadata

Registration starts discovery, then one background worker reads every supported indexed file. The shared SQLite metadata cache is machine-local. Refresh checks file size and modification time, retries failed reads and retires removed paths after successful discovery. Cached metadata remains inspectable offline. Opening another song does not re-probe unchanged files. These reads do not import audio, change pool assignments or write song history.

- `audio_file_metadata` contains recognized authored tags, with Broadcast Wave fields grouped separately. ID3, M4A, RIFF INFO and other container tags depend on what is present and exposed by the reader. Missing fields are omitted. RIFF IKEY is treated as keywords. Embedded Apple metadata appears under `apple`. Recognized CAF loop properties and descriptors, and Apple tag groups with optional weights in CAF and WAV files, come directly from the audio file. Unknown chunks are ignored. No external vendor catalog is read.
- `audio_file_properties` contains container format, audio channel count, sample rate and duration when available.
- `audio_file_analysis` contains independently cached measurements of the decoded signal. Each owned file is automatically queued when a library is registered, refreshed or opened with an outdated cache. A dedicated worker analyzes one file at a time. See [every measured field and the FluCoMa toolkit inventory](FLUCOMA.md).

The browser and live search match filenames and recognized tag values. Use [the command inventory](AI_COMMANDS.md) for per-file lookup and scoped search coverage.

See [Inspect a library sound](LIBRARY_INSPECTION.md) for file, hit and range inspection, live requests and audition.

[Optional corpus tools](CORPUS_TOOLS.md) fit datasets and models on demand. The existing exact Similar, Contrast and Layer searches and random Roll retain their behavior.

## Agent prompt suggestions

When the message box is empty, **Write a song** loads the six-minute, 48-track continuity prompt. **Develop a groove** loads the same request with guidance for developing a supplied 16-bar idea. Both are editable drafts. Change the genre, length or track count before sending. Neither suggestion sends a request, changes Plan mode or switches the Agent preset. Clear the draft to see both suggestions again.

## Agent experiments

Choose **Agent → Preset** to apply a complete workflow. No preset forces a single composition call.

| Preset | How the Agent works |
| --- | --- |
| Auto (Optimized) | The Agent can combine high-level composition and individual edits. All optimizations are enabled. |
| Iterative (Optimized) | The Agent uses detailed editing tools with batching, automatic worker selection and enhanced metadata. High-level composition and its dependent options are inactive. |
| Iterative (Legacy) | The Agent uses detailed editing tools with individual requests, basic metadata and one mix analysis worker. Multi-track creation, region batch editing and on-demand analysis remain available. |

**Agent → Advanced Settings** allows individual changes. The checkmark reflects the effective workflow, including environment overrides. **Preset (Custom)** means no preset matches. Diagnostics do not affect the match and keep their values across preset changes.

Changes are global and saved immediately in `agent-settings.json` in the application preferences folder. A missing file starts in Auto (Optimized) with both diagnostics on. Existing saved selections are preserved. Disabled options remember their last values. A queued request retains the effective settings at Send, including after a restart. Implement inherits its plan's snapshot. Historical turns without a snapshot show `settings: null`.

Read `session get-agent-settings` for the effective `preset` and individual values. Use the document session ID for writes, for example `session --session-id TOKEN set-agent-settings batching true`. The menu shows configured values including environment overrides. The effective values apply dependencies as well.

| Key | Values and behavior |
| --- | --- |
| `preset` | `auto`, `iterative` or `legacy` in the order above. Scripts that previously used `iterative` for all optimizations off should use `legacy`. |
| `composition` | Expose compatible sound search and high-level arrangement in Edit. Plan can search and inspect the Edit catalog. |
| `patterns`, `variations` | Rhythmic Patterns repeats a sequence of timed hits within a range. Pattern Variations replaces hits on selected cycles. Regular blocks and ranges can repeat whole samples with both switches off. |
| `balance`, `mix_check` | Automatic initial gains and master measurement inside composition |
| `batching` | Multi-request calls including mixer edits, plus bulk track naming |
| `workers` | With batching enabled, choose `automatic`, `1`, `2`, `4` or `8` for batched mix analysis. Automatic uses up to four workers subject to resource limits. |
| `search_metadata`, `project_details`, `rhythm` | Independently include richer search results, richer project assets or compact rhythm details in both |
| `token_logging`, `tool_timing` | Record provider token totals and individual tool timings independently |

All switches accept `true` or `false`. Launch overrides `FFRAMES_AGENT_COMPOSITION` and `FFRAMES_AGENT_BATCHING` accept 0 or 1. `FFRAMES_MIX_ANALYSIS_WORKERS` accepts the worker choices above. Overrides lock the corresponding setting and leave saved values intact.

Inspect `session get-agent-chat` for turn settings, provider, model, reported effort and speed, elapsed time, tool count, activity and available token totals. Cached tokens are included in input. Uncached input is input minus cached when reported. Use `session get-agent-activity` for individual calls. Missing times indicate unavailable measurements.
