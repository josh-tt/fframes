# fframes AI command reference

Start here before adding a command. Search by task as well as by name. For example, **swap a sample** uses `set-region-property`, **play/pause** uses `set-playing`, and **seek to a section** uses `seek --section`. Check the executable’s help to see what the installed build supports.

## Which interface should I use?

| Task | Entry point | What it controls |
| --- | --- | --- |
| Create a Rust video project | [`cargo fframes new`](../cargo-fframes/src/main.rs) | Project scaffolding. `just new` wraps it in this checkout. |
| Author or change a composition | [fframes-video skill](../skills/fframes-video/SKILL.md) and [Rust API guide](../skills/fframes-video/references/api.md) | An external coding agent edits project code or data, runs the CLI, then inspects outputs. Installing the skill supplies instructions. It neither starts a model nor connects to a running window. |
| Render, measure, or inspect a saved project | [Standard project CLI](../fframes/src/renderer/cli.rs) | Runs the project executable. Results describe the composition loaded by that process. |
| Control the open native arrange window | `<project executable> session …` | Reads and changes the running preview, including unsaved session state such as selection, Cycle, and pending launches. |
| Embed native playback in Rust | [Native player](src/lib.rs) and [player options](src/options.rs) | `play` opens the player. Hosts opt into the session server and expose a client separately. |
| Render in the web editor | [WASM editor bridge](../fframes-editor-controller/src/impl_wasm_bridge_macro.rs) | Browser-side frame rendering, metadata and media ingestion. This bridge does not address the native preview session. |
| Build, test, or benchmark the workspace | [justfile](../justfile) | Developer tasks. Run `just --list` for the installed recipes. |

The portable projects app and the standalone Metro Contact preview both register the live CLI. See [Portable projects](PROJECTS.md) for document session binding. The shared player implements the commands, so another host can opt in. Upstream fframes supplies the render/inspection CLI and native preview. The live command protocol described below is part of this fork. A shell-capable agent can use the live session commands directly. The in-app Agent uses a separate MCP catalog. See the [Plan and Edit access audit](AGENT_TOOL_AUDIT.md) for the mapping and proposed gaps. Its [TOML source](AGENT_TOOL_AUDIT.toml) defines the domains and the calls checked against the advertised Plan and Edit schemas.

Plan and Edit can read project media usage, prior edit results, native inspector values and current window observations. Window observations carry a capture timestamp. Use `get_song` and `get_region_properties` for the turn’s draft values. For a library candidate, pass its exact library ID and relative path from search to `get_library_sample_metadata` or `get_library_sample_analysis` with the same track scope. These reads leave the sample in the library and preserve the assignment and selection.

For a placed sound, use its exact ID from `list_project_assets` with `get_project_asset_analysis` or `get_project_asset_metadata` in either chat mode. For library imports both resolve the indexed origin, including staged imports. For an applied render, analysis measures the project WAV in the background after Apply commits. Check `audio_file_analysis_status` before reading measurements. A staged chat render reports `pending_commit`. Reopening reuses the local cache or schedules missing measurements. Renders do not register libraries or enter Roll pools. Analysis defaults to the whole-file summary. Pass a zero-based `slice` for one hit. Metadata returns authored tags and file properties. Metadata still requires an indexed origin. Unknown IDs cannot supply either record. Neither tool analyzes project audio on demand.

### Standard project CLI inventory

| Commands | Use |
| --- | --- |
| `render` | Encode the composition or a range. This is the default command. |
| `frame`, `strip`, `onion`, `svg` | Inspect individual frames, a contact sheet, blended motion, or the generated SVG. |
| `timeline`, `inspect` | Read project timing, scenes and audio, or check frames for rendering problems. To read the live playhead or selection, use the session queries below. |
| `audio render`, `audio analyze`, `audio at` | Write a WAV, measure the mix, or find which sources play at specified times. |
| `preview` | Open a native player when the project registers a preview backend. Use the existing preview for live queries. |

Use `<executable> <command> --help` for flags, ranges and output formats. Projects can have their own CLI extensions.

## Connecting to a running preview

Metro Contact resolves the project directory **from the executable’s location**. Point the client at the executable installed beside the intended arrangement. These commands only read information.

```sh
preview="$HOME/Music/Metro Contact - 120 BPM/Editable Arrangement/Metro Contact Preview"
"$preview" session --help
"$preview" session get-session-state
"$preview" session get-visible-arrangement
"$preview" session seek --help
```

The [host](../examples/signal-lab/examples/metro_contact_regions.rs) registers the same [SessionCommand](src/session.rs) enum that the server accepts. The client discovers a locked live endpoint in the project directory, authenticates with its temporary token over loopback TCP, and sends one newline-terminated JSON request. The server dispatches it to the preview window thread. Rust clients can call `session::request(dir, pid, command)`. Prefer that or the CLI over reading endpoint files. Keep credentials out of logs.

- With multiple live windows for one project, pass `session --pid PID COMMAND`. Stale unlocked endpoints are ignored. Help works without a running preview.
- Successful CLI calls print JSON. Failures return a nonzero exit code. Most setters return refreshed session state. Queries, scrolling, and track-state writes have more specific replies. Inspect those replies before issuing a dependent command.
- The six read commands below work during an edit. Most writes can return `busy` while the user is typing or dragging. Inspect `get-interaction` and wait for the gesture to finish. A transport timeout leaves the outcome uncertain. Read back before retrying relative gain, moves, or history operations.
- Region, track, and section edits go through the [live handlers](src/app/session_controls.rs) and host save path. Metro Contact checks for external file changes and saves atomically. Use the live API when editing an open project. The per-preview selected-regions JSON file is a selection snapshot, not a command inbox.
- Navigation, selection, Cycle, and view changes are session state. Region edits, track flags, metadata edits, and musical grid edits have preview-local undo history. A changed `set-tempo`, `set-meter`, or combined `set-grid` creates one undo entry.

## Live session command inventory

The table below lists the live commands exposed by Metro Contact. Each row is a command following `session`. Uppercase words are arguments. Boolean setters take `true` or `false`. Use stable IDs from readback for edits. Row numbers depend on the current view.

The Agent uses a private clipboard for the current turn. `select_regions_in_cycle` stages a visible cross-track selection using the captured marks. `copy_cycle_range` clips to those marks. `copy_selected_regions` copies whole placements from that selection or explicit region IDs. `copy_time_range` accepts either `first_bar` and `last_bar_inclusive` (one-based), or `start_seconds` and `end_seconds` (exclusive end). `paste_time_range` takes either `destination_bar` or `destination_seconds`. Both use the same capture and placement code as Arrange. Existing destination material stays in place. Paste rejects missing or locked destination tracks and includes trailing silence when extending the song. The Agent leaves the Arrange clipboard, playhead and Cycle alone. Copy creates no undo entry. The completed editing turn creates one.

### Read the session

