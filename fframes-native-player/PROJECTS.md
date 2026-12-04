# Portable song projects

Build the native player with `cargo build --release -p signal-lab --bin fframes-projects`. Launch `fframes-projects` to see New Project, Open Project and the ten most recently opened songs. Pass a project folder or its Project.json to open it directly. On macOS and Windows, **File → Project Chooser…** returns to the list. **File → Open Recent** opens a song directly. Opening another song reuses the project window and starts the new song paused.

## First song

1. Choose **New Project** and give the new folder a name. The song starts with one empty audio track, 120 BPM, 4/4 and 32 seconds.
2. Open **Media**, click the **+** beside Project Media and pick a sample. The project owns its copy. Select the file, select the destination track in Regions view, and locate the playhead.
3. On the sample detail page, choose **… → Place on Selected Track at Playhead**. Use **Track → Add Audio Track** for another track. Missing samples also show **Relink…** beside the file name. Placement extends the song if necessary. Undoing placement leaves the imported file available.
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

Register a folder under **Libraries → Register or Rescan Folder**. Registration indexes audio paths locally without copying the library into the song. Registering the same folder again refreshes the index. Choose **Libraries → Song Libraries** to manage the song defaults, or click the pool below a selected track's name in the inspector. **Add folder to pool** accepts a registered root or subfolder. Repeat it for multiple folders. **Clear pool** permits no candidates. **Inherit song pool** removes the track-specific assignment.

Type to filter by relative path and click a result to audition it. Use **Import into Project Media** to copy it into the song. **Browse folder** lets you browse one registered folder for this request independently of the saved pool. Click **Song pool** or **Selected track pool** to return to the saved scope. The live commands use the same resolver. An explicit scope on a search must also be passed on import if the result falls outside the default pool.

Projects store assignments and asset provenance as library IDs and relative paths. The machine-local catalog stores root paths, its index and local approvals. Missing or unapproved assignments never fall back to a broader pool. Project-owned audio remains playable when a library goes offline. Scans run in the background and retain the previous successful index. Drag a folder onto the window or choose Link Splice Download Folder to register it. A separately registered nested folder owns its descendants. In the browser expand folders with +, click a folder to browse, and choose Replace song pool or Replace track pool to replace that assignment. Clicking a sample auditions it independently of the transport. A text search uses file names and paths. Chat and audio analysis remain separate later steps.

## Roll

In Regions and Tracks, the track-header dice replaces the selected hits on that row. If none on that row are selected it rolls the entire track, even when another row has selected hits. Hover to see the target count. The adjacent menu offers explicit selection, whole-track and library actions. Packed lanes have no dice.

Roll chooses one alternative per distinct source from the effective track pool by default. In the track-header menu or Libraries → Selected track pool, choose **Original library folder** to draw a sibling for each distinct source. This uses the original registered directory for that asset, excludes subfolders, and requires no pool assignment. Missing provenance, offline folders, or no eligible alternative cancel the entire Roll. Switching back to **Assigned pool** resumes the saved assignment. Region properties and timing are preserved. Imports and changes are committed together. Undo restores all original region sources in one step and redo restores the same choices, even with the library offline. Imported assets remain project-owned. AI clients use `roll-regions TRACK --entire-track` or repeat `--region ID` for an explicit target and inspect the returned changes.

Roll prepares the new sample off the window thread. Roll, undo, and redo publish source changes to the open preview without restarting playback or resetting Cycle. A hit already playing finishes with its original sound. Subsequent hits and the next Cycle traversal use the replacement. Concurrent changes to the project during preparation cancel the pending edit.

**Media** shows or hides the upper-left pane. **Libraries** browses registered folders and **Project** shows song-owned samples with the existing + import button. The track inspector and track menu open Libraries in that same pane. Click Search to type a filter, and scroll within the pane to reach assignment actions. The arrangement remains available on either tab.
