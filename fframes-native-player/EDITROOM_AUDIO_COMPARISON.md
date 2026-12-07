# Editroom Audio commands worth bringing to fframes

Source audit of [Editroom Audio at b8197e1](https://github.com/josh-tt/editroom-audio/tree/b8197e1051b4b8e022c6b71f799bf1a6f5f1f69c), branch `audio-sample-arranger`. Compare with the [existing fframes AI command reference](AI_COMMANDS.md). Names in the inventory below are Editroom MCP tools. Proposed fframes names are examples, not available commands.

## Where the list comes from

[MCPTools.swift](https://github.com/josh-tt/editroom-audio/blob/b8197e1051b4b8e022c6b71f799bf1a6f5f1f69c/Editroom/MCP/MCPTools.swift) combines `definitions` and `moreDefinitions`. Together they declare 53 distinct tools, including video tools inherited by the audio project. [MCPServer.swift](https://github.com/josh-tt/editroom-audio/blob/b8197e1051b4b8e022c6b71f799bf1a6f5f1f69c/Editroom/MCP/MCPServer.swift) filters that registry for each requesting context before answering `tools/list`. A declaration alone does not guarantee a call is allowed.

The dedicated [beat proposal](https://github.com/josh-tt/editroom-audio/blob/b8197e1051b4b8e022c6b71f799bf1a6f5f1f69c/Editroom/Magic/BeatProposal.swift) exposes seven tools: `get_project`, `list_media`, `list_samples`, `search_library`, `get_audio_metadata`, `analyze_media`, and `propose_beat`. General drafts exclude auto-edit, export, and save. The call handler also checks draft state. Local Magic planners and UI gestures are separate from this MCP inventory.

## All declared tools

| Area | Editroom command names |
| --- | --- |
| Project and transport | `get_project`, `set_sequence`, `playback`, `history`, `save_project` |
| Libraries and project media | `list_media`, `list_libraries`, `search_library`, `get_audio_metadata`, `import_library_item`, `list_samples`, `import_sample`, `download_media` |
| Media inspection and recall | `analyze_media`, `get_transcript`, `look_at_media`, `note_media`, `get_frame`, `search_media` |
| Tracks and regions | `add_track`, `set_track`, `remove_empty_tracks`, `add_clip`, `move_clip`, `trim_clip`, `split_clip`, `duplicate_clip`, `delete_clips` |
| Sample arrangement and sound | `roll_media`, `propose_beat`, `set_audio`, `set_speed`, `set_speed_ramp`, `reverse_clip`, `detach_audio` |
| Markers and range | `set_marker`, `delete_markers`, `set_cycle`, `set_in_out` |
| Picture and finishing | `add_title`, `add_solid`, `set_solid_color`, `set_captions`, `set_grade`, `list_looks`, `set_transition`, `set_effects`, `set_transform`, `set_title_style`, `freeze_frame` |
| Generation and delivery | `auto_edit`, `export`, `export_status` |

## Recommended order for fframes

| Order | What to borrow | How it would work in fframes |
| --- | --- | --- |
| 1 | `list_media`, `add_clip`, `delete_clips`, then `add_track` | List loaded project sample keys and durations independently of selection. Place one or many regions by stable track ID and source key. Allocate IDs in the app and return them. Delete by explicit IDs. Make a batch one saved, undoable edit. This lets an AI write new music live using the samples Metro Contact already has. |
| 2 | `duplicate_clip`, then `trim_clip` and `split_clip` | Duplicate a selected phrase across tracks, preserving relative timing and per-region mix. Define trim and split against source offset and playback rate. Test that splitting a processed region preserves the intended sound across the cut, including fades and stateful effects. |
| 3 | `list_libraries`, `search_library`, `get_audio_metadata`, `import_library_item` | Separate project-loaded sources from a catalog of potential imports. Use library IDs and relative paths, track assignments, paged searches, and a single import path. Start with file metadata. Report detected tempo separately from embedded BPM. Editroom’s older audio-only list/import pair largely overlaps the newer pair. |
| 4 | `roll_media` and the library settings in `set_track` | Draw from the track assignment or project default, optionally from each source’s folder. Choose once per distinct original sample so repeated kicks stay consistent. Resolve every replacement before committing. Preserve placements, honor locks, return the source mapping, and make one undo entry. |
| 5 | `propose_beat`, then export conveniences | Audition a multi-track proposal and apply or discard it as one edit. Reuse the same batch placement code as live editing. Later consider aligned per-track WAV export and export progress. fframes already renders the full mix. |

**First acceptance case:** “Add four bars of hats on the selected track using this loaded sample.” The AI can discover the source, submit all hits together, hear them on the next playback pass, undo the whole phrase, then redo it. No library browser, AI provider integration, or offline stem rebuild is needed for that milestone.

**The implementation dependency is live playback of structural edits.** The current [fframes mixer](../fframes/src/audio_mix.rs) updates matching region IDs already in its track list. Adding a region to the saved arrangement alone will not register a new mixer entry. Deleting it from the document alone will not retire one. Implement insert/remove alongside the existing update path, including waveform refresh, undo/redo, and agreement with offline export.

## Semantics worth keeping distinct

- **Playback and navigation.** fframes already has `seek`, `navigate`, `set-playing`, section launches, and Cycle commands. Its dedicated state queries are useful on large songs. For “look inside Cycle,” extending `list-regions` with an interval filter would avoid reading every hit or introducing a second project snapshot.
- **Timing and overlap.** Editroom’s `add_clip.start_beat` means zero-based quarter notes. fframes already uses one-based bars and denominator beats, including in 6/8. Keep that public convention and exact seconds. Editroom’s video-style placement can overwrite intersecting clips. For a sample arranger, preserve overlapping hits unless replacement is explicitly requested.
- **Rate, gain, and DSP.** fframes already supports per-region rate, gain, pan, fades, ducking and ordered effects. Editroom’s speed edit changes clip length and can ripple later clips. That is a different operation. Track mixer gain would be a separate signal stage. A waveform view control or a gain adjustment to every region does not provide it.
- **Roll.** The [Editroom implementation](https://github.com/josh-tt/editroom-audio/blob/b8197e1051b4b8e022c6b71f799bf1a6f5f1f69c/Editroom/Model/EditorModel.swift#L1952) stages imports, rechecks access, selection and track state, and leaves the edit unapplied if any distinct source lacks an alternative. It resets source offset, shortens a region if necessary, and clamps fades. For fframes, preserve the region’s timing and processing by default and skip incompatible candidates. Make any “fit to new sample” operation explicit.
- **Markers and delivery.** Editroom’s point markers, fframes song sections, video scenes and Cycle ranges have different meanings. Existing section-boundary and Cycle commands cover much of the navigation use case. AAF, video grading, caption tools, and downloading media are outside the initial music-authoring work.
- **AI connection.** A future MCP adapter can publish the existing fframes session operations and dispatch to the same handlers. The structural editing and library work can ship through the current CLI first.