| Invocation | Result |
| --- | --- |
| `copy-cycle-range` | Capture regions intersecting the marked Cycle across tracks in the project clipboard, even when Cycle is disabled. Read `get-session-state.time_range_clipboard` for bounds and count. |
| `select-all-regions` | Select the whole song across tracks regardless of Cycle. Edit chat uses `select_all_regions`. Read `selected_region_ids` with `get-session-state`. |
| `select-regions-in-cycle` | Select whole regions that overlap the marked interval across all tracks, even with Cycle disabled. Read `selected_region_ids`. |
| `copy-selected-regions` | Copy whole selected regions, preserving gaps. Paste aligns the earliest start to the destination. |
| `delete-selected-regions` | Delete the selected placements. Agent Edit exposes `delete_selected_regions` with optional explicit region IDs. Project samples stay available. |
| `duplicate-selected-regions` | Repeat the selected group immediately after its end. Returns selection through session readback. Agent Edit exposes `duplicate_selected_regions`. |
| `paste-at-playhead` | Paste the project clipboard at the current transport position as editable regions. Each paste is one undo step. |
| `get-agent-settings` | Read the active preset, saved, configured and effective global Agent settings, disabled keys and environment overrides. |
| `set-agent-settings KEY VALUE` | Persist an Agent option or apply `preset auto`, `preset iterative` (optimized) or `preset legacy` (unoptimized). See [Agent experiments](PROJECTS.md#agent-experiments). |
| `set-agent-composer [--provider NAME] [--model MODEL] [--effort LEVEL] [--speed TIER] [--plan BOOL]` | Save project composer controls without sending. Use `default` for effort and `standard` for speed to clear overrides. Changes to provider or model clear both unless explicitly supplied. |
| `search-agent-library-folders [QUERY]` | Sidebar reference picker. Lists registered roots, searches leaf names and pack-relative paths, or browses children with a trailing slash. No pool changes. |
| `search-regions-by-sample-name QUERY [--asset-id ID] [--offset N]` | Group placed regions by sample name, or page through the placements for one asset. |
| `get-agent-activity [--turn-id ID] [--tool NAME] [--category CATEGORY] [--sample TEXT] [--group INDEX] [--details] [--offset N]` | Timing reports turn-wide elapsed_ms, tools_ms, after_last_ms and optional provider_api_ms. start_ms is relative to turn start. gap_ms measures time outside tools before each call, summed within a group, and includes startup for the first call. Read ten consecutive tool groups or ten detail rows from the latest matching prior turn. Use the returned group index for a group’s rows. Categories are search, inspection, import, placement, read and other. |
| `list-agent-turn-regions TURN` | Read changed region IDs, recorded change groups, availability and current track, sample and exact start. Use `reveal-region ID --locate` to select and navigate. Older turns use Changed. A standalone chat request such as “show me the six changed regions” displays the most recent edit’s list expanded when the count matches. The reply stores its source turn ID in `region_list_from`. |
| `agent-media-citation TURN TOKEN ACTION` | Resolve a saved tool citation by identity. Actions are details, audition, library and project (Used in). Details is read-only. |
| `get-agent-chat` | Read available `models` with efforts and speeds, the saved composer, requested selections per turn and the current project's transcript, turn timing (started_at_ms is Unix milliseconds, elapsed_ms is the final duration excluding queue time), effective settings (null for legacy turns), provider, model, reported reasoning effort and speed, tool_count, optional per-turn token_usage from Codex and Claude (input_tokens includes cache reads and writes, uncached_input_tokens includes cache writes, cache_creation_input_tokens identifies Claude writes, cached_input_tokens counts reads, output_tokens and optional reasoning_output_tokens), provider_api_ms when reported by Claude, pending messages, captured references, and undoable agent turn ID. |
| `send-agent-message TEXT [--provider NAME] [--model MODEL] [--effort LEVEL] [--speed TIER] [--plan]` | Send now or queue with explicit controls (defaults to Codex with no model overrides). Use a model ID from `get-agent-chat` for supported speed tiers (`fast`, `ultrafast`). Plan can call only read tools. Its turn context includes the live Edit tool schemas so it can flag unsupported steps before Implement. |
| `edit-queued-agent-message ID TEXT` | Update a pending message and resolve newly added references. |
| `remove-queued-agent-message ID` | Remove a pending message. |
| `stop-agent-turn` | Discard the active draft and pause any waiting messages. |
| `resume-agent-queue` | Resume waiting messages in order after Stop, failure, or reopening the project. Successful edits continue the queue automatically, including when applying a render reloads the arrangement. Resume does not retry a failed turn. |
| `implement-agent-plan ID` | Start an editing turn using the plan and its captured targets. |
| `undo-agent-turn ID` | Undo only if this turn owns the top native undo entry. |
| `get-session-state` | Transport, pending launch, Cycle, music and grid, views and layout, track IDs and flags, selection, sections, scenes, history availability, focus and last edit error. |
| `get-track-string-info TRACK` | Read the track number, track name, most recently started region at the playhead, source sample name and overlapping region count. In gaps, active region fields are null and `display_sample_name` holds the last region’s sample. The selected-or-hovered label is available at `get-session-state.mix_visualizer.displayed_string`. The actual pointer hover is available at `get-session-state.mix_visualizer.hovered_string`. |
| `get-visible-arrangement` | Visible time span, rows and inspector contents. Collapsed or scrolled-out web inspector fields have no visible hit targets. Landscape arrangement-track rows include the displayed `track_number` and responsive `header_label`. Commands still use the stable track ID. |
| `get-interaction` | Pending gesture or field edit. The Advanced tag filters editor reports field `roll-tags`, the track ID and the current draft text. Returns null when idle. |
| `list-project-media` | Includes the current `query` and filtered `matching_keys`. Loaded project sample keys plus missing references, duration, sample rate, track IDs, names and region counts. Includes unused samples, inspected sample, expanded tracks, visible browser rows in display order with both timing labels, start_musical and duration_beats when a grid exists, selected region IDs, audition and locate state. |
| `browse-project-media next_or_previous` | Focus Project Media and highlight the adjacent matching sample in catalog order. Honors Auto-preview, reveals the item, and preserves the current browser page. Read keyboard_focus and highlighted_key with list-project-media. |
| `set-project-media [--query TEXT] [--open BOOL] [--layout list_or_grid] [--scroll PX]` | Filter by sample key or track name, set browser visibility, list/grid layout and vertical offset. Pass an empty query to clear. |
| `inspect-project-media [KEY]` | Open Used in for a sample, or go back when KEY is omitted. |
| `audition-project-media [KEY]` | Play the unprocessed source once independently of transport, or stop when KEY is omitted. |
| `set-media-auto-preview BOOL` | Audition when opening sample details. Defaults off. |
| `set-media-track-expanded TRACK_ID BOOL` | Expand or collapse placements on a track in Used in. |
| `set-media-locate-region BOOL` | Set whether clicking a placement in Used in moves the playhead. Defaults off. |
| `reveal-region ID [--selection MODE] [--audition] [--locate]` | Select and reveal a placement. Modes are replace, toggle, range and add-range. Range follows expanded Used in rows from selection_anchor_region_id. Optionally audition its processed audio in isolation and/or seek to its exact start preserving play/pause. |
| `list-regions [--track-id ID] [--sample-key KEY]` | Region IDs, owning track IDs, source keys, start and duration. |
| `get-region-properties` | Full selected regions and the current inspector rows with indices, labels, displayed values and actionability. |
| `list-lanes [--lane N] [--at SECONDS] [--start SECONDS] [--end SECONDS]` | Packed display lanes and contributing clips. Use a point or a half-open interval. Display-only clips can have null region IDs. |

### Transport, launching and Cycle

| Invocation | Action |
| --- | --- |
| `play-from-cycle-start` | Start or restart playback at the marked Cycle start, even when Cycle is disabled. Requires marks. |
| `set-playing BOOL` | Explicit play or pause. Repeating the current state is a no-op. |
| `seek [SECONDS] [--bar N --beat N] [--section ID] [--cycle-start]` | Supply exactly one destination. Immediate seek preserves play/pause and Cycle marks. Clicking an explicit bar or clock time in an Agent reply uses this operation. A bar range seeks to its first bar. Bars and denominator beats start at 1. |
| `navigate ACTION` | Relative navigation. Actions are previous_frame, next_frame, back_second, forward_second, previous, next, previous_scene, next_scene, home, end. Frame stepping pauses. |
| `launch-section ID` | Launch a song section during playback, or locate immediately while paused. Leaves Cycle untouched. |
| `set-section-launch-quantization MODE` | immediate, beat, or bar. Independent of edit snapping. |
| `cancel-section-launch` | Clear the pending launch. |
| `set-cycle-range START END [--enabled BOOL]` | Mark exact seconds with exclusive Out. Optionally set the toggle in the same call. |
| `set-cycle-bars FIRST LAST` | Mark complete bars, including both numbered bars. |
| `set-cycle-section ID_OR_NAME` | Mark a song section and locate to its start. Falls back to scene lookup when there are no song sections. |
| `set-cycle-scene NAME` | Mark a video scene and locate to its start. |
| `set-cycle-to-selection` | Mark the outer edges of selected regions, including selections across tracks. |
| `mark-in` | Place Cycle In at the current playhead using the effective edit snap. |
| `mark-out` | Place Cycle Out using the same snap. |
| `move-cycle SECONDS [--snap]` | Move the range to a new start, preserving its length. |
| `resize-cycle EDGE SECONDS [--snap]` | Move the in or out edge. |
| `set-cycle-enabled BOOL` | Turn Cycle on or off. Enabling an unmarked Cycle marks the whole song. Turning it off keeps the range. |
| `clear-cycle` | Remove the marks and disable Cycle. |

### Arrangement edits and history

| Invocation | Action |
| --- | --- |
| `select-track-regions TRACK` | Select a track and replace the region selection with all its regions that overlap the enabled Cycle, or all its regions when Cycle is off. Also used for string selection. Opens Regions when needed to reveal the track. |
| `select-regions [IDS…]` | Replace the region selection. No IDs clears it. |
| `move-regions ANCHOR SECONDS [--track-shift N] [--snap] [--copy]` | Move the selected group relative to its selected anchor. Use `--copy` (Agent Edit `copy: true`) to duplicate the selected group. Track shift is a signed row offset. Locked tracks are protected. |
| `set-region-property INDEX LABEL [VALUE]` | Apply the matching actionable inspector row to the selection. Read the current index and label together. See the property inventory below. |
| `set-region-gain DB` | Set the same absolute gain on all selected regions. |
| `adjust-region-gain --db DELTA` | Apply a relative dB change to each selected region in one undo step. |
| `set-region-mute BOOL` | Mute or unmute all selected regions in one undo step. Read mix.muted with get-region-properties. Track mute and solo are independent. |
| `set-region-reverse BOOL` | Set the playback direction of every selected region. Read mix.reverse with get-region-properties. |
| `set-region-voice BOOL` | Set the selected regions’ voice flags. |
| `set-region-ducking BOOL` | Enable or disable ducking on the selection. |
| `set-region-fade-curve CURVE` | Set linear, equal_power, s_curve, or exponential. |
| `set-track-mix [--track-id ID] [--gain-db DB] [--pan VALUE]` | Set track level or balance. Read tracks[].state in get-session-state. |
| `set-master-level DB` | Set master gain before limiting. Read master_gain_db in get-session-state. |
| `set-track-state [--track-id ID or --track-ids ID,ID or --selected] [--muted BOOL] [--solo BOOL] [--locked BOOL]` | Apply one or more flags together. Omit the target to use the active track. Use --selected for all highlighted headers. Drag vertically from M, S or lock to set the same flag across rows in one undo. Edit chat accepts track_id or track_ids. |
| `create-arrangement-section NAME [--start-bar BAR] [--start-seconds SECONDS]` | Create a named musical section at exactly one of the two positions. Returns its stable ID. Also available in chat as `create_arrangement_section`. |
| `select-tracks ID…` | Select headers independently of regions. First ID is active. Read `selected_track_ids` and `active_track_id` in session state. Edit uses `select_tracks` with `track_ids`. |
| `delete-selected-tracks [--confirm-regions N]` | Delete the selected unlocked tracks. For populated tracks, first confirm the exact total with the user. Edit uses `delete_tracks` with explicit `track_ids` and `confirm_regions` for populated tracks. Plan reads the tracks with `get_song`. |
| `move-selected-tracks up/down` | Move the selection one row, preserving gaps. Edit uses `move_tracks` with explicit `track_ids` and `direction`. |
| `move-track ID POSITION` | Move the track to its final one-based position. Also available in Edit chat as `move_track`. |
| `rename-track ID NAME` | Rename an arrangement track. Also available in chat as `rename_track`. |
| `rename-section ID NAME` | Rename a song section. |
| `move-section-boundary ID SECONDS` | Move the boundary at the start of that song section. The neighboring section shares the boundary. |
| `set-tempo BPM` | Set tempo independently of the time signature. |
| `set-meter NUMERATOR DENOMINATOR` | Set the time signature independently of tempo. |
| `set-grid BPM NUMERATOR DENOMINATOR [--extend]` | Move Beats anchors and refit following regions. Explicitly allow extension to preserve overhanging tails with --extend. |
| `set-timeline SETTING VALUE [--section-id ID]` | Change default_anchor, end_anchor or section_anchor (beats/time), or auto_match (on/off). Read timeline in get-session-state. |
| `undo` | Undo the last available arrangement history entry. |
| `redo` | Reapply an undone entry. |

### View, selection and grid display

| Invocation | Action |
| --- | --- |
| `set-view VIEW` | regions, tracks, stems, or lanes. Check available_views first. |
| `select-row ROW` | Select a one-based header in the current view. A packed lane may contain multiple tracks. |
| `inspect-section ID` | Select a song section for inspection and open its inspector without moving playback. |
| `set-marker-source SOURCE` | Show sections or scenes in the marker row when available. |
| `set-ruler RULER` | time or bars_beats. Changes the display. |
| `set-snap DIVISION` | Off, Adaptive, Bar, Beat, 1/8, 1/16, 1/32, or "1/8 Triplet". Session state reports the selected and effective divisions. |
| `set-snap-playhead BOOL` | Use the current Snap grid for ruler clicks, scrubbing, and empty Arrange clicks. Defaults off. Read `get-session-state.snap_playhead`. Exact seeks are unaffected. |
| `zoom ACTION` | `wider-regions` / `narrower-regions` change horizontal time magnification. `taller-rows` / `shorter-rows` change row height. Also accepts `earlier`, `later`, and `reset`. All are view-only. |
| `set-viewport START SPAN LANE` | Restore normalized horizontal start and span and logical row height. Manual positioning disengages Follow. |
| `set-scroll [--first-row N] [--inspector PX]` | Position the arrange list or scroll the open inspector independently. |
| `set-follow BOOL` | Follow the playhead. |
| `set-expand BOOL` | Expand the selected row’s display height. |
| `set-mix-visualizer BOOL [--style STYLE]` | Songs open with Strings. Switch the top picture between the overview and the live song mix. Read `get-session-state.mix_visualizer` for enabled, low/mid/high levels (0–1), track peaks keyed by track ID in Strings, and GPU status. |
| `set-harmonic-view BOOL [--height PIXELS]` | Show or hide the harmonic roll. Read harmonic_view in session state. |
| `set-arrange-overview-visible BOOL` | Show or hide the Arrange filmstrip. Read `arrange_overview_visible` in session state. |
| `set-arrange-overview-style STYLE` | Select `video-frames` or `strings` (song default), including while hidden. Read `arrange_overview_style` in session state. Each entry in `arrange_overview_frame_sizes` gives the cached width and height in pixels, or null while that frame is unavailable. |
| `set-normalize-display BOOL` | Normalize waveform drawing across views. Audio gain is unchanged. |
| `set-agent-pane BOOL` | Open or close the empty Agent sidebar. Read `get-session-state.agent_pane_open`. |
| `set-track-headers BOOL` | Show or hide the left Arrange track headers. Read `get-session-state.track_headers_visible`. |
| `set-inspector BOOL` | Show or hide the inspector. |
| `set-layout [--library-width PX] [--header-width PX] [--inspector-width PX] [--picture-fraction N]` | Set panel sizes in logical pixels and picture height as a fraction from 0 to 1. In split view, the most recently set picture fraction or lower editor height takes priority when space is limited. Library width (minimum 176) is remembered per machine. Edit can use `set_library_width`. Read requested and visible widths and the resulting `visible_picture_height` in logical pixels in `get-session-state.layout`. |
| `set-fullscreen BOOL` | Enter or leave fullscreen. |
| `set-focus-view BOOL` | Switch between the picture-focused view and the studio. |
| `set-controls-visible BOOL` | Enable or disable the controls dock. |

### Portable project commands

| Command | Result |
| --- | --- |
| `get-project` | Current document, asset IDs, session identity, File menu and recent projects. |
| `new-project FOLDER` | Create a song in a new folder and open it. |
| `open-project PATH` | Switch to a document or its containing folder. |
| `clean-up-project [--confirm REVIEW]` | Live session only. Review eligible unused Roll copies and bytes, then supply the returned review token with the session ID to remove exactly that set from Project Media in one undo step. Files still removed on normal close go to system Trash where supported. Agent drafts have no file cleanup permission. |
| `save-project-as FOLDER` | Copy the active song and its assets into a new independent project. |
| `remove-recent-project ID` | Forget a recent entry without deleting the project. |
| `locate-recent-project ID PATH` | Open a moved document after verifying its identity. |
| `import-audio PATH [--as-wav]` | Copy an audio file into Project Media and show its details. Optionally convert it to a 32-bit float WAV at its decoded rate. |
| `relink-asset ASSET_ID PATH` | Replace the asset file while retaining all region references. |
| `add-audio-track [NAME]` | Create and select one empty audio track. |
| `add-audio-tracks COUNT` | Append empty audio tracks together, select the first, and return `created_track_ids`. One undo step. The sidebar tool `add_audio_tracks` accepts a count and an optional name for a single track. |
| `place-region ASSET_ID TRACK_ID SECONDS [--anchor beats|time]` | Create and select a region at an exact position. |
| `set-file-menu BOOL` | Open or close the project chooser. |

### Sample libraries

| Command | Result |
| --- | --- |
| `get-track-roll-source TRACK` | Read the persisted source, all Roll filters, semantic strength and description for this track. |
| `set-track-roll-state --track A [--track B] CHANGE` | Apply one change to one or more tracks in one undo step. Edit uses `set_track_roll_state` with `track_ids` and a `change` object. Use `{"action":"only","folder":{"library":"pack","path":"Drums"}}`, `{"action":"folder","folder":{"library":"pack","path":"Kicks"},"included":true}` or `{"action":"inherit"}` to configure the assigned pool and activate it. Switch source without changing assignments with `{"action":"source","source":"original-library-folder"}` or use `assigned-pool`. Use `{"action":"reset-filters"}` to clear restrictions while retaining source, pools, semantic strength and description. Use `{"action":"auto-tags","choice":"same-type"}` with off, same-type, same-subtype or a menu tag ID to replace automatic rules only. Toggle a filter with `{"action":"filter","filter":"rhythm","enabled":true}`. Filters include semantic, rhythm, character, filename, track-name, family, folder-name and tags. Use `{"action":"filter","filter":"track-name","enabled":true}` to match each track’s current name against sample names, parent folders and existing whole-file tags within its roll source. Read `filters["track-name"]` on each track. Generic names like Audio 1 need renaming first. Read each track with `get-track-roll-source` and `get-library-pool`. |
| `roll-tracks TRACK TRACK… [--skip-affected]` | Roll every region on the supplied tracks in one undo step using each track’s own pool and filters. By default empty tracks are ignored and a blocked populated track cancels the batch. With explicit permission, use `--skip-affected` (Edit tool `roll_tracks` with `track_ids` and `skip_affected: true`) to apply eligible tracks together. Report each `skipped` entry’s name and reason. No changes means no undo step. Use `set_track_roll_state` to change future settings. |
| `roll-regions TRACK [--entire-track] [--region ID]` | Specify exactly one target mode. Repeat region for an explicit set on the same track. Returns old/new asset IDs per region, `roll_source`, and `pool_origin` (`song` or `track` for an assigned pool, null for the original library folder). Undo and redo replay exact placements. |
| `set-roll-menu [TRACK]` | Request the specified track’s header menu in Regions or Tracks. On macOS and Windows the native popup takes pointer and keyboard input until dismissed. Track Libraries prioritizes the song pool. Browse All under Installed Libraries lets a track use other folders without changing the song pool. Use the direct Roll, Roll source and library commands for unattended actions. |
| `get-library-browser` | Read pausable_libraries (library IDs with actionable work), location, breadcrumbs, layout, search, result `kind`, scroll, selected row, folder progress (metadata and analysis each report active, failed and an example error when available; semantic/CLAP, harmonic and derived stages report ready, total, failed, awaiting_hits, paused, active_source, hits_done and hits_total), folder memberships, target pool, its numbered `track_target_label`, and the pool menu. Null when closed. |
| `navigate-library-folder [FOLDER]` | Open a registered folder by library ID and relative path. Omit the folder to return to the roots. |
| `set-library-layout LAYOUT` | Choose list or grid. |
| `set-library-pool-menu BOOL` | Request the pool actions menu. On macOS and Windows it is a native popup. Use the direct assignment, Roll source, and corpus commands for unattended changes. |
| `set-pool-folder-included FOLDER BOOL [--track ID]` | Include or exclude the whole subtree in one undo step. Repeating the effective value is a no-op. An inherited track starts from its song rules. Other approved folders may be offline. |
| `audition-library-sample [LIBRARY/PATH] [--slice INDEX] [--track ID] [--scope SPEC]` | Play an eligible file without importing or seeking, or stop when omitted. |
| `request-library-action ACTION [--library ID] [--source SOURCE]` | Edit chat can request Register, Locate, Remove, or Metadata on this computer. Register and Locate open folder pickers. Remove asks for confirmation. Metadata accepts `csv` or a detected catalog and shows the review before attaching. No filesystem path is accepted from chat. |
| `register-library PATH` | Start a background scan. Poll list-libraries.scans for completion. |
| `list-libraries` | Registered roots, discovery status, availability and counts of ready, pending and failed metadata reads. |
| `detect-metadata-sources LIBRARY` | List detected catalogs with an indexed path match. |
| `preview-metadata-source LIBRARY SOURCE [--csv FILE] [--column HEADER]` | Preview additional metadata and receive a snapshot ID. |
| `attach-metadata-source LIBRARY PREVIEW_ID` | Attach that reviewed snapshot to this library on this computer. |
| `relocate-library LIBRARY_ID NEW_FOLDER` | Reconnect a moved root while retaining library and pool references. |
| `remove-library LIBRARY_ID` | Forget a local registration without changing project files. |
| `refresh-library LIBRARY_ID` | Edit chat and the footer queue the same registered-library rescan. Libraries → Refresh All Libraries queues every registered root. Discovery runs one at a time, skipping held requests until resumed. Check completion with `list_libraries`. Refresh leaves project assignments and approvals unchanged. Keeps the previous index until discovery succeeds, then refreshes new or changed files and retries failures. |
| `get-library-sample-metadata LIBRARY_ID PATH` | Read cached embedded tags, Broadcast Wave fields and grouped Apple file metadata, container properties, per-file read status and errors, including while offline. PATH is relative to the registered root. |
| `set-corpus-browser true/false` | Open or leave optional corpus tools in Libraries. Read location and results with get-library-browser. |
| `show-audio-processing-result JOB` | Open this retained preview in Sample Editor without starting audio, applying it, or moving the playhead. |
| `set-audio-processing-browser BOOL [--input JSON] [--other JSON]` | Open Sample Editor with a library, project asset or region input, or return to the source browser. Read the active tab and retained sample_editor input through get-project. |
| `list-audio-plugins [QUERY]` | Discover installed plug-ins in standard AU and VST3 folders plus Pedalboard’s built-in Reverb. |
| `inspect-audio-plugin PLUGIN` | Read plug-in identity, the exact plugin_key accepted by Render, type, latency and normalized parameter keys. |
| `remove-sample-plugin SLOT` | Remove a plug-in from the Sample Editor. Read `sample_plugin_chain` in `get-session-state` for slot numbers and names. Slots start at 1. Returns the remaining preview draft. |
| `set-plugin-automation POINTS [--stage N]` | Replace the points for one stage of the open plug-in draft. Read the result in get-library-browser. |
| `set-plugin-interpolation PARAMETER MODE [--stage N] [--asset ID]` | Set step, linear or smooth on a Sample Editor draft lane. Stage 0 is the source, 1 the first effect. Supply an asset to open its recipe. Read plugin_automation_lanes with get-session-state. |
| `get-plugin-clip ASSET` | Read the editable recipe and patch reference by project asset ID. Agent Edit can also read assets staged by Apply in the same turn. |
| `render-audio-plugin JSON` | Optional `effects` lists downstream effect stages in signal order (including `builtin/Reverb`). Keep stage IDs on revision. Optional `render_name` labels the take in Project Media and Arrange. Render or revise a temporary plug-in take. Only Apply changes the project. |
| `run-audio-processing JSON` | Start an offline [audio processing job](AUDIO_PROCESSING.md). Returns a job ID. |
| `get-audio-processing [ID]` | Read progress or a retained result by its original job ID, including output indices and source bounds. |
| `cancel-audio-processing ID` | Cancel the pending job and discard its temporary outputs. |
| `audition-audio-processing ID [OUTPUT]` | Audition one temporary output. Omit OUTPUT to stop. |
| `apply-audio-processing ID JSON` | Explicitly import, place, replace or create groove regions. Arrangement writes check locks and create one undo step. |
| `run-corpus-operation JSON` | Submit a typed dataset or model job. See [Corpus tools](CORPUS_TOOLS.md) for requests, units and outputs. |
| `get-corpus-job [ID]` | Read the latest job, including results or errors. An explicitly different ID fails. |
| `cancel-corpus-job ID` | Request cooperative cancellation of the current job. |
| `get-library-analysis-capabilities` | Discover supported and reserved measurements, output scopes and algorithm conventions. |
| `set-library-inspection [SOURCE] [--region ID] [--slice N] [--slice-set JSON]` | Open the source, region or named detector hit. No arguments closes it. Read through get-library-browser. |
| `set-library-inspection-detail [REQUEST_JSON]` | Request a curve page, range measurement or alternate slice set for the inspected file. No argument cancels. |
| `audition-library-inspection BOOL` | Play the exact inspected interval or stop independent audition. |
| `analyze-energy-map [REQUEST]` | Start a paged energy job, or read status, show or cancel. |
| `set-energy-map-view BOOL [--scope SCOPE] [--mode MODE] [--height PIXELS] [--refresh]` | Configure the Arrange lane. Read energy_map_view in session state. |
| `analyze-mix [REQUEST]` | Measure the live mix. Optional JSON scope, or status, show and cancel. |
| `analyze-harmony REQUEST` | Analyze a JSON source, asset_id, regions or current selection. Poll with status or a JSON op status including notes, offset and limit. Cancel with cancel. |
| `analyze-roll-source ASSET_ID FILTER` | Explicitly analyze one project reference locally for `character` or `semantic`. Pass the session ID and poll get-roll-analysis. Edit tool `analyze_roll_source` waits for completion. |
| `get-roll-analysis` | Latest targeted analysis in this project session, idle, running, ready or failed. Available in both Agent modes as `get_roll_analysis`. |
| `analyze-rhythm-grid REQUEST` | Measure a library source, project asset or region using a JSON request, or status, show and cancel. |
| `get-library-sample-analysis LIBRARY_ID PATH [--slice INDEX] [--summary-only]` | Read cached waveform measurements, onset times, algorithm version, readiness and errors. Use a zero-based slice index or omit all slice vectors with the summary option. Works offline for completed files. |
| `get-library-pool [--track ID]` | Plan and Edit report the effective assignment, inheritance, empty state, local approval, and each included folder’s status (`online`, `library_offline`, `folder_unavailable` or `unknown_library`). |
| `set-library-pool [--track ID] [--scope ID/SUBFOLDER] [--inherit]` | For a guided repair, inspect the effective pool first and agree on the target and replacement folders. An explicit track replacement leaves the song pool alone. Repeat scope for multiple folders. No scopes selects an empty pool. Inherit removes a track assignment. |
| `set-library-rhythm-timing LIBRARY/PATH [BPM] [ORIGIN]` | Set local loop timing in seconds. Omit both numbers to clear. Read back via `get-library-sample-analysis`. |
| `find-library-matches QUERY_JSON` | Queue a [ranked search](LIBRARY_MATCHES.md). Layer supports brightness and decay. Whole loops support similar_rhythm and interlocking_rhythm. Use all_libraries=true for explicit library-wide scope. |
| `get-semantic-library` | Read model and embedding status plus tags, per-library opt-ins, progress, coverage, bytes and errors. See `indexing.controls` for persistent modes and `indexing.active` for work enabled and in progress. |
| `semantic-library REQUEST` | Use `{"action":"retry_failed","library":"LIBRARY_ID","group":"semantic"}` for failed files only. Choose `audio`, `metadata`, `semantic` (CLAP) or `harmonic` (JIT). Read counts via `list-libraries` and `get-semantic-library`. Edit can use `retry_library_analysis` for an approved whole library. The older `retry` action operates across all CLAP libraries. Use `{"action":"indexing","group":"all","op":"pause"}` to pause all indexing. Add `"library":"LIBRARY_ID"` to target a single library, with group `all`, `catalog` (discovery and metadata), `analysis`, `semantic`, `harmonic` or `tags`. Use `resume` to release that hold. Parent holds preserve stage choices. Read `get-semantic-library` → `indexing.scopes` and the scoped coverage and activity in `get-library-browser` → `entries[].stages`. Use install (also verifies and repairs), remove, index (library ID, files and hits booleans), refresh, retry, clear (library ID), cancel or tags (see Derived tag operations). |
| `set-semantic-roll TRACK SETTINGS` | Set a track’s semantic Roll enabled flag, strength (0–100) and optional description, same_type, same_subtype and required_tags as JSON. Read them with `get-track-roll-source`. For Tags (Auto), preserve other settings and non-auto terms. Set exactly one of `same_type` or `same_subtype` for automatic matching. Set both false for Off or a named choice. Live `auto_tag_types` lists the track type and subtype summaries in that order. Replace old auto terms with the chosen term (e.g. `auto:articulation.closed_hat`) or remove them for Off and either automatic mode. |
| `get-library-matches ID` | Read progress, effective criteria, coverage, results, and explanations. |
| `cancel-library-matches ID` | Cancel this request. |
| `set-library-match-search [QUERY_JSON]` | Start or replace the Libraries panel search. Omit the query to go back. |
| `select-library-match-result` | Select a zero-based result from the visible search by request ID and index. Leaves audition unchanged. |
| `audition-library-match ID MODE [--result INDEX]` | Play reference, candidate, together, aligned (rhythm matches with pitch shift), or stop. Result indices start at zero. |
| `search-library [--track ID] [--scope ID/SUBFOLDER] [--query TEXT] [--offset N] [--limit N]` | Search eligible files by text and combined measurement or tag filters. Returns metadata coverage and compact sixteenth accents for eligible 4/4 loops (up to 16 bars). The first five eligible complete loops with profiles per page include low, mid and high accents. Use `analyze-rhythm-grid` for detailed or longer grids. Explicit scopes apply only to this call. |
| `import-library-sample LIBRARY PATH [--track ID] [--scope ID/SUBFOLDER]` | Revalidate scope and indexed relative path, copy into Project Media or reuse the project asset. |
| `sample-automation ACTION [VALUE]` | Edit the active automation lane, processing tempo or audition mode. See the Sample Editor guide below for actions and values. |
| `set-sample-editor-view ENABLED [--asset ID] [--editor] [--height PX] [--expanded BOOL] [--parameter KEY] [--stage INDEX]` | Show or hide the Sample Editor. Set the split height, expand the pane or focus a parameter on a zero-based plug-in stage. Choose either a project asset or the current Sample Editor input to override the selection. |
| `set-media-tab TAB` | Open Libraries or Project Media on the left, or open the Sample Editor controls beside the waveform with `editor`. The browser location and editor source are retained. |
| `set-library-viewport [--scroll PX] [--search-focus BOOL]` | Scroll the Libraries tab or focus its search field. Read back through get-project.media_pane. |
| `set-library-browser BOOL [--track ID] [--query TEXT] [--kind any/folders/files]` | Open or close Libraries, choose a pool target, and search beneath the current location. Browsing and search are independent of pool assignments. |

In chat, Edit can start these jobs. Open Sample Editor to audition the numbered outputs, or ask Edit to play one and stop it. Applying a specific output stages it with the turn's other edits for one Undo. Plan and Edit can inspect Agent job IDs from this open project across turns. A new job of the same kind supersedes the previous result. Corpus fits require fully approved folders. Chat can query or model datasets it fitted during this project session. The global dataset manager stays in Libraries.

## Capabilities behind the inspector

Read `get-region-properties` after selecting regions. Use the returned **zero-based** row index, exact label, and an explicit value where supported. Duplicate labels occur across effect slots. Re-read rows after adding, removing, reordering or opening the source chooser. A heading has `actionable: false`. A displayed value of `Mixed` means the selected regions differ.

| Task | Existing mechanism |
| --- | --- |
| Swap the selected samples | Set the **Sample key** row to a key that resolves to preloaded audio in the project media provider. **Load sample** also opens the source chooser, whose rows can be applied through the same command. |
| Edit placement or playback | Start s, Start BBT, Anchor (Beats/Time), Duration s, Length BBT, Playback (Stretch/Repitch), Source BPM, Follow Tempo (On/Off), Fit to bars, Offset s, Rate ×, Transpose (st) in whole semitones and Fine Tune (¢) in cents (independent of speed in Stretch), Pan, Fade in s, Fade out s, Fade curve. For a group move that preserves spacing, use `move-regions`. |
| Edit voice or ducking | Dedicated boolean setters. With ducking enabled across the selection the inspector exposes depth, attack, hold, release, and merge gap. |
| Process audio | Add, remove, reorder and edit stereo width, high-pass, low-pass, low shelf, high shelf, bell EQ, compressor, and LUFS normalization. Available parameters depend on effect type and the selected chains. See the [row definitions](src/region_inspector.rs). |

Portable songs also support `add-audio-track`, `place-region`, and `roll-regions`. Registering a library indexes its folder. Use `import-library-sample` to copy an individual result into Project Media.

## Before adding a command

1. Find the intended operation in the tables, including inspector properties and standard CLI queries. Distinguish project data, transport state and view preferences.
2. Check `session --help`, then the candidate command’s `--help` on the target build. Trace the [command enum](src/session.rs) to its [handler](src/app/session_controls.rs) and the shared UI action. Prefer a compatible extension when the operation already exists.
3. For a new operation, document arguments, scope, readback, persistence and undo. Update this inventory and the [timeline guide](TIMELINE.md), then verify the live and UI paths on a disposable project. The native-player inventory test compares the documented command names and long options with Clap.

To run the inventory check from the repository root on the macOS Metal build, use the following command.

```sh
cargo test --release -p fframes_native_player --no-default-features --features metal,audio --test command_reference
```

The test checks the command list and command-specific long option names. Argument meanings, effects, return fields, and the inspector’s dynamic rows still need a handler review when they change.

Roll uses indexed candidates and current reference measurements. When the reference is missing, explain the missing filter and request explicit approval before running `analyze_roll_source` or changing filters. Retry the Roll only after successful analysis. Project reference analysis is machine-local. It does not register the file as a library candidate.

For portable songs, `get-project` includes `roll_preparing` and `preview_generation`. The generation stays unchanged across Roll and its undo/redo. `roll-regions` replies after the document and running arrangement accept the edit. Already sounding hits finish before using the replacement on their next trigger. A live `roll-regions` or `roll-tracks` reply includes `prepared_ahead: true` when it reused background preparation. Group repeats recheck previously skipped tracks. Agent draft edits prepare on demand. Preparation alone makes no edit and does not set `roll_preparing`.

With audio enabled, `get-project.audio_unfilled_frames` counts output frames that the playing transport requested when no eligible mixed frame was queued. Compare two reads during steady playback. Startup, seeks and the end of a song can also advance the counter.

In a portable song, `set-library-browser true` opens Libraries in the upper-left Media pane. Use `set-library-browser false` to show Project. `set-project-media --open false` hides the pane. `get-project.media_pane` reports the selected tab, visibility and search focus.

See [Inspect a library sound](LIBRARY_INSPECTION.md) for file, hit and range inspection, live requests and audition.

The pitch family returned by `get-library-sample-analysis` and `get-library-browser` includes `nearest_note`, `nearest_midi_note` and `nearest_note_cents_offset`. Each describes the median voiced pitch of the inspected file, hit or range. A4 is 440 Hz, MIDI 60 is C4, and positive cents are sharp. Labels use sharps. Unknown pitch returns three nulls. These are computed on read, including for existing caches. For ranked searches use the existing numeric criterion `median_voiced_pitch_hz`. For example, to find A4 hits within 10 cents use a required range from 437.466 to 442.549 Hz with hit candidates. In Libraries and `search-library --query`, a whole query such as `A4` matches text or measured nearest note. Use `note:A4` for measured whole-file pitch only. Case, sharps and flats are supported. A missing or unreliable pitch cannot match the measured filter. For note searches within the default hits use `hit-note:`. Existing cached measurements become searchable on startup without rescanning audio.

### Search library files and their hits

The following enriched results require the corresponding Agent metadata switches. Iterative returns basic search and asset summaries. On-demand analysis remains available.

Agent sample results separate authored `metadata`, cached `measurements`, and `derived` features. Use `list_project_assets` for file properties, usage, scalar pitch and timbre details and compact bands for every eligible complete loop. Search keeps the first five eligible loops per page for bands. Large vectors and individual slices remain available via analysis tools. Missing data is omitted. Processed renders use their own measurements.

The following `requests` examples require **Agent → Batch Tool Calls**. In Plan and Edit, `list_regions({"requests":[{"track":"a"},{"track":"b","offset":100}]})` returns one page of up to 100 regions per request. In Edit, `import_library_sample`, `set_track_mix` and `create_arrangement_section` accept a sole `requests` array of 1–64 single-call objects. The ordered `results` give asset IDs, track mixer states or section IDs. For example, `set_track_mix({"requests":[{"track_id":"drums","gain_db":-3},{"track_id":"keys","pan":0.25}]})` preserves each omitted setting. Send sections chronologically, starting at zero if naming the opening. A rejected write rolls back that whole batch, preserving earlier draft work. Correct it and resubmit the batch. The live session commands keep their single-call syntax.

In Plan and Edit, `search_library_samples({"requests":[{"query":"kick","limit":5},{"query":"bass","limit":6}]})` returns one page per query in input order. Each query keeps its own pool, filters, offset, limit and sample citations. Use small limits for broad searches. This batches independent queries without ranking combinations across groups.

For reference searches, `find_library_matches` accepts up to eight requests per call, subject to the available native queue. Each successful item returns a job ID. Poll or cancel with `get_library_matches` or `cancel_library_matches` using `{"requests":[{"id":"job1"},{"id":"job2"}]}`. Check each item for errors and retry only outstanding jobs. Search, polling and cancellation accept up to 64 requests. Use the array alone. Single-call responses and session commands are unchanged.

In Plan and Edit, `analyze_mix`, `analyze_rhythm_grid`, `get_project_asset_analysis`, `get_project_asset_metadata`, `get_library_sample_analysis` and `get_library_sample_metadata` accept their usual single request or a sole `requests` array of 1–64 independent argument objects. The Agent receives `results` in order with item-level errors. For example, `analyze_mix({"requests":[{"track_ids":["kick"],"start_seconds":4,"end_seconds":6},{"track_ids":["bass"],"start_seconds":8,"end_seconds":10}]})` measures two separate passages. Edit can create named tracks in order via `add_audio_tracks({"count":2,"names":["Kick","Bass"]})`. These batch arguments apply to Agent tools. Live session CLI syntax is unchanged.

Batched `analyze_mix` starts with one worker. Automatic runs up to four measurements concurrently. Set `FFRAMES_MIX_ANALYSIS_WORKERS=1` at launch for sequential analysis or choose up to eight workers. The player reserves a logical CPU where possible and limits simultaneous stereo render buffers to 1 GiB per batch. Each request retains its own mixer, full timing, effect history, limiter and silence measurements. This setting does not affect playback, single requests or the Agent prompt.

The Libraries search box, `set-library-browser true --query TEXT` and `search-library --query TEXT` share one grammar. Combine filters and a text phrase. For example, `snare duration:..350ms attack:..12ms tail:20ms..200ms` filters short, fast-attack samples whose paths or tags match “snare”. Time defaults to seconds. Each bound can specify s or ms. All numeric bounds are inclusive.

- `note:F#2` searches measured whole-file pitch. `note:Gb` accepts any octave. Bare `A4` still finds both text and measured pitch.
- `hit-note:F# density:3.. bpm:170..174` finds files with a measured F-sharp hit, at least three detected onsets per second and a matching tempo. The browser and Agent compare explicit BPM tags and attached BPM values first. Without an explicit tempo, they use Apple beat count and file duration, rounded to 0.01 BPM, excluding marked one-shots. Results contain `first_matching_slice_index` for the first matching default hit in each file. Click its row to audition that hit, or click Inspect. The AI can use `audition-library-sample SOURCE --scope LIBRARY_ID --slice INDEX` or `set-library-inspection SOURCE --slice INDEX`. All other filters still describe the whole file.
- `key:F minor` uses the publisher key. `estimated-key:Fmin` uses the experimental tonal estimate. Unknown evidence never satisfies that filter. Attack means time to peak, and tail means peak to the last −20 dB crossing. Density counts detected onsets per second. These measurements can describe loops as well as one-shots.

Use `get-library-analysis-capabilities` and read `library_search` for the supported fields, sources and units. Browser typing errors appear in `get-library-browser.search_error`. Scope, ownership and project import behavior are unchanged.

## Sidebar tools for sample-based arrangement

Plan and Edit can call `list_library_folders`, `get_library_pool`, `search_library_samples`, and `list_project_assets`. Search defaults to the approved song pool. Supplying a track ID uses its effective pool. Picking one or more library references overrides the pool for that request alone. Results use a library ID and relative path.

For open-ended songs, review the eligible pack list before choosing samples. `list_library_folders` lists roots with an empty query or immediate children with a trailing slash, for example `{"query":"Packs/","offset":0,"limit":500}`. Other queries search recursively. The response includes `results`, `total` and `next_offset` (null at the end). The maximum is 500, with defaults of 500 for browsing and 100 for recursive searches. Each folder reports `eligible_samples`, its recursive indexed audio count within the effective song or mention scope after exclusions. Discovery grants no access. Chat autocomplete retains its smaller suggestion list.

Edit can stage `import_library_sample` and `place_sample_regions`. Use the project asset ID returned by import, never the filename. If a track or asset ID is unknown, repeat the same placement with that ID corrected. Failed placements add no hits. An unresolved ID blocks publication even if other placements succeed. Repeated hits can share one asset and have independent region IDs. Supply start times in seconds or zero-based quarter notes. `set_library_pool` is a separate persistent edit for an explicit assignment request. Omitting this tool preserves assignments. The native Libraries pool controls, Import into Project Media, and Project Media placement remain available. A completed chat turn publishes its placements and new asset references together as one undo step. Undo leaves unreferenced sample files available for exact redo.

Editroom uses `list_libraries`, `search_library` / `list_samples`, `import_library_item` / `import_sample`, `add_clip`, and the higher-level `propose_beat`. Its `set_track` also configures standing library assignments. The sidebar uses one audio search, an explicit track-pool setter, and repeatable region placements so no genre-specific beat command is needed.

### Arrangement plans and references

Plan mode asks for a plain Markdown list with one item per section and a shared tempo stated once. An explicit request for a table takes precedence. Existing saved replies retain their original Markdown.

Future inline references should identify a library or folder, a region by stable ID, or a bar range in the song. Keep the musical details readable in the plan itself. A reference to a proposed region should only offer navigation once the region exists. Clickable references in replies are not implemented yet.

### Find placed regions by sample name

`session search-regions-by-sample-name QUERY` searches sample display names in the arrangement (case-insensitive substring). It returns total, region mute counts and groups keyed by asset ID. Add `--asset-id ID --offset N` for ten placements in start-time order. Each includes a stable region ID for `reveal-region ID --locate`.

Plan and Edit expose the same query as `search_regions_by_sample_name`. A displayed query is saved with the turn and rerun against the open arrangement in chat. Pass `show_in_chat=false` for intermediate lookups. Searching leaves selection, playback and undo unchanged.

Agent Edit stages group moves, track flags, musical grid, arrangement section edits and region inspector actions in one undoable turn. Track selection uses the Cycle captured at Send. Selection alone adds no song undo. Paste at Playhead uses the captured position and the private turn clipboard. Plan can inspect these operations but cannot perform them.

Both Agent modes can start, poll and cancel ranked searches and inspect one source range or curve page without opening the drawer. For a library kick’s decay, use `inspect_library_sample_detail` with `request.channel` set to `pitch`, `confidence`, or `envelope` over the same source-time interval. The schema lists every supported channel. Match jobs belong to the turn. Cited results retain source identity in conversation history for follow-ups. Edit can explicitly change song or track pool rules, restore inheritance, set the Roll source and roll a whole track or specified regions. Edits in one successful turn share one undo and replay the saved replacements on redo.

Chat previews leave the current panel alone. **Show in Sample Editor** invokes `show-audio-processing-result JOB`. Read `get-project` → `library_browser.processing_state.id` to verify which result is displayed. Opening a take does not start audition or move the playhead.

Libraries and `search-library` accept repeated embedded tag filters, e.g. `tag:dark tag:dubstep tag:bass tag:loop`. Each word must match authored metadata on the same file. Results from the search command include matching fields and values in `matched_tags`. Plain multiword searches also try the tag combination alongside ordinary phrase search.

Libraries and chat folder suggestions show registered roots and subfolders containing supported audio or MIDI descendants. Nested Logic project (.logicx) and patch (.patch) contents are hidden from this browser. MIDI folders are recorded on folder scan but MIDI is not yet playable or eligible for Roll. Browser visibility does not change saved pool rules or audio references.

Additional metadata sources belong to a registered library on this computer. In that library’s ellipsis menu choose **Add metadata source…**, choose a detected catalog or CSV, review the match counts and examples, then attach. For direct session control use `detect-metadata-sources LIB`, `preview-metadata-source LIB apple-content` (or `logic-loops`, or `csv --csv FILE --column HEADER`), then `attach-metadata-source LIB PREVIEW_ID`. No audio rescan is involved. CSV paths are relative to the library root, or may be unique filenames. Repeated or ambiguous rows are skipped. Other columns are searchable by name/value readback and value text. Search e.g. `Hollow Echoes bpm:146 pack:Drill_Yard`. Plan and Edit receive `additional_metadata` separately from embedded tags and signal measurements. Attaching again replaces that source’s snapshot after preview.

For a moved library, open its root and choose **… → Locate folder…**, or run `relocate-library LIBRARY_ID NEW_FOLDER`. Select the moved root. The catalog switches paths after the background scan succeeds. Song and track pool assignments keep their library ID and relative subfolder paths.

An unavailable library root shows a warning in Libraries. Open the root and use **… → Remove from Libraries…** to forget its local registration, or reconnect the folder and choose **Refresh library**. The live command `remove-library LIBRARY_ID` leaves files, imported project samples and saved pool assignments untouched.

For guided library actions, `list-libraries` returns `last_library_action` with a request ID. An `awaiting_user` response means the user still has a choice to make. Cancellation leaves the catalog unchanged. Register and Locate report `scan_requested` after folder selection. Check the library scan for its final result. Remove and Attach report `completed` after confirmation. These actions affect this computer’s library catalog across projects and are outside song undo.

Chat folder suggestions omit unavailable directories. Use `list_libraries` to diagnose an offline registration. If a pool assignment fails during an Edit turn, a successful `set_library_pool` for the same track (or the same song pool) resolves that rejection. Unresolved pool assignments still prevent the draft from being applied.

**Move Track…** in Arrange opens the selected track’s **Track position** field in the Inspector. Enter its final position (1 is the top) and press Enter, or Escape to cancel. The live command is `move-track TRACK_ID POSITION`; Edit chat uses `move_track` and both modes can read ordered tracks with `get_song`. Moving a locked track is rejected. Track IDs, regions, mix settings, and pool assignments remain attached. A move is one undo step.

### Trim Start and Trim End

In Regions, drag the left or right edge to trim the selection with Arrange snap. Drag the centre to move. Zoom in for clips narrower than eight points. Escape cancels. Trim Start and Trim End in Arrange open the corresponding inspector field. Enter a signed change in seconds (positive moves right). The other edge stays fixed. Source limits, playback rate, reverse and locks apply across the group. One undo restores the edit.

Read the current “Trim start Δ s” or “Trim end Δ s” row with `get-region-properties` and use `set-region-property` with its index and label. Chat Edit uses `apply_region_inspector_row` with the same delta.

### Sample Editor view

Choose Sample Editor beside the visualizers or in a single region’s Inspector. Selecting another region follows its source. From Project Media open a file’s … menu and choose Open in Sample Editor for the entire asset. The Sample Editor sidebar also opens the main display. Show Overview returns to the song.

The display uses source time. Highlighting covers offset through offset plus region duration times playback rate, bounded by the file. Reverse plays that interval backwards. Applied plug-in recipes show saved notes, step, linear or smooth automation and parameter values when present.

Use `set-sample-editor-view true` for the Arrange selection, `--asset ID` for an entire project file or `--editor` for the current Sample Editor input. Use `set-sample-editor-view false` to close. Read `get-session-state.sample_editor_view` for source, highlight in seconds, note and lane counts. Agent Plan and Edit can read this through `get_session_state`.


Each automation point’s optional `interpolation` controls the segment to the next point on the same parameter. `step` (default) holds the value, `linear` ramps at a constant rate and `smooth` eases in and out. Set a point at beat zero to start a ramp immediately. The last value holds through the tail. Source and chain effects use the same rules. The offline helper updates ramps every 64 samples at 48 kHz and keeps the authored boundaries. The main Sample Editor display is read-only. Render a new preview to hear changes.

### Timing in the Agent

Plan and Edit can inspect timing with `get_song` and `list_regions`. Edit uses `set_timeline` for defaults and anchors and `set_musical_grid` for tempo and meter. For `place_sample_regions`, send either `start_seconds` or `start_quarters`. In 4/4, bar 5 starts at quarter offset 16. Both forms inherit the placement default unless `anchor` is explicit. A seconds-based arrangement can therefore still follow tempo later. Use `anchor: "time"` to pin a cue to picture.

Use `playback`, `source_bpm`, `follow_tempo`, `fit_bars`, `transpose` and `fine_tune` for explicit playback choices. Use `set_region_property` for existing regions and `batch_edit_regions` for individual edits in one transaction. Check resolved starts and durations in the draft before committing.

Stretch and Follow Tempo derive rate from the timing settings. A rejected `set_region_property` rolls back the entire selection. Retry the same property for every affected region, either directly or with explicit fields in a successful `batch_edit_regions` update. Batch fields `start_seconds` and `start_quarters` correct `start`, and `duration_seconds` corrects `duration`. Changing another property or reading back the draft leaves the rejection unresolved. Unresolved errors prevent the draft from committing.

## Draft analysis and batch edits

With an explicitly selected Codex model that advertises audio input, Plan and Edit can call `listen_to_mix` to hear up to 20 seconds of the current draft. It accepts the same single-range and track selection as `analyze_mix`. The local Codex CLI sends the rendered stereo WAV through the signed-in account. The activity history stores the range and track IDs.

Plan and Edit can call `analyze_mix` against the current draft, including staged media. Omit arguments for the whole song. Supply one of `cycle:true`, `section_id` or a range in `start_seconds` and `end_seconds`. Optional `track_ids` restrict audible tracks before the master. Reports include post-limiter level measurements and section comparisons, stereo correlation, and relative band powers with Hz edges. Undefined measurements are null. Silence ranges and section times use song seconds. Analyze at most 30 minutes per request.

`analyze_rhythm_grid` takes one of `source: {library, path}` with the same optional track scope as search, `asset_id`, or `region_id`. File grids use explicit `bpm`, saved timing or source tempo, then song tempo as a fallback. An explicit `origin_seconds` overrides saved alignment. Edited regions follow the song grid. Set `subdivision` to 4, 8, 12 (eighth triplets), 16 (default), 24 (sixteenth triplets) or 32. The whole-input `feel` estimate is independent of that choice. Its label is straight, swung, triplet or unknown. When clear, it includes the unit and number of supporting groups. Swung pairs also report `swing_percent`. Pass `bands:true` for per-step levels. Continue using `offset` from `next_offset`. The library stores 10 ms energy profiles separately from authored tags and descriptor summaries. Background backfill leaves existing measurements intact. A pending profile can be measured immediately. The live equivalents accept JSON requests or status, show and cancel as documented in TIMELINE.md.

Edit alone offers `batch_edit_regions`. Give a batch_id and 1–4096 edits. Create with track_id, asset_id and start_seconds or zero-based start_quarters. Update with region_id. Optional duration_seconds, offset, gain_db, rate, pan, reverse, muted, fade_in, fade_out, fade_curve and effects vary per row. An explicit effects array replaces the chain in order, e.g. `[{"highpass":{"hz":120,"q":0.707}}]`. Omitted fields are preserved. Errors identify zero-based entries. Retry the complete corrected batch with the same batch_id. All edits share the turn's undo.

### Compact composition

Enable **Agent → Advanced Settings → High-Level Composition** to use these tools. Regular blocks and ranges can repeat whole samples with **Rhythmic Patterns** off. Enable **Rhythmic Patterns** to repeat a sequence of individually timed hits. **Pattern Variations** lets you replace the hits on selected cycles. Automatic Level Balancing enables initial gain adjustments and `targets_db`. Automatic Mix Check measures the master after placement. Each is independently optional within its parent feature.

Both modes can use `find_compatible_sounds` for any audio in the approved pool or explicit library mentions. Search by query, optional BPM, exact key (except drums and percussion), genres, offset and limit (1–200). Omit BPM for unmetered sounds. `loops_only:true` requires a BPM and whole 4/4 bars (1–32 bars, tolerance 0.01 beat). Rows contain a turn-local ID, filename stem, matched loop quarter notes or null, category, key, genre and duration in seconds when available. Cached source analysis follows when available.

A BPM filter is optional for placement. With Match New Loops on, arrangement blocks resolve tempo from the full source before trimming or repeating it. This applies to name-only library results and project asset IDs. One-shots and explicit pattern triggers keep their playback speed.

BPM alone searches exactly. With `{"bpm":120,"bpm_tolerance":6,"loops_only":true}`, Plan and Edit search 114 through 126 BPM inclusive, nearest first, with stable catalogue order for ties. A positive tolerance requires a preferred BPM and adds the actual source BPM immediately after duration, before optional analysis. Zero keeps the exact search format. The source tempo determines loop length. The preferred tempo supplies the composition tempo if no explicit tempo overrides it and selected preferences agree. Enable Match loops to repeat off-tempo loops in a compact arrangement. The Agent judges musical fit.

Use the exact top-level folder path in `pack` alongside a role query, for example `{"pack":"Deep Matter Library","query":"kick","limit":8}`. Plain search text matches a contiguous phrase. With Batch Tool Calls enabled, group up to 64 independent roles in `find_compatible_sounds`, for example `{"requests":[{"query":"kick","limit":8},{"query":"bass","bpm":120,"bpm_tolerance":6,"limit":8}]}`. Results stay in request order, with independent errors and paging. Each successful page maps numeric IDs to pack and citation in `sources`. Pack means the first directory under the library root, or null for loose files.

Cite selected sounds in Plan using the returned `{{ref:...}}` tokens from `search_library_samples` or `find_compatible_sounds`. Implement can pass those tokens directly as `source_ref`. The editor checks library scope, index membership, file size and modification time again. An unavailable, expired or changed reference fails the operation. Search again for the affected role. Numeric IDs remain local to the current turn.

Both `find_compatible_sounds` and `list_regions` use the same whole-source summary. The first placement of each sample on each region page carries it in `analysis`. Fields in order are maximum frame loudness in dB, mean spectral centroid in Hz, onset count, BPM, first bar of sixteenth-note energy (16 digits from 0 to 9), estimated key followed by JIT-MPE pitch range with up to four confident chord labels, then up to three CLAP auto-tag IDs in an array and an optional ninth field for estimated feel (for example `triplet 8ths` or `swung 16ths 60%`). The first three values are rounded. Missing values are null, trailing nulls and empty summaries are omitted. JIT `none` means no stable notes. Enhanced Search Metadata and Detailed Project Assets control the audio, harmonic and auto-tag fields for their respective tools. Automatic Rhythm Details controls BPM, accents and feel. Whole-source library and project asset analysis can also return `rhythmic_feel` from the library cache. Reads use existing caches. For timed notes and chords reflecting region edits, use `analyze_harmony`. For detailed accents use `analyze_rhythm_grid`.

Tags are estimates. Only current whole-file library tags that passed the classifier’s per-term thresholds or were confirmed are eligible. Confirmed terms come first, then descending cosine score with term ID breaking ties. Rejections, hit tags and tags from a processed take’s original source are excluded. Use `get_library_sample_analysis` with a source from `search_library_samples` or `get_project_asset_analysis` with an ID from `list_project_assets` for all available `clap_auto_tags` on the file or requested hit. Each entry gives the term, cosine score (null for confirmed terms) and confirmation status.

In Edit, `create_arrangement` stages imports, names, trims, initial levels and master analysis on one empty, unlocked, unmuted, unsoloed track with no sections. The original track is retained. Use `update_arrangement` or detailed edits for existing material. Each track accepts a numeric source ID or an object with exactly one of `source_id` and `source_ref` plus an optional `name`. Set role names here, including the first track. Omitted names default to file stems. All block entries use zero-based slots in that list. At 120 BPM in 4/4 this example adds a one-shot 0.29 seconds into the first regular block.

```json
{"tracks":[{"source_id":7,"name":"Kick"},{"source_ref":"{{ref:t1s5}}","name":"Bass"},18],"duration_seconds":16,"bpm":120,"block_bars":4,"blocks":[[0],{"unit":"beats","start":0.58,"tracks":[2]},[0,1]],"sections":{"0":"Intro","2":"Groove"}}
```

In Edit, `update_arrangement` works on the current draft. It preserves the grid, master, track names, mixer state, sections and existing regions unless a move is explicitly requested. Omit `duration_seconds` to keep the duration or supply a longer duration up to one hour. Use `set_musical_grid` separately for deliberate tempo or meter changes. Edits to locked tracks fail. Errors roll back the whole call, including staged imports.

- Give `tracks` and `blocks` together for new placements. Each slot takes exactly one of `asset_id` from `list_project_assets`, a turn-local `source_id` from `find_compatible_sounds`, or a saved sample citation in `source_ref`. Use `rename_track` for existing lanes. Include a stable `track_id` to use an existing lane. Omit it to append a lane, optionally with a `name`. Slots may reuse a source. Use explicit repetition or patterns for project assets. Only new placements receive automatic initial gains. Section keys refer to block indices.
- Give `phrases` alone or alongside placements. Each phrase reads the draft as it stood before this call. Specify `start` and exclusive `end` across all tracks, or list `region_ids` relative to their earliest start. Supply `copy_to` destinations, a single `move_to` destination or both. Copies trim at range boundaries and acquire fresh IDs. Moves preserve IDs and require whole regions. Both retain the original tracks, offsets, gain and effects. Source and destination positions use the phrase's `unit` or inherit the request unit.
- An update supports up to 128 slots, 128 phrases, 1,024 copy destinations per phrase and 16,384 affected regions in total. The result includes affected region count, phrase region count, distinct placement source count and slot-ordered track IDs.

This update moves the opening 16 bars to bar 33 and copies the same material to bar 97. The source must fit the original song and both destinations must fit the extended song.

```json
{"duration_seconds":360,"unit":"bars","phrases":[{"start":1,"end":17,"move_to":33,"copy_to":[97]}]}
```

Arrays advance by block_bars (positive decimal, default four). For creation, arrays alone cover the song with the final block trimmed. Updates can cover only part of the song. Each retriggers matched loops and repeats them, playing other sources once. Explicit objects may overlap and do not advance the regular grid. They take start, optional end, tracks and optional repeat (default false). Each plays up to the earlier of its end or song end. Omit end for a natural one-shot. Repetition uses the decoded source length or the exact beat period of a matched loop. No time stretching.

Set unit globally or per object. Fractional bars count from 1, meter beats from 0 and seconds from 0 (default). Specify numerator and denominator together or inherit the song meter. A BPM search supplies the tempo, otherwise set bpm or inherit the project tempo. Searches without BPM can be combined with timed sources. Section keys index entries in blocks, including explicit objects. Use every placement slot, with 1–128 distinct sources for creation, up to 1,024 entries, 16,384 regions and one hour. Failures release staged imports. Further edits can refine the same draft.

For a repeating pattern, omit `repeat` and supply `pattern_unit`, `repeat_every` and `pattern`. The range uses `unit` for its absolute start and end. Independently choose `bars`, `beats` (meter beats) or `seconds` for the entire pattern, including variations, repetition interval and maximum hit durations. All of these accept fractions. Offsets start at zero in every cycle, including when the pattern uses bars. An offset must be smaller than the repetition interval.

This example repeats every 0.75 seconds from bar 9 up to bar 17. Every fourth cycle replaces the original hits.

```json
{"tracks":[0],"unit":"bars","start":9,"end":17,"pattern_unit":"seconds","repeat_every":0.75,"pattern":[0,{"offset":0.29,"gain_db":-4}],"variations":[{"every":4,"pattern":[0,0.25,{"offset":0.5,"duration":0.2,"probability":0.8}]}],"seed":17}
```

Each hit is a number or an object with `offset` and optional `gain_db` (relative to initial gain), `duration` and `probability` (0–1). At 120 BPM in 4/4, `pattern_unit: "bars"` with `repeat_every: 0.5` and `pattern: [0, 0.145]` plays the same hits as `pattern_unit: "beats"` with `repeat_every: 2` and `pattern: [0, 0.58]`.

The beat-only shorthand uses `pattern_beats` (also in variations), `repeat_every_beats`, `beat` and `duration_beats`. Omit `pattern_unit` for this form. Do not mix the two forms in one block.

Fractional offsets control swing and microtiming. Hits may overlap, ending by the source or range end. Variations replace every Nth cycle starting with cycle N. The last matching rule wins and an empty list rests. Probability is deterministic for a seed (default zero), cycle and hit index. Slots sharing a pattern get the same triggers. Change seed for independent decisions. Only the resulting editable regions are stored. No probability rolls occur during playback or redo.

The existing region cap applies after expansion. Patterns allow up to 1,024 hit offsets per list, 64 variations per pattern and 262,144 candidate events per score including rests. Every track must receive at least one region after expansion.

With Automatic Level Balancing enabled, initial gains use stereo RMS and a 0.85 source peak cap with a maximum boost of 12 dB. Defaults in dBFS are −17 for drum names containing kick or beat, −26 for other drums and percussion, −20 for bass, −28 for texture/atmosphere and FX, and −24 otherwise. Supply targets_db for per-slot RMS targets. Creation starts the master at −3 dB. Updates preserve it. Non-silent source checks measure decoded files, not individual post-mix audibility.

Auto (Optimized) is the default. High-Level Composition exposes compatible sound search, arrangement creation and updates. Plan can search and inspect Edit capabilities but cannot write. Batch Tool Calls enables optional request arrays and bulk track naming independently. Existing `batch_edit_regions` and count-based `add_audio_tracks` remain available. The [Agent menu](PROJECTS.md#agent-experiments) persists preferences across songs. Launch overrides `FFRAMES_AGENT_BATCHING` and `FFRAMES_AGENT_COMPOSITION` accept 0 or 1 and leave saved values intact.

## Derived tag operations

Use `semantic-library REQUEST` with one JSON object below. Poll `get-semantic-library` under `tags` for completion or errors. Inspect and vocabulary return immediately. Configure replaces all provider settings for the specified registered library. Refresh and cancellation apply to the tag worker. These operations are independent of embedding installation. Once a pass finishes, new audio measurements and embedding writes schedule tag updates for the affected files. An idle worker or unchanged embedding check does not restart tagging. Use Refresh Library to discover files added or changed on disk.

```json
{"action":"tags","op":"configure","library":"pack","config":{"files":true,"hits":false,"experimental":true,"acoustic":true,"models":[]}}
{"action":"tags","op":"inspect","source":{"library":"pack","path":"Drums/k.wav"}}
{"action":"tags","op":"vocabulary"}
{"action":"tags","op":"import","terms":[{"id":"custom.industrial","display":"Industrial","aliases":["Factory"],"prompts":["grinding machinery","harsh mechanical sounds"],"threshold":0.3}]}
{"action":"tags","op":"remove_term","id":"custom.industrial"}
{"action":"tags","op":"correct","source":{"library":"pack","path":"Drums/k.wav"},"slice":0,"term":"kick","accept":true}
{"action":"tags","op":"refresh"}
{"action":"tags","op":"cancel"}
{"action":"tags","op":"clear","library":"pack"}
```

Correction accepts true, false or null to confirm, reject or reset. Omit slice for a whole file. Export custom terms by selecting vocabulary entries with IDs starting with `custom.`. Publish saved classification model IDs in `models`. Use `[]` to withdraw. Search, matching property_filter and Roll required_tags accept `auto:kick`, `acoustic:bright` and `trained:industrial` with intersection semantics. Roll same_type uses the original whole-file type. See [derived tags](LIBRARY_MATCHES.md#derived-tags). Plan and Edit can read coverage for an approved whole library and use filters within approved scopes. Edit can call configure_derived_tags for the entire approved library. User corrections, custom vocabulary, classifier publication and clearing remain player operations.

## Harmonic analysis

Use `semantic-library` with `{"action":"harmonic","op":"install"}` to install or repair the bundled JIT-MPE model locally. Other operations are `verify`, `remove`, `refresh`, `status`, and `enable` or `disable` with a registered `library` ID. Check `get-semantic-library` under `harmonic` and use the `harmonic` group for indexing controls. Removing the installed model leaves the opt-ins and evidence cache on disk. Reinstalling resumes enabled libraries.

`analyze-harmony '{}'` uses the selected regions. Alternatively pass one of `{"regions":["id1","id2"]}`, `{"asset_id":"id"}` or `{"source":{"library":"id","path":"Keys.wav"}}`. Poll with `analyze-harmony status`. For note detail use `analyze-harmony '{"op":"status","notes":true,"offset":0,"limit":32}'` and follow `next_offset`. Optional start_seconds and end_seconds filter intersecting spans. Use `analyze-harmony cancel` to stop. Showing the panel follows this request until the next region selection. Estimates describe the source before region effects. Single pitches are marked single and unknown combinations are marked ambiguous.

Both Agent modes can call `analyze_harmony` directly with the same targets and paging, including staged imports and draft regions. Pass the same track_id used for a scoped search. `get_semantic_library` reports readiness and optional whole-library coverage. A plain library name in a request needs no @ mention when the pool already grants access. Use the exact display name or ID from `get_library_pool` as `library_id` for coverage, `search_library_samples`, or `find_compatible_sounds`. Put sound terms in `query`. A library filter preserves all pool exclusions. Only Edit may call `configure_harmonic_library` with library_id and enabled for an approved whole library. Hardware and model management stay local. Search with `chord:Am7 contains-note:C4` to require both somewhere in one indexed file, independently of the existing note filter.

`sample-automation ACTION [VALUE]` controls the current Sample Editor lane. Use `tempo 120.5` to set processing BPM directly, `song-tempo` to copy the song BPM to the current draft, `arrange-region` to audition the open placement, and `stop` to end audition. For `shape`, use `sine`, `triangle`, `square`, `saw` (up), `saw-down`, `pulse`, `staircase`, `pump`, or `envelope`. See the native timeline guide for grid, point, segment, shape and live audition actions. Point interpolation applies to the following segment. Optional `bend` ranges from −1 through 1. Use `builtin/Pitch` for duration-preserving Signalsmith transposition.

New library registrations enable whole-file CLAP, Harmony and acoustic tags alongside metadata and audio analysis. Existing library configurations and profile-wide holds are preserved.

### Energy Map

Plan and Edit can call `analyze_energy_map` on the current draft, including staged audio. The live equivalent is `session analyze-energy-map '{"limit":16}'`, followed by `session analyze-energy-map status`. Use `cancel` to stop or `show` to retrieve the current job. The measurement scope matches a single `analyze_mix` request. Supply optional `track_ids` to combine tracks and one of `cycle`, `section_id` or a seconds range. Results page by interval with `offset` and `limit` (64 by default, maximum 128). Repeat the original scope with `next_offset`. LUFS arrays start at `window_start_seconds` with 100 ms hops. Null denotes no measurable level. See TIMELINE.md for units. Reading a map does not change the view.
