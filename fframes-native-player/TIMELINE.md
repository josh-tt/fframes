# Native preview timeline

For project creation, autosave, recent songs, imported media and live document commands, see [Portable song projects](PROJECTS.md).

The upper-left Media pane has Libraries and Project tabs. In Libraries, click a folder to browse and click its checkbox to include or exclude its subtree. List and Grid show the same membership. Checking a folder requires it to be available. Other folders already in the pool can be offline. Read the location and rows with `get-library-browser`, navigate with `navigate-library-folder`, and change membership with `set-pool-folder-included`. The Project tab keeps its + import button. Opening a track’s sample pool shows Libraries in the pane and leaves the timeline interactive. The track inspector shows the effective sample pool. Click it to browse the same candidates available through the [live library commands](AI_COMMANDS.md#sample-libraries).

In portable songs, Regions and Tracks have a dice button and a library menu on each track header. The dice rolls selected regions on that track, or all its regions when none there are selected. A Roll and its undo or redo keep the player, transport and audio output running. A sounding hit finishes before the new sample takes over at the next trigger. Packed lanes have no track-level controls. The [live command inventory](AI_COMMANDS.md) covers library browsing, audition, assignment and Roll.

## Implemented

The local preview work began at upstream commit `356429f`. The native player uses Rust, winit and Skia. Its upper panel renders the project's video scene. Its lower panel draws the interactive timeline.

| Feature | Behavior |
| --- | --- |
| Regions | Displays the project's scheduled regions and waveform slices on fixed instrument lanes. |
| Tracks | Shows one continuous, neutral outlined block per track. The waveform follows the audio and fades, leaving silence clear inside the block. Click anywhere on the strip to seek. Switch to Regions to edit. |
| Stems | Displays each named stem's placements on a fixed lane. |
| Lanes | The packed lanes view draws each clip in the first available row. Clips from different tracks can share a row when their times do not overlap. This is the default for a project without custom lanes. |
| View selection | The upper-right buttons and V switch views during playback. |
| Dividers | Drag the horizontal divider to change picture and timeline height. Drag the vertical divider to change track-header width across views. |
| Timeline viewport | Time −/+ zooms around the visible playhead. Rows −/+ changes global lane height. Pan moves half a visible page. Reset restores the full arrangement and default lane height. The keyboard equivalents are −/+, S/W, A/D and backslash. |
| Follow | Pages when the playhead crosses the visible edge, including when playback wraps. Manual pan disengages Follow. |
| Track selection | Click a named track header or a numbered packed lane header to select its row without seeking. Up/Down moves selection when the track list has focus. The Lanes view remembers the selected row number separately from the active instrument. |
| Expand | Gives the selected track or packed lane up to three rows of height in the available space. Switching between Regions and Stems preserves instrument selection. |
| Normalize | The track view setting `TimelineViewState::track_waveform_display_normalized` appears after Expand and scales each clip’s displayed waveform to its own visible envelope peak in Regions, Tracks, Lanes, and Stems. Silent clips stay blank. The setting starts off and applies across view switches for the window session. It only changes drawing. |
| Transport | Space toggles playback, R or the **Cycle** button toggles repeat, Esc closes the window. Bare Q leaves it open. |

The landscape timeline provides the zoom toolbar, dividers and track-header interactions. Portrait uses the native player's compact side timeline.

In Regions view, each editable region’s waveform shows its own gain and fade envelope before track and master mixing. A thin curve traces each visible fade using the saved curve shape. Normalize scales the source peak before applying the region gain and fades. Hover or select a region to see gain at the lower left and pan at the lower right (C, L or R). A thin gain line joins the fades while those labels are visible. Its height uses a dB scale with room above unity for boosts. The line and both labels disappear when the visible area is too small. These indicators are read-only. Existing Inspector edits, selection and dragging work as before.

The upper Strings display fills the width between the side panels. Drag the Arrange divider up or down to change string height while keeping each track in the same horizontal position.

Use **View → Show Overview** to hide or show the Arrange filmstrip. Songs open with **View → Overview Style → Strings**, showing one snapshot per eight bars. Choose **Video Frames** for picture thumbnails. During playback the tile under the playhead animates from the actual per-track audio peaks, independently of the upper preview. Pausing restores its snapshot. Each string represents a track. In the static snapshots its brightness is based on the strongest unmuted placement gain in that span, including track gain and solo state. Click a string to select its track just as in the upper Strings view. This leaves playback in place. Video frames are cached at the displayed tile size and screen scale, up to 384 × 216 pixels. Zooming or resizing can upgrade the cached frames after the layout settles. Hiding the overview pauses new thumbnail work. These window settings leave the upper preview, section markers, ruler, and playhead alone. The live commands are `set-arrange-overview-visible BOOL` and `set-arrange-overview-style STYLE` (`video-frames` or `strings`).

### Musical time

Editable arrangements can save a fixed `music` grid with quarter-note `bpm`, `numerator`, and `denominator`. Metro Contact opens at 120 BPM in 4/4. A project without a grid opens in Time. Changes use the project save path. Projects saved without timing settings keep their original positions in seconds and start with loop matching off. New musical projects default to Beats for new placements and the song end, with Match loops enabled.

Tempo and meter appear beside the timecode. Drag tempo up or down in 1 BPM steps (hold Shift before dragging for 0.1 BPM). Drag meter to adjust its numerator, or Shift-drag for its denominator. Double-click either field and type a replacement, then press Enter to save or Escape to cancel. The transport shows the nearest whole BPM. Double-clicking reveals the exact stored tempo, including decimals. Drags preview the value and save on release. Each changed drag, submitted value, or live grid command takes one Undo step. The live commands are `set-tempo BPM` and `set-meter NUMERATOR DENOMINATOR`. Use `set-grid` to set both.

**Ruler** switches between Time and Bars & Beats. **Snap** opens a menu with Off, Bar, Beat, 1/8, 1/16, 1/32, 1/8 Triplet, and Adaptive. Players without native menus cycle through the same divisions. Adaptive selects the finest straight subdivision, beat, or bar with at least 14 logical pixels of spacing, falling back to a bar at wide zoom. Fixed divisions stay fixed. Both controls are available after setting a grid. Metro Contact opens in Bars & Beats with Adaptive Snap and Bar section launches. Other hosts default to Snap Off. Zoom controls label density independently. A group drag snaps the grabbed region and shifts the other regions equally. A vertical-only move preserves timing. The Inspector accepts seconds and musical positions. I and O follow Snap, while marking sections or selected regions uses their actual edges.

**Snap Playhead to Grid** is a checkbox in the Snap menu and defaults off. Players without native menus show it beside Snap. It applies the selected or effective Adaptive division when clicking or scrubbing the ruler or clicking empty Arrange space. Snap Off leaves these actions free. Exact seeks, section launches, and region navigation keep their target times. The live session uses `set-snap-playhead BOOL`. Edit chat can call `set_snap_playhead`, and both modes can read `snap_playhead` and `effective_snap` through `get_session_state`.

The session reports `music`, `ruler`, `snap`, and musical positions for the playhead and marked bounds. Bars and denominator beats start at 1; ticks start at 0 with 960 ticks per quarter. An inclusive request for bars 9–12 spans 9.1 through 13.1 exclusive. A cycle marked in bars follows tempo. A cycle entered in seconds stays at its time bounds. Its frame fields round outward for picture coverage.

### Region timing and loop matching

In the native menus, **Region → Anchor New Regions By** sets the anchor for future placements, and **Region → Match New Loops to Song Tempo** fits recognized whole loops on placement. This includes AI arrangements made from a name-only library search or an existing project asset. A recognized whole loop follows later tempo changes even if its source tempo already matches the song. One-shots and explicitly triggered pattern hits keep their natural playback speed. Changing either preference leaves existing regions alone. **Arrange → Anchor Song End By** controls the song end. **Arrange → Sections → Anchor Selected Section By** controls the selected section’s start. Players without native menus use the inline Arrange timing controls.

- **Anchor** in Placement determines where a region starts. Beats keeps the quarter-note position, including off-grid timing. Time keeps elapsed seconds. Switch anchors at the current position without snapping. Edit **Start s** or **Start BBT** and **Duration s** or **Length BBT**. BBT means bars, beats and ticks.
- **Follow Tempo** controls length independently. Enable it with **Source BPM** or use **Fit to bars** to specify the musical span of the current source slice. A kick can start on a beat and keep its natural duration. Meter changes regroup quarter notes.
- **Stretch** keeps pitch independent of length. **Repitch** links pitch to speed. While Repitch follows tempo its tuning is calculated. Disable Follow Tempo to edit the speed manually.
- Changing the tempo stages one edit. Unlock affected tracks first. If audio would extend past the end, allow extension explicitly or adjust the end before retrying.

Live examples include `session set-timeline default_anchor beats`, `session set-timeline auto_match on`, `session set-timeline end_anchor time`, `session set-timeline section_anchor beats --section-id ID` and `session set-grid 120 4 4 --extend`. Inspect `get-session-state` and `get-region-properties` for the resulting settings. See [timing examples and limits](TIMELINE_TIMEBASE_PLAN.md).

### Cycle range

In the arrange view, hold Option (Alt on Windows/Linux) and press ↑ for taller rows, ↓ for shorter rows, ← for wider regions (zoom time in), or → for narrower regions (zoom time out). These use the same actions as the Rows and Time toolbar buttons and the live `zoom` command.

Option-scroll on macOS or Alt-scroll on Windows/Linux over the landscape arrange ruler or tracks uses the dominant scroll direction. Scroll up/down for taller/shorter rows, or left/right for wider/narrower regions. On a Mac trackpad with natural scrolling, these directions refer to finger movement. Horizontal scrolling zooms time around the pointer and disengages Follow when magnification changes. Vertical zoom preserves Follow. Without a modifier, horizontal scrolling pans through the visible time window and vertical scrolling moves through track rows. Plain scrolling follows the system scroll direction and never zooms. Horizontal pan stops at the song bounds and disengages Follow when it moves. Scrolling over the inspector stays within that panel. For row height use `zoom taller-rows`, `zoom shorter-rows`, or `set-viewport` for an exact height. For time zoom use `zoom wider-regions` or `zoom narrower-regions`. The trackpad supplies a pointer anchor and a continuous gesture amount to the same actions. For an exact time window use `set-viewport`.

The transport actions **Go to Cycle Start** (`seek --cycle-start`) and **Play from Cycle Start** (`play-from-cycle-start`) appear in the arrange toolbar. The first preserves play/pause, and the second starts or restarts playback immediately. Command-click the marked Cycle strip on macOS (Ctrl-click on Windows or Linux) to Go to Cycle Start. Both actions preserve Cycle bounds and enable state, and are unavailable without marks.

Metro Contact opens with Cycle off and no marks. Click a marked range in the landscape Cycle strip to toggle it and keep its bounds. Clicking empty space does nothing. Drag the middle of a marked range to move it or either edge to resize it. Both gestures preserve the current Cycle on/off setting. Drag from empty space to draw a new range and enable it on release. If the marks span the whole song, clear the range first to draw a replacement anywhere. The drag uses the current snap setting. Escape cancels the gesture. Plain clicks and drags leave play/pause unchanged and never seek to the pointer.

Live commands `move-cycle SECONDS` and `resize-cycle in|out SECONDS` accept `--snap` to use the same grid as the ruler. Move targets the new start and preserves duration at the song boundaries. Use `set-cycle-range START END` for exact bounds or append `--enabled true` to mark and enable in one call. Read `effective_snap` in session state and pending bounds with `get-interaction`.

Click a named arrangement section to launch it. While paused this locates immediately and stays paused. While playing, **Section Launch** chooses Immediate, Beat (a denominator beat), or Bar. A queued section is highlighted until playback reaches the next boundary, then plays from its exact start. Zoom and edit Snap do not affect launch timing. A second section click replaces the queue. Escape cancels a queued launch. A seek, pause, grid change, or launch-setting change cancels it. Section launches preserve Cycle and region selection. Video scene headers keep their mark-and-seek behavior.

Use `session launch-section ID`, `cancel-section-launch`, and `set-section-launch-quantization immediate|beat|bar`. Metro Contact opens with Bar and other previews default to Immediate. This preference lasts for the preview session. Read `section_launch_quantization` and `pending_section_launch` with `get-session-state`. Use `seek SECONDS`, `seek --bar N --beat N`, or `seek --section ID` to locate immediately while preserving play/pause. Use `set-cycle-section` to explicitly mark a section and locate to its start.
 For a custom range, place the playhead and press **I** for In and **O** for Out. Out is exclusive. Setting In first uses the end of the song until you set Out. **Shift+C** clears the range and turns Cycle off. Toggling Cycle off retains the marks. Enabling Cycle without marks creates a visible whole-song range. A preview configured to start with Cycle enabled also starts with the whole song marked. The ruler shows the marked span, and the window title shows its bounds and repeat status. An empty arrange click seeks on release and preserves play/pause. Cycle wraps when playback crosses Out. A seek before In plays the lead-in. A seek at or beyond Out continues to the song end with the range still enabled. The marks belong to the preview session.

The live session’s `get-session-state` response includes a read-only `cycle` field with start and exclusive end in frames and seconds and a repeat-enabled flag. The field is null when no range is marked.

Select one or more regions and click **Set Cycle to Selection** or press **C**. The cycle spans the earliest selected start through the latest selected end across all tracks, including any gaps. The audio feeder wraps at the nearest output sample to each bound. The picture follows the same fractional-frame period. Setting the range preserves the Cycle toggle. With no selected regions the button is disabled.

### Metro Contact

Metro Contact has 48 tracks, 4,194 regions and 11 sections across 180 bars at 120 BPM. The original preview plays 48 full-length stems. The editable edition schedules 87 short stereo samples using the same mixer for preview and export. Its initial six-minute float WAV matched the original preview's float WAV byte for byte. The existing processing is in the sound of those short samples. Each region owns its additional processing.

### Opening Metro Contact on macOS

After a native preview UI change, test and commit the change, push the working branch to the project's fork, then install the updated build and reopen Metro Contact for review. Keep one Metro Contact preview window open for the user. Use the installed launcher at `~/Music/Metro Contact - 120 BPM/Open Timeline.command`. It opens the editable arrangement paused. When asked to open an already running preview, bring that window forward. When asked to reopen, or after installing an updated executable, close the existing Metro Contact preview windows first (use the normal window close action), wait for them to exit, then run the launcher once. Check that exactly one preview process remains and that its window is visible. Include temporary Metro Contact test copies in this check and close test windows after verification. Leave other projects and render jobs running.

### Undo and redo

A completed region drag, including a multi-region move, creates one undo step. Undo and Redo appear immediately before Time −. Unavailable toolbar actions have dimmed labels and ignore clicks. Zoom and pan disable at their limits, Reset disables at the default viewport, and Expand requires a selected row in the current view. On macOS use Command-Z and Shift-Command-Z. On Windows and Linux use Ctrl-Z and Ctrl-Shift-Z (or Ctrl-Y). Undo and redo save the arrangement and update playback through the same path as a drag. A new committed edit clears redo. Selection, navigation and unsuccessful saves leave history intact. Each preview window starts with empty history.

### Live session commands

See the [AI command reference](AI_COMMANDS.md) for the complete inventory, connection behavior, inspector capabilities, and scope of each command.

Run the installed Metro Contact executable with the `session` subcommand from the editable arrangement folder. It connects to the open preview for that project, including when paused. It prints JSON on success and returns a nonzero exit status on failure.

```sh
cd "$HOME/Music/Metro Contact - 120 BPM/Editable Arrangement"
"./Metro Contact Preview" session get-session-state
"./Metro Contact Preview" session set-track-state --track-id foundation --solo true
"./Metro Contact Preview" session set-track-state --muted false --locked true
```

**Get session state** returns the preview PID, active arrangement track ID, selected region IDs, displayed playhead in frames and seconds, playing status, and each track’s ID, name and mute/solo/lock flags. Track selection and region selection are independent. Use the region IDs to look up the full region properties in `Arrangement.json`.

**Set track state** takes one or more explicit boolean values. Omitting `--track-id` targets the active arrangement track when the window handles the request. A successful reply includes the resolved track ID, resulting flags, and `changed`. All supplied flags form one saved, undoable edit through the header controls’ edit path. Repeating the same values returns `changed: false` and adds no history entry. Use `--locked false` to unlock explicitly. Region edits still respect track locks.

If more than one preview is open for the same project, add `--pid <preview_pid>` to the session command. The client ignores descriptors left by terminated processes. Hosts opt in through `PlayerOptions::session_dir` or `cli_preview_with_session`. The preview creates a temporary session directory beside the arrangement and handles authenticated loopback requests on the window’s event queue. The executable and the session server share one command definition. Run `session --help` for the full inventory and `session <command> --help` for arguments. Commands run on the preview window thread.

For example, `session set-grid 120 4 4` saves the tempo and meter. `session set-ruler bars_beats` and `session set-snap 1/16` set independent view preferences. `session set-cycle-bars 9 12` marks bars 9 through 12 inclusive, and `session set-cycle-enabled true` enables repeat. `session set-cycle-range 43 71` uses exact seconds.

Use `list-regions --track-id ID` to find region IDs, `select-regions ID ...` to replace the selection, and `get-region-properties` to read the actual regions and inspector actions. To apply a row, pass its index and label to `set-region-property`. Use `move-regions ANCHOR_ID SECONDS --snap` for a snapped group move. Region edits use the live save, lock and undo paths. The session also supports transport, section marks, track flags, history, view selection, zoom, inspector, and panel dimensions.

### Inspecting and controlling a running arrangement

| Command | Behavior |
| --- | --- |
| `get-visible-arrangement` | Reports the visible time interval, track or lane rows, partial rows, and inspector contents. A closed panel reports no contents. |
| `list-lanes --lane 3 --at 130` | Resolves a one-based packed lane at a time in seconds. Omit filters for all lanes, or use `--start` and `--end` for a half-open interval. Display-only clips have null region and track IDs. |
| `set-viewport START SPAN LANE` | Restores the normalized horizontal start and span and the logical row height from session readback. Manual positioning disengages Follow. |
| `set-scroll --first-row 3 --inspector 100` | Scrolls either panel independently. Inspector offset is in logical pixels. Returns applied visible state. |
| `get-interaction` | Reports a pending input or gesture, or null. Read commands can run during an edit. On a busy response retry after the user finishes. |
| `adjust-region-gain --db -1` | Adjusts each selected region relative to its own gain, in one undo step. |
| `set-region-voice false`, `set-region-ducking true`, `set-region-fade-curve equal_power` | Set absolute values on the whole selection. Repeating a setter preserves undo history. Other curves are linear, s_curve, and exponential. |
| `seek 43.010`, `navigate ACTION` | Seek in seconds at audio precision. Actions include previous_frame, next_frame, back_second, forward_second, previous, next, previous_scene, next_scene, home, and end. Frame steps pause. |
| `rename-track ID NAME` | Updates the track name. In the inspector, click the Track name, type its replacement, and press Enter. |
| `inspect-section ID`, `rename-section ID NAME`, `move-section-boundary ID SECONDS` | Inspect or edit a song section. Option-click (Alt-click) its timeline header to open the inspector. Click Name or Start s, type the replacement, and press Enter. Escape cancels. |
| `set-marker-source sections\|scenes` | Selects the marker row when both sources exist. Click the Sections or Scenes row label to switch. |
| `set-cycle-section ID_OR_NAME`, `set-cycle-scene NAME` | Copy an arrangement section or video scene into Cycle and seek to its start. The section command also accepts a scene name in projects with no arrangement sections. |

Arrangement sections use stable IDs and start times. Each ends at the next start or the project duration. A boundary edit updates both neighbors and the Metro Contact overview. Existing Cycle marks, regions, and video scenes keep their timing. Older Metro Contact arrangements acquire the original eleven sections on load and save them on the next project edit. The session exposes `arrangement_sections` and `video_scenes` separately. The legacy `sections` field prefers song sections, with scenes as its fallback.


### Track mute, solo and lock

Libraries identifies its track pool as **Track A1: Foundation**, using the one-based arrangement track order. Its speaker button stops the current sample preview. In Regions and Tracks the resizable header shows **A1 Foundation** when at least 75 logical pixels are available for the label, and **A1** below that threshold. The number is a display label. Live edits continue to target track IDs.

Editable track headers show **M**, **S**, and a padlock in the landscape timeline. Mute silences the track. Solo keeps all soloed arrangement tracks audible together, subject to their mute buttons. Muted voices also stop triggering ducking. Playback and export use the same settings. The Lanes view packs multiple instruments into a lane, so use Regions or Tracks to access individual headers.

Lock protects the regions on that track. They remain selectable and inspectable. Moving a group into or out of a locked track or editing a selection containing locked regions leaves the whole group in place. Lock does not affect sound. These buttons save with the arrangement, support Undo/Redo, and leave each region’s gain, pan and processing intact.

### Region inspector

On macOS and Windows, click a Master, Track, Region or Region Effects heading to collapse its card. Region shows the sample name or selection count. Gain, mute and pan stay at the top, with separate disclosures for source, placement, playback, pitch, fades and ducking. Sample Editor sits at the foot of a single region’s card. Region Effects has its own Add effect picker above the ordered chain. Opening a numeric value shows its full precision.

The inspector occupies a full-height column immediately left of Agent chat, or at the right window edge when chat is closed. The picture, transport, Arrange and lower editor share the same right edge. Expanding the Sample Editor temporarily reclaims the inspector column. On macOS and Windows its Master, Track and Region controls use React and write through the existing native edit commands. The Section and Packed Lane inspectors retain their native views. Click **Inspector** to hide or show it. Drag its left divider to resize it. The panel remembers its width while the window is open and hides automatically below 480 logical pixels.

The first arrangement track is active on open. In Lanes, selecting a numbered header shows the lane number, clip count, and a scrollable list of contributing arrangement tracks in project order. Membership follows region ownership, including when multiple tracks use the same sample. The Lanes inspector is read-only. Switch back to Regions to inspect the selected regions and active instrument. Editing the arrangement can change which clips occupy that row. The Track section shows the active track’s name and total region count. Click a named track header or an individual region to change the active track. A rectangle selection across tracks, clearing the region selection, or switching to Lanes preserves it. With regions selected, the Region section appears above Track and shows their source and gain. Different sources display **Multiple sources** and different gains display **Mixed**. The **−** and **+** buttons change each selected region by 1 dB relative to its own level. Click the gain value, type a number and press Enter to set all selected regions to that level. Escape cancels entry. Each completed gain adjustment updates playback and creates one undo step.

Scroll inside the inspector to edit the selected regions’ properties. Track details stay at the bottom. Click a value, type its replacement, then press Enter. Escape cancels. Each accepted edit is one undo step. Numeric edits set the same absolute value on each selected hit. Setting **Start s** puts them at the same time. Drag the group to preserve its spacing.

| Region setting | Inspector behavior |
| --- | --- |
| Sample | Choose a loaded project sample or enter its exact media key. |
| Placement | Edit start, anchor, length, source offset, playback and tempo matching. Transpose (st) and Fine Tune (¢) control pitch independently in Stretch and share Rate × in manual Repitch. |
| Stereo and fades | Edit pan (−1 to 1), fade-in and fade-out seconds. Click Fade curve to cycle the four shapes. |
| Voice and ducking | Toggle voice or ducking. Enabling ducking across the selection exposes depth, attack, hold, release, and merge gap. |
| Ordered effects | Click **+** beside stereo width, high-pass, low-pass, low shelf, high shelf, bell EQ, compressor, or LUFS normalization. Each numbered instance exposes its parameters, order, and removal. With a mixed selection, a slot exposes parameters when every selected region has the same effect type at that position. Adding always appends to each region’s own chain. |

The feeder applies edits as it mixes subsequent playback blocks. Source, trim and rate changes update the source waveform in the arrange views. The waveform depicts the source interval before effects. Processing-heavy changes can take time to prepare.

### Selecting and moving samples

In landscape Regions view, click a hit to select it. Shift-click, Command-click or Control-click toggles individual hits, including hits on different tracks. The selection is highlighted and its size appears in the window title. Drag a selected hit horizontally to change its start time, or onto another instrument row to move it between tracks. A vertical-only drag keeps the original time. A group retains its relative track spacing and stops at the first or last track. Each hit keeps its effective sample and processing. Undo and Redo restore the exact track, start time, order and region properties for every moved hit. Shift + Option/Alt + Up or Down adjusts every selected hit by +1 or −1 dB, preserving their relative levels. Undo reverses the whole adjustment. Dropping commits the move and preserves the spacing between hits. Dragging clamps the group at the project edges. Clicking empty arrange space clears selection and seeks on release. Drag from empty arrange space to select every region the rectangle touches across visible tracks. Shift-drag adds to the selection and can start on a region. Option-drag (Alt-drag on Windows/Linux) duplicates the region or selected group at the drop position. The originals stay in place. Dragging from empty space still selects a rectangle. In Arrange, Command-C and Command-V (Ctrl-C and Ctrl-V on Windows/Linux) copy whole selected regions and paste at the playhead. Escape cancels a rectangle. The ruler still supports scrubbing.

The demo saves each completed edit to `Arrangement.json`. Reopening the preview or running its `audio render` command reads the saved arrangement. Playback picks up the move for newly mixed audio after the device queue. In the demo each open preview also publishes `Selected regions-<pid>.json` beside its arrangement. Each entry includes region ID, track ID, track name, source, start and duration. The file is removed on normal exit. A tool targeting a running preview should use its process ID.

## Ableton Live Warp Marker proof of concept

`~/Music/Metro Contact Warp Test Project/Metro Contact Warp Test.als` is a separate test Set for Ableton Live 12 Lite 12.4.16. It uses the source of arrangement region `metro-air-0009` (`21 Metro air 01.wav`) with a test warp map that fits the 3.7-second recording into two bars at 120 BPM. The sample copy is byte-identical to the original. The test uses new clip timing and does not reproduce the region's existing rate or mix settings.

1. Decompress the installed Live application's `Builtin/Templates/DefaultLiveSet.als` with gzip. Use its empty audio track, 120 BPM tempo and 4/4 meter. Take a warped Arrangement `AudioClip` element and the root schema attributes from the installed `Chuck Sutton - Patience (Live 12 Lite Demo).als`. The template and demo are under `Ableton Live 12 Lite.app/Contents/App-Resources`, with the demo in `Core Library/Lessons/Demo Songs`.
2. Insert the clip under `LiveSet/Tracks/AudioTrack/DeviceChain/MainSequencer/Sample/ArrangerAutomation/Events`. Set its Arrangement `Time` and `CurrentStart` to 0 and `CurrentEnd` to 8 beats. Set the internal start to 0 and the loop end and out marker to 8, with looping off. Set `IsWarped` to true, `WarpMode` to 4 (Complex), and `MarkersGenerated` to true.
3. Replace the donor clip's `WarpMarkers` with these source-second to clip-beat anchors. Allocate marker IDs from the Set's `NextPointeeId` and advance that counter past the new IDs.

   ```xml
   <WarpMarkers>
     <WarpMarker Id="22182" SecTime="0" BeatTime="0" />
     <WarpMarker Id="22183" SecTime="1.85" BeatTime="3.5" />
     <WarpMarker Id="22184" SecTime="3.7" BeatTime="8" />
   </WarpMarkers>
   ```

4. Copy the WAV to `Samples/Imported/21 Metro air 01.wav` beside the Set. Set `SampleRef/FileRef` to the project-relative path and absolute path, with `RelativePathType=3`, `Type=1`, and empty `LivePackName` and `LivePackId`. Set the actual byte count (1,305,404), modification time, source frame count (163,170), and sample rate (44,100). The test used `OriginalCrc=0` and `SamplesToAutoWarp=0`. Create the `Ableton Project Info` directory in the project folder. The initial attempt kept the donor's `Type=2` and lacked that directory. Live opened the Set with the sample offline. The final combination resolved the WAV.
5. Serialize the XML as UTF-8, gzip it back to `.als`, and open the Set in Live. Double-click the clip in Arrangement View to inspect the Warp controls.

The Warp Markers were written into the `.als`. Live generated `21 Metro air 01.wav.asd` beside the sample after loading it. This test did not write an `.asd` or add metadata to the WAV.

Live reported Warp enabled in Complex mode and the clip spanning `1.1.1` through `3.1.1`. Dragging the middle marker moved it from `1.4.3` to bar 2. Undo restored `1.4.3`. This verifies marker editing in the tested Live version. It does not establish compatibility across versions or implement an exporter in Metro Contact.

## Library file metadata

In Libraries, each sample row shows a short file summary. BPM and key here are embedded tags. The `bpm:` search filter also accepts attached tempo values and, in their absence and without a BPM tag, the tempo calculated from Apple loop beat count and duration. Library rows report metadata progress. Open a library and choose **… → Refresh library** to update its index. The corresponding live actions are `refresh-library`, `list-libraries`, `get-library-sample-metadata`, and `get-library-sample-analysis`. Use `get-library-analysis-capabilities` for the supported and reserved families. Each automatically indexed file has independent metadata and waveform analysis status. See [portable projects](PROJECTS.md#library-file-metadata) for field meanings.

## Project Media

In landscape, Libraries and Project Media share a full-height column on the left. On macOS and Windows the Sample Editor shows the plug-in chain in the lower pane’s left column. The waveform, automation and horizontal parameter controls sit to its right. Source, plug-in, automation and render settings are in the top row beside Expand. Source/Take audition, Play/Stop, Render and Apply stay in the footer. A short split gives the waveform all the space above the footer. Drag the divider taller to reveal the automation grid and horizontal controls together. Narrow windows group those actions into one menu. The Arrange inspector stays independent. The picture, transport and Arrange fit between Media and Agent. Drag the right edge of Media to resize it independently of Agent. The width is saved on this machine and temporarily limited in narrow windows. Live sessions use `set-layout --library-width PX` and read `get-session-state.layout`. On macOS and Windows the two media tabs share a React sidebar. Libraries and Project Media virtualize list and grid rows. Rust supplies the visible inventory and handles search, audition and edits. Sample Editor presents the native processing and plug-in commands. Waveforms, detailed analysis and matching views, corpus tools and Arrange still draw natively. Only results for the current query and folder are shown. The **Media** folder icon toggles the panel. Click the panel or open Media to focus it. Up and Down highlight the previous or next file in catalog order in either layout. Enter opens Used in and Escape returns to the catalog. In Used in, Up and Down inspect adjacent files. The speaker toggle auditions each newly highlighted, available sample. These keys leave the song transport alone. Agents can perform the same navigation with `browse-project-media next` or `previous`, and read the highlighted sample and browser keyboard focus with `list-project-media`. Its list/grid buttons and independent scrolling work like the web media browser. Each sample shows its key, duration, sample rate and the names of its arrangement tracks. Unused files stay in the inventory. Missing references appear first, with their keys and track usage intact. The preview skips their unavailable audio. Restore the same filename in `Samples/` and reopen, or assign an available source through the region inspector. Export still rejects missing references.

Search Project Media by sample key or track name with `session set-project-media --query "kick"`. Arrow keys browse matches. The query and matching keys are returned alongside the full inventory by `session list-project-media`. In Libraries, select Any Type, Folders or Files in the search field (`session set-library-browser true --query "kick" --kind files`). Read `kind` with `get-library-browser`. Clear the search to browse all types without losing the filter for the next search. Both search fields are available in the macOS and Windows webview.

`session list-project-media` reads the same inventory, including stable track IDs and per-track region counts, even with the panel closed. `session set-project-media --open true --layout grid --scroll 0` controls the view. These are session view settings. Opening or browsing does not edit the song. Disk contents are loaded at startup and arrangement edits update usage live. External libraries and Roll are outside this browser.

Click a sample name to open **Used in**. Tracks start expanded. Placements are ordered by start time. With a musical grid, each placement shows both elapsed seconds and musical time. The current ruler is on the brighter first line. Musical starts use bar.beat and any remaining ticks (960 ticks per quarter note). Musical lengths use the song meter’s beat unit. Projects without a musical grid show seconds alone. The live media readback includes both labels and the numerical values. Click a placement to select and reveal it, show its inspector, and hear its region processing in isolation. Locate playhead optionally seeks to the exact start while preserving play/pause. It defaults off. Shift-click selects a contiguous range in list order across expanded tracks. Command-click (Ctrl-click on Windows and Linux) toggles individual placements. Combine the modifiers to add a range. Modified clicks update the arrange selection and inspector without seeking or starting an audition. Back restores the list or grid and its scroll position.

Click the audio icon to audition the original sample once, or click it again to stop. Starting another audition replaces the previous one. **Auto-preview** defaults off and enables audition when opening a file. Missing files can be inspected but cannot be auditioned. Source auditions bypass region processing. Region auditions apply its trim, rate, mix and effects without other tracks. Neither type changes Cycle or export.

Agents can use `inspect-project-media [KEY]`, `list-regions --sample-key KEY`, `set-media-track-expanded TRACK_ID BOOL`, `reveal-region ID [--selection MODE] [--audition] [--locate]`, `set-media-locate-region BOOL`, `audition-project-media [KEY]`, and `set-media-auto-preview BOOL`. Omit KEY from inspect to go back, or from audition to stop. Read browser state and visible placement IDs from `list-project-media`.

The track menu and Libraries → Selected track pool share **Roll source**. Read it with
`get-track-roll-source TRACK` and set it with `set-track-roll-state --track TRACK '{"action":"source","source":"assigned-pool"}'`
or `set-track-roll-state --track TRACK '{"action":"source","source":"original-library-folder"}'`. Setting the source is undoable and leaves
the sounds and pool assignment unchanged. The dice and `roll-regions` use the same setting.

In the track header menu, **Similarity Filters → Character** limits Roll to acoustically close
alternatives in its current source. It starts off. Attack, decay and timbre determine the ranking.
Roll picks from the closest quarter of analyzed alternatives, up to eight. Repeated placements
of one asset share the same replacement. Filename requires a shared instrument word when recognized, otherwise a shared filename word. Tags requires a shared descriptive tag. **Family** strips recognized trailing roles, take numbers and BPM suffixes from filenames. For example, Digging Deep Beat 01 and Digging Deep Synth Bass 02 share a family. A generic Kick 01 has no inferred family. **Folder Name** matches the immediate library folder case-insensitively, so Pack A/Kicks and Pack B/Kicks match. Use Assigned pool with both packs included for cross-pack matches. Each sample’s library folder keeps the search in the original directory. All checked text filters must match before ranking. Missing required information or an empty match leaves the track unchanged.

Library search and Agent project asset rows separate `metadata` (authored tags), `measurements` (audio properties) and `derived` (inferred features). Project assets also include file properties and additional pitch, spectral and level measurements when available. Family and folder use the same rules as Roll. Cached whole-file measurements include maximum frame loudness in dB (distinct from integrated LUFS), spectral centroid, flatness and voiced frame fraction. The highest-energy band is reported in Hz when a cached profile exists. See [derived library features](LIBRARY_MATCHES.md#derived-library-features) for storage and invalidation. For eligible whole 4/4 loops, `rhythm.accents` contains one string of sixteen digits per bar (0–9), up to 16 bars. These compress Roll’s groove scores, which subtract the loop’s energy floor. Strongest positions are one-based across the displayed bars before digit rounding. Active steps reach at least 25% of the matching scale. Longer loops report `complete: false` and point to `analyze_rhythm_grid`. Missing analysis is omitted.

All eligible project loops and the first five eligible library loops of up to 16 bars with cached profiles on each search results page also include `band_accents` and the dominant band. Low covers frequencies below 160 Hz, mid covers 160 Hz to below 4 kHz and high covers 4 kHz and up. These strings follow the same beat origin and share a peak across all three bands without subtracting the floor. Zero can mean very quiet. For precise levels or other candidates, use `analyze_rhythm_grid` with bands enabled. It weights partial frames at grid boundaries and measures energy relative to the peak without subtracting the floor.

**Similarity Filters → Track Name** is optional. Roll reads each track’s current name, even in a group. Foundation Kick matches Kick or BD, Closed Hats matches closed hi-hats, and Vocal Chops requires a chop label. Known sound names use the bundled English vocabulary and aliases. Other names match literal words across the filename and immediate folder, including Unicode text. Numbers are ignored. Existing whole-file auto tags can identify an otherwise unlabelled sound. No new analysis runs. If there is no match, Roll stops. Use `set-track-roll-state --track TRACK '{"action":"filter","filter":"track-name","enabled":true}'` and read `get-track-roll-source TRACK`.

**Similarity Filters → Rhythm** is off by default. It ranks indexed whole loops by sixteenth-note accents. With Character enabled too, each contributes half the score. Each Roll compares against the current sample and stays inside the selected source. A missing loop tempo or empty candidate set stops the operation. Use `set-track-roll-state --track TRACK '{"action":"filter","filter":"rhythm","enabled":true}'`
to toggle the filter and `get-track-roll-source TRACK` to read its state.

Click M, S or Lock on any selected header to switch the whole selection on, or off if all are on. Click the dice or choose **Roll N selected tracks** to roll all their regions in a single undo step. Each track keeps its own filters and pool. If any track is locked, empty or lacks a replacement, review the affected tracks grouped by reason. Choose **Roll N Tracks** to apply only the eligible tracks together, or **Cancel** to leave everything unchanged. If none qualify, the song and undo history stay unchanged. Outside the selection the buttons still act on that row alone. Use `set-track-state --selected --muted true` or `roll-tracks A B` in a live session. Add `--skip-affected` to allow partial success and read the `skipped` array. By default the command ignores empty tracks and requires every populated track to succeed. Check `get-visible-arrangement` for the dice target IDs and busy states.

**Similarity Filters** shows a dash for a mixed selection. Click a mixed filter to enable it for all selected tracks. Click a checked filter to disable it for all. **Reset All Filters** clears similarity and tag restrictions in one undo step, preserving the Roll source, pool assignments, semantic strength and description. Automatic tags apply across the selection. Edit advanced fields on one track at a time. Use `set-track-roll-state` with `reset-filters` or `auto-tags` and inspect each track with `get-track-roll-source`.

**Analyze Sample** computes missing Character or Semantic measurements only for the indicated reference and retries the original Roll. **Disable Filter** changes the indicated track without rolling. Cancel leaves the project alone. In a live session, run `analyze-roll-source ASSET_ID character` or `analyze-roll-source ASSET_ID semantic`, check `get-roll-analysis`, then retry. These local results follow the audio content and analysis version. Library indexing is separate.

Roll shares up to 512 MiB of measurements across requests, including semantic descriptions. The first deliberate Roll with a new description can encode its text. Background preparation never runs model inference or measures missing audio. Each track result includes `measurement_cache` hits, misses and estimated resident bytes. Rankings always use the current reference and eligible candidates.

**File → Clean Up Project…** lists unused copies created by Roll with a recorded SHA-256 digest. Review the names and sizes before removing them from Project Media. Imports, older files without proof of ownership, rendered takes, unlisted files and changed files are protected. Matching content alone never authorizes removal.

Cleanup supports Undo and Redo while the project stays open. At normal close or project switch, fframes checks the saved document and file identities again. Only verified copies still outside the project go to system Trash. This includes newly created Roll copies left behind by Undo. If verification or recycling fails, the files stay on disk. Emptying system Trash is separate. Crashes can leave unlisted files, which are never swept automatically.

Run `session clean-up-project` to review the files, total bytes, protected unused count and review token. Use `session --session-id ID clean-up-project --confirm REVIEW` after review, then inspect `list-project-media`. Changes to the document or eligible files invalidate the review.

After a successful single-track or multi-track Roll, the player can prepare one repeat in memory for up to 30 seconds. Only a matching explicit Roll can apply it. Changing the target, project, pool or relevant index can discard that work. Groups of up to 128 tracks share one worker and one audio budget. Larger groups roll on demand. A repeat must match the track order and skip policy. Previously skipped tracks are checked again and the same review applies. File publication, undo and playback changes still happen on demand.

While a Roll is being prepared, further clicks on the track dice are ignored. After 150 ms the active track shows a spinner in place of its dice. In live session readback, its visible row reports `roll.busy`. After a successful Roll each changed track shows a checkmark for 550 ms and reports `roll.succeeded` during that interval. The button remains clickable. Concurrent `roll-regions` commands still return the existing busy warning.

If the saved pool has no matching local approval, checking a folder in Libraries offers to replace the selected song or track pool with just that folder. Cancel keeps the saved assignment. An ordinary checkbox edit preserves other folders in an approved pool.

### How repeat Rolls choose a reference

After a Roll replaces kick A with kick B, the next Character comparison uses kick B. Selecting a track or changing a filter does not start analysis. Roll can reuse measurements while the indexed file and database revisions match. A prepared replacement still has to pass the current project, pool, approval and file checks before it can be used.

## Internal model

A track identifies an instrument, a lane is a display row, and a stem is a rendered audio file. A `SampleRegion` is a playable placement with a stable project-wide ID, a start and a duration in seconds. A `PreviewRegionLane` can still supply display-only ranges. A scene or section has a start and end. A marker denotes a point.

Hosts opt in with `Video::sample_arrangement`. Each lane groups regions. Each region owns its media-provider key and its own `TrackMix`, including source offset, playback rate, fades, gain, pan and ordered effects. Preview and export resolve the same placements alongside ordinary project and scene audio. A future library can map user-selected assets onto these source keys. The stable region ID survives changing the source.

`Video::region_selection_changed` supplies the current arrangement and the exact set of selected IDs for a host or AI client. `Video::save_sample_arrangement` accepts or rejects the edit before the player applies it. The demo saves atomically and checks for intervening writes. Hosts using the default callback keep edits for the preview session. The feeder moves already prepared audio between output blocks and keeps the device callback free of file I/O. The native drag gesture edits track assignment and start time in one history step. The inspector edits the same region properties exposed to the host. The live session commands above operate on the same arrangement and transport.

### Project integration and migration

Implement `Video::preview_region_lanes()` and/or `Video::preview_stem_lanes()`. Existing projects that implement neither use Lanes. For projects using the earlier prototype, add a required `track_id` field to each lane literal. Assign the ID once per instrument and reuse it across both views. Display order follows the project's lane list. Labels, filenames and order can change without losing the association.

```rust
PreviewStemLane { track_id: "foundation".into(), name: "Kick", file: "01 Foundation.flac" }
```

Use the same `"foundation".into()` on the corresponding region lane. Duplicate IDs within one mode produce a startup error identifying the mode and ID. The audio map still determines the actual mix. Stem waveforms follow resolved placements of the named file; track identity alone does not isolate audio from a shared source.

### State and rendering

The app owns the studio session. Its `TimelineViewState` holds selection, mode, Follow, expansion, first visible lane, viewport and divider preferences. Each `TimelineLane` groups an optional track ID, label and displayed clips. Selection survives visiting Lanes or a custom view where the instrument is absent. Packed lanes have no instrument ID.

The app handles keyboard focus and drags. Input updates the shared state, then layout derives screen rectangles from it. The app advances Follow before presentation. The presenter owns window resources and the derived layout; playback owns the playhead and loop bounds.

### Verification

The pre-refactor baseline passed 30 native-player tests. All 33 native-player release tests passed after migration. Coverage includes shared files and labels, duplicate IDs in either custom mode, cross-view selection, resizing, header hit testing, cached rendering, waveform clipping, viewport paging and manual-pan cancellation. Metro Contact was rebuilt using 24 matching IDs in each custom view and launched on macOS. The live input smoke check exercised view switching, header selection, expansion, both dividers, zoom, Follow and playback. Automated layout tests verify the resulting selection and geometry; the host did not grant screen-capture access for a screenshot comparison.

## Planned

Dragging region edges to trim is a potential future feature.

## Unresolved issues

- [ ] Identify the source of an intermittent sharp click heard during playback and while idle. The user also heard it while watching Netflix and suspects Chrome. The cause remains unconfirmed. Metro Contact was paused during a subsequent check and sends silence while paused. If the issue recurs, check whether it persists with the preview closed. For clicks reproducible in Metro Contact, compare the passage with an offline render and record underruns with their timeline positions.

## Library matching

See [Find matching library files and hits](LIBRARY_MATCHES.md) for region source matching, interval audition and direct session commands.

See [Inspect a library sound](LIBRARY_INSPECTION.md) for file, hit and range inspection, live requests and audition.

## Optional library corpus operations

The Libraries menu opens [Corpus tools](CORPUS_TOOLS.md). Its dataset and model operations are also available through the live session.

## Offline audio processing

[Audio processing jobs](AUDIO_PROCESSING.md) can audition a selected source interval and explicitly import or apply the resulting audio. Groove application creates editable regions in a single undo step.

## Sample Editor

Open a library sample or a Project Media detail through **… → Open in Sample Editor**. The popup uses the platform menu on macOS and Windows. Find Matches opens the results in Libraries. Use `set-media-tab editor` to return to the retained sound, or `set-audio-processing-browser true --input JSON` to choose a source. Read `get-project.media_pane.left_tab` and `get-project.sample_editor` to see what the user opened. Processing previews leave the source and arrangement unchanged.

On macOS and Windows, Add plug-in, Change plug-in and Add effect open a native menu at the button. Browse Built-in, Audio Units or VST3, or choose Search Plug-ins to find a name across installed formats.

The Libraries pool ellipsis opens a native dropdown on macOS and Windows. Dismissing it preserves the folder, selection and scroll position. Roll source choices appear for a track target, with the current choice checked.

On macOS and Windows, **Track → Roll Selected Tracks** rolls whole tracks. **Region → Roll Selected Regions** requires a selection on one unlocked track. Right-click a region to open the same Region menu. Clicking a member of the selection keeps the group. For one region, use **Inspect Source…**, **Open in Sample Editor…**, or **Find Similar → Entire Source File…** or **Hit at Region Start…**. Track deletion and **Track Sample Libraries…** are in Track. The header menu groups roll settings under **Roll Source**, **Track Libraries** and **Similarity Filters**. Track Libraries is disabled when any targeted track uses Each sample’s library folder. Choose Assigned pool to use the saved assignments again.

In Regions and Tracks, the track-header ellipsis opens a native menu on macOS and Windows. Shift-select headers and open **… → Track Libraries → Use only this folder** on a selected track to assign the same Roll folder to the group. The submenu shows the target count. Partial coverage is marked ◐. Folder changes and Use Song Pool activate Assigned pool. Roll source and similarity filter toggles also apply across the selection. One locked track blocks the group edit. Undo restores all assignments together. The Libraries browser keeps its own target. Use `set-track-roll-state --track A --track B '{"action":"only","folder":{"library":"pack","path":"Drums"}}'` and inspect each track with `get-library-pool --track A` and `get-track-roll-source A`. The dice remains a separate one-click Roll action. A checkmark means the folder is included. Roll skips the current sample and identical copies. Tempo-following regions require a recognized 4/4 loop long enough for the region. When no replacement qualifies, Arrange briefly shows the reason and the session reports it in `last_edit_error`. Packed Lanes has no track menu.

Click the track name in Regions or Tracks to select that track and replace the region selection. With Cycle off this selects every region on the track. With Cycle on this selects any region sharing time with the marked range, including a region spanning the entire range. Touching only an endpoint does not count. Packed lane headers retain lane selection. The live equivalent is `select-track-regions TRACK`.

**Reverse** beside **Rate ×** plays the placed source interval backwards before the ordered effects. Start, duration, offset and rate stay fixed. Fades remain at their timeline edges. A region extending past the source plays its padded silence first when reversed. Track Mute and Solo apply normally. Use `set-region-reverse true|false` on one or more selected regions. Undo and Redo use arrangement history.

**Mute** in the region inspector affects only the selected regions. A mixed selection shows **Mixed**. Clicking it mutes all selected regions together. Track mute and solo remain independent, so unmuting a track leaves individually muted regions silent. Muted voice regions do not trigger ducking. Use `set-region-mute true|false` for the same undoable edit from a live session.

### Live mix visualizer

Songs open with the **Strings** visualizer above Arrange. On macOS and Windows, choose **View → Preview → Picture, Strings or Rings**. The checkmark identifies the active preview. Other platforms expose these choices in the Arrange toolbar. The preview fills the space above Arrange without a separate toolbar. **Picture** restores the project picture. Choose **Rings** for the master mix display. Bass expands the rings, mids bend them, and highs add ripples. Two first-order filters at 180 Hz and 2.5 kHz split the stereo output into three approximate bands. The player measures their RMS level per device buffer, with a 120 ms release. It taps the playing song after master processing and before separate sample auditions. The drawing uses a cached Skia shader on the active presenter, including its CPU fallback. This session-only view leaves the project and video export unchanged.

Use `set-mix-visualizer true|false` on a live session and read `get-session-state.mix_visualizer` for the mode, current low/mid/high levels, and whether the presenter is GPU-backed.

**Strings** switches the live visualizer to one vertical string per arrangement track, ordered A1, A2, and so on from left to right. An audible region excites its track's string according to its processed stereo peak before master gain and limiting. Overlapping hits use the strongest region contribution. Silent tracks remain visible. **Rings** returns to the master mix display. These controls affect only the current preview.

Use `set-mix-visualizer true --style strings` or `--style rings`. The session reports `mix_visualizer.style` and, in Strings, `track_peaks` keyed by track ID. The three-band `levels` readout belongs to Rings.

The native transport groups **Regions**, **Tracks** and **Lanes** as icon tabs on one muted strip. Regions shows clip blocks, Tracks shows stacked rows, and Lanes shows staggered lines. Hover or keyboard-focus a tab to see its name. Only the selected tab has a fill and outline. Tab enters the group at the selected view, Left and Right move focus within the group, and Space or Enter selects the focused view. The folder (Media), right panel (Inspector), and speech bubble (Agent) toggle independently. Repeat toggles Cycle, the diagonal arrows expand the preview, and the corners toggle full screen. The floating playback toolbar draws Cycle and Full screen at the same 20-point icon size as Back and Forward. Full screen has a plain idle appearance, and Cycle highlights while enabled. Its full-screen icon changes to inward corners when active. Hover to see a label. With the Arrange window focused, Tab or Shift+Tab moves through enabled toolbar controls, Enter or Space activates one, and Escape releases toolbar focus. An active edit or queued launch consumes Escape first. With no interaction to cancel, Escape exits full screen, then returns from Focus to Arrange on a separate press. In windowed Arrange it leaves the window open. The macOS and Windows **View** menu provides the same named controls with native checked and disabled states. Live session commands remain unchanged. Read the keyboard target in `get-session-state.toolbar_focus`.

**Agent** opens the chat sidebar to the right of the picture. The arrangement retains its full width. Agent is independent of Media and Inspector. It starts closed and does not change the project or undo history. Use `set-agent-pane true|false` and read `get-session-state.agent_pane_open`.

Expand **Worked for…** in Agent to inspect earlier searches, metadata checks and edits. Expand a group for ten results at a time, click a sample for its current audition options, or follow a placed region to its current location. **View JSON** shows the saved fields. The command `get-agent-activity` and the Plan and Edit tool `get_agent_activity` read the same evidence on demand. Search rank is the original result order. It doesn’t establish a preference or listening check.

New turns store bounded, sanitized details beside the transcript in `AgentActivity/` (2 MiB per turn, 25 MiB per project, oldest details expire first). Copying the project directory includes sample names, relative library paths and tags. Earlier conversations and missing records retain the basic tool list. Active turns show live tool names until the worker finishes writing the details.

In **Strings**, click a string or its base to select its track with the same Cycle rules as the track header. A dot below the active track follows arrangement selection, including while paused. Clicking a string in packed Lanes opens Regions to reveal the actual track. The existing `select-track-regions TRACK` command follows the same rule; `get-session-state.active_track_id` identifies the highlighted string.

In Strings, **⌘-click** toggles track solo and **Option-click** toggles track mute on macOS. On Windows and Linux use **Ctrl-click** and **Alt-click**. These use the track header controls, keep the active track and region selection, and support undo. Live clients can use `set-track-state --track-id ID --solo BOOL` or `--muted BOOL`.

String markers use color, shape and position: an off-white dot below marks the selected track, a red square below the dot marks track mute, and a yellow triangle below the square marks solo. Mute and solo occupy separate rows and can both be visible while playing or paused. The flags and active track come directly from `get-session-state`.

Strings shows the selected track number and name on the left and its sample at the playhead on the right. Hovering another string temporarily shows that track instead. Leaving it restores the current selection. In gaps the label holds the last region’s sample on that track. Before the first region it is blank. Seeking or cycling resolves the label at the new position. For overlaps the newest start is shown, followed by +N for the other regions. Hovering leaves selection and playback unchanged. Inspect the same information with `get-track-string-info TRACK`.

## Arrange menus

On macOS and Windows, project windows group Arrange actions into **Edit**, **Cycle**, **Track**, **Region**, **View**, and **Analyze** popups above the ruler. Ruler and Snap stay visible beside them. Media and Agent (chat) sit beside Cycle in the transport row when there is room. The track-header, inspector and lane-view buttons sit at the right of the same row when there is room. In narrow windows they get a separate row so the controls remain reachable. The native menu bar also has a **Region** menu and groups **Cycle**, **Sections**, and **Analyze** under **Arrange**. Use Tab and Enter to open a focused toolbar menu. Existing shortcuts and session commands use the same actions. Standalone previews and platforms without native menus keep the inline controls.

## Arrange panels

Use **Track Headers** (the left panel icon next to **Inspector**) to hide or show the left track column. Showing it again restores its width. The matching controls are in **View** and the live session commands are `set-track-headers BOOL` and `set-inspector BOOL`. Edit chat can call `set_track_headers` and `set_inspector`. Both chat modes can read `track_headers_visible` and `inspector_visible` with `get_session_state`.

## Agent sidebar

In landscape view, Agent opens a full-height column on the right. Arrange, transport and the Inspector fit to its left. Click **Agent** to toggle the sidebar, or use `set-agent-pane BOOL` and check `get-session-state.agent_pane_open` in a live session.

In Arrange, mark the source with Cycle and click **Copy Cycle Range**. Cycle may be off. Locate the playhead and click **Paste at Playhead** to add editable regions on their original tracks. Regions crossing an edge are trimmed. Existing destination material stays in place. Copy leaves history unchanged, and a single Undo removes the paste and restores the project length. Use `copy-cycle-range` and `paste-at-playhead` for the same controls through the live session.

**Delete Selected Tracks** is in Track, the track header … menu and the Arrange actions. Click a header and press Delete or Backspace to remove the selected tracks. Empty tracks go immediately. Otherwise confirm the total number of regions, including those outside Cycle. A locked track blocks the whole group. Project Media stays available and one Undo restores the tracks, regions, mixer settings and pool assignments. Live sessions use `select-tracks` followed by `delete-selected-tracks`, adding `--confirm-regions N` for populated tracks.

**Delete Selected Regions** (Delete or Backspace with region focus in Arrange) removes the selected placements and leaves their samples in Project Media. A locked track in the selection prevents the entire deletion. One Undo restores all removed placements. Use `delete-selected-regions` in the live session.

**Duplicate Selected Regions** (Command-D on macOS, Ctrl-D on Windows/Linux) repeats the selection immediately after its last region ends. The copies keep their tracks and spacing, become selected, and leave the clipboard unchanged. Undo removes the group in one step. Use `duplicate-selected-regions` in the live session.

**Select All Regions** (Cmd+A on macOS, Ctrl+A on Windows/Linux) selects every region in Arrange, including offscreen and locked tracks. It leaves Cycle, playback and track locks alone. Text selection takes priority in chat. Use `select-all-regions` in the session or `select_all_regions` in Edit chat.

**Select Regions in Cycle** selects any region touching the interior of the marked span across all tracks. **Copy Selected Regions** keeps those placements whole, including tails outside Cycle. Paste aligns the earliest selected start to the playhead. Use `select-regions-in-cycle` and `copy-selected-regions` in the live session. Selection and copy do not add undo entries.

**Track → Add Audio Track** adds one track. **Add Audio Tracks…** accepts a count, with Enter to confirm and Escape to cancel. Batch creation is one undo step.

Agent chat uses the same capture and paste operations with an independent clipboard scoped to the turn. Specify whole bars or exact seconds for the source and destination. The Agent can paste without changing the user's playhead, Cycle or clipboard.

Open **Agent** beside Media in the native landscape workspace. The local Codex or Claude CLI uses its existing login. Choose a model in the composer, type a message and press Enter. Shift+Enter inserts a line break. Messages sent while busy are queued. Stop discards the current draft and pauses subsequent work. Plan is read-only until Implement starts a new turn.

The model menu groups Codex and Claude choices. Both offer a provider default and a custom model ID. The player reads the local Codex model catalog at startup. Select a listed model for its reasoning options and supported speeds. Standard and Default omit overrides. Fast and Ultrafast may use more credits. Claude uses the installed Claude CLI and its own login. Support for aliases and effort levels depends on the CLI and account.

The project remembers the selection. Switching models clears effort and speed overrides. Queued messages and plan implementations retain the original request settings. Use `get-agent-chat` to inspect `models`, `history.composer` and each turn’s `requested` snapshot. For example, when listed, `set-agent-composer --provider codex --model gpt-6.2-sol --effort low --speed fast` changes the sidebar. Use `set-agent-composer --provider claude --model sonnet` to switch. Direct `send-agent-message` takes its own flags.

Sample and folder chips in Agent replies come from tool results. Hover or focus for details, or click to keep the card open. Audition is explicit. Show in Libraries uses the registered library and relative path. Used in Project opens the matching asset’s region list. A plain filename in an older reply has no recorded identity and stays plain.

Use `@selected`, a track such as `@A1`, and `@cycle` to capture the current region IDs, track ID, and marked seconds when sending. A reference survives later selection changes. Changed or removed targets can cause the edit to be refused. Each completed edit is one project undo step. The transcript and queue are saved in AgentChat.json beside Project.json. Opening a project never automatically resumes its pending messages.

The first provider tools read track/section state and pages of regions. They adjust relative gain and set absolute region gain, pan, rate, start, duration, source offset, fades, mute, or reverse. Writes are staged on a private copy until provider completion. The local CLI sends the request and relevant song context to its configured provider. Audio files are not sent by these tools. See the [command inventory](AI_COMMANDS.md) for direct live access.

### Use library samples in Agent chat

Ask the agent to place hits on an empty track using the song pool. The agent can search the pool, import its choices into Project Media, and place editable regions at exact seconds or quarter-note offsets. A turn commits as one edit. Undo removes newly added asset references along with the hits, and Redo restores the same samples and region IDs.

Type `@` and choose `@library:` to browse registered packs. Type part of a folder name to filter, or use the arrow beside a pack to browse its children. Selecting a result inserts a quoted, qualified folder name. The message captures the library ID and relative folder. That choice scopes the request and leaves the track assignment untouched. To persist an assignment, ask explicitly or use the Libraries pool controls. For manual placement, drag a library sample row onto an unlocked Arrange track. The drop follows the region Snap setting and reuses an existing import of the same library sample. You can also import from Libraries and place the asset on the selected track from Project Media.

### Creating musical arrangement sections

Use **Arrange → Create Arrangement Section at Playhead…**, type the section name, and press Enter. Escape cancels. The starting position is captured when the menu is chosen. A section lasts until the next section or the song end. If the first section starts after zero, the editor also names the preceding span **Opening** in the same undo step. Existing boundaries cannot be duplicated. Use the section inspector to rename an existing boundary.

The live command is `create-arrangement-section NAME --start-bar BAR` or `--start-seconds SECONDS`. The sidebar exposes `create_arrangement_section` and `rename_track` in Edit mode and lists both capabilities in Plan mode. Section creation leaves the video scenes, playhead, Cycle, and audio regions unchanged.

The Agent’s **Changed regions** footer expands in place, grouped by the recorded edit and shown ten at a time. Older replies list their regions under **Changed**. Clicking an available row selects it and locates its current start without starting or pausing playback. Use `list-agent-turn-regions TURN` for the same list and `reveal-region ID --locate` for the same action.

### Finding placements from chat

Ask the Agent to show regions using a sample name. The region search groups current placements by project asset, including muted regions. Open a sample for ten hits at a time. Click a timestamp row to select that region and locate its current start. The corresponding read-only command is `session search-regions-by-sample-name QUERY [--asset-id ID] [--offset N]`.

Agent Edit stages group moves, track flags, musical grid, arrangement section edits and region inspector actions in one undoable turn. Track selection uses the Cycle captured at Send. Selection alone adds no song undo. Paste at Playhead uses the captured position and the private turn clipboard. Plan can inspect these operations but cannot perform them.

Agent library matches retain ranked source identities in chat. Explicit song and track pool edits and Roll use the same inheritance, folder exclusions and replacement rules as the Libraries panel and track dice. One undo reverses a committed turn, including its staged imports.

Chat previews leave the current panel alone. **Show in Sample Editor** invokes `show-audio-processing-result JOB`. Read `get-project` → `library_browser.processing_state.id` to verify which result is displayed. Opening a take does not start audition or move the playhead.

### Track and master levels

Open Inspector and select an audio track for Track level (dB), Pan (stereo balance), and Master level (dB). Drag up or down to hear a change, then release to keep it as one undo step. Escape cancels the drag. Click a value for numeric entry, use the arrow keys for steps, or double-click to restore 0 dB or center. Master level feeds the existing output limiter. Region properties remain independent.

In Agent Edit, `set_track_mix` accepts one change or a `requests` array of 1–64 track changes. Each entry supplies a track ID and gain, pan or both. A failed batch leaves earlier edits intact. Master level remains separate.

Use `set-track-mix --track-id ID --gain-db DB --pan VALUE` (either value may be omitted) and `set-master-level DB` in a live session. Read values with `get-session-state`; the inspector rows are also available in `get-visible-arrangement`.

Libraries and `search-library` accept repeated embedded tag filters, e.g. `tag:dark tag:dubstep tag:bass tag:loop`. Each word must match authored metadata on the same file. Results from the search command include matching fields and values in `matched_tags`. Plain multiword searches also try the tag combination alongside ordinary phrase search.

Libraries and chat folder suggestions show registered roots and subfolders containing supported audio or MIDI descendants. Nested Logic project (.logicx) and patch (.patch) contents are hidden from this browser. MIDI folders are recorded on folder scan but MIDI is not yet playable or eligible for Roll. Browser visibility does not change saved pool rules or audio references.

Inside a library, **… → Add metadata source…** offers matching installed catalogs and **Choose CSV file…**. Preview before attaching. Attached fields live in local library preferences. The operation does not import samples, edit the song, rescan the folder, or run audio analysis. Search with ordinary text, `bpm:146`, or `pack:Drill_Yard`. Explicit `tag:` filters still mean embedded evidence only.

On macOS and Windows, track header **… → Track Libraries** shows song-pool folders first. Partially included parents open submenus so choosing a folder here cannot include excluded siblings. **Browse All** under **Installed Libraries** gives access to the complete tree for independent track assignments. If the song pool is empty, covers every registered folder, or has no matching folders, the full tree appears directly. Checkmarks always reflect the effective track assignment. The song pool stays unchanged when you assign a track. **Use this folder** toggles the subtree alongside other assignments. **Use only this folder** replaces this track’s pool with the subtree. **Use Song Pool** restores inheritance. **Track → Track Sample Libraries…** opens the folder browser. **Roll Source → Each sample’s library folder** chooses direct siblings separately for each distinct source asset on the track.

For a moved library, open its root and choose **… → Locate folder…**, or run `relocate-library LIBRARY_ID NEW_FOLDER`. Select the moved root. The catalog switches paths after the background scan succeeds. Song and track pool assignments keep their library ID and relative subfolder paths.

An unavailable library root shows a warning in Libraries. Open the root and use **… → Remove from Libraries…** to forget its local registration, or reconnect the folder and choose **Refresh library**. The live command `remove-library LIBRARY_ID` leaves files, imported project samples and saved pool assignments untouched.

**Move Track…** in Arrange opens the selected track’s **Track position** field in the Inspector. Enter its final position (1 is the top) and press Enter, or Escape to cancel. The live command is `move-track TRACK_ID POSITION`; Edit chat uses `move_track` and both modes can read ordered tracks with `get_song`. Moving a locked track is rejected. Track IDs, regions, mix settings, and pool assignments remain attached. A move is one undo step.

### Trim Start and Trim End

In Regions, drag the left or right edge to trim the selection with Arrange snap. Drag the centre to move. Zoom in for clips narrower than eight points. Escape cancels. Trim Start and Trim End in Arrange open the corresponding inspector field. Enter a signed change in seconds (positive moves right). The other edge stays fixed. Source limits, playback rate, reverse and locks apply across the group. One undo restores the edit.

Read the current “Trim start Δ s” or “Trim end Δ s” row with `get-region-properties` and use `set-region-property` with its index and label. Chat Edit uses `apply_region_inspector_row` with the same delta.

### Sample Editor view

**Harmony** and **Sample Editor** share the resizable lower pane. Open Sample Editor from a region’s Inspector, a library sample, or Project Media. Drag the divider above the tabs to resize the split. Both tabs share the same split height. Drag the handle above the transport to resize the preview while either tab is open. When space is tight, the last divider you move takes priority while preserving the lower editor and space for two Arrange lanes. **Expand** gives the editor the main workspace and **Split View** restores Arrange. Short windows open the editor expanded automatically. The **×** button closes Sample Editor and restores the prior layout.

The display uses source time. Highlighting covers offset through offset plus region duration times playback rate, bounded by the file. Reverse plays that interval backwards. Applied plug-in recipes show saved notes, step, linear or smooth automation and parameter values when present.

Use `set-sample-editor-view true` for the Arrange selection, `--asset ID` for an entire project file or `--editor` for the current Sample Editor input. Use `--height PX` to resize the lower pane, `--expanded true|false` to choose a layout and `set-sample-editor-view false` to close the editor. Read the effective mode in `get-session-state.sample_editor_expanded`. Read `get-session-state.sample_editor_view` for source, highlight in seconds, note and lane counts. Agent Plan and Edit can read this through `get_session_state`.


Each automation point’s optional `interpolation` controls the segment to the next point on the same parameter. `step` (default) holds the value, `linear` ramps at a constant rate and `smooth` eases in and out. Set a point at beat zero to start a ramp immediately. The last value holds through the tail. Source and chain effects use the same rules. The offline helper updates ramps every 64 samples at 48 kHz and keeps the authored boundaries. The main Sample Editor display is read-only. Render a new preview to hear changes.

### Changing automation and importing audio

In Project Media open the take in Sample Editor and choose **Edit saved plug-in recipe…**. For a preview choose **Revise this plug-in take…**. Each automated parameter has Step, Linear and Smooth buttons. FX numbers follow chain order. Mixed indicates a lane with several shapes. Choosing one sets the whole lane while keeping its beats and values. Choose **Render preview**, listen, then apply. The large display shows the saved take until you open the applied version.

Use the remove button beside a plug-in in the left chain, or run `remove-sample-plugin SLOT` with the displayed slot number. Removing the first plug-in promotes the next effect. Removing the last leaves the source available for audition. The current preview is detached, and already applied audio stays unchanged.

Use `set-plugin-interpolation feedback smooth --asset ID` to start a draft or change the open draft. Omit the asset to edit the current draft. Use `--stage 1` for the first effect. Read `get-session-state.plugin_automation_lanes` or the full draft in `get-project`.

**File → Import Audio…** and dropping a supported audio file into a project copy the original into Project Media. **File → Import Audio as WAV…** decodes it to 32-bit float WAV, retaining the decoded sample rate and mono or stereo channels. The corresponding session command is `import-audio PATH [--as-wav]`. Use **… → Place on Selected Track at Playhead** to add a region.

### Select and move tracks

In Regions or Tracks, click a header to select that track and its regions within the current Cycle, or all its regions when Cycle is off. Shift-click selects a range from the anchor. Cmd-click on macOS or Ctrl-click on Windows/Linux toggles individual headers. Cmd-Shift-click or Ctrl-Shift-click adds a range. These modified clicks leave region selection alone and include empty tracks.

**Mute Selected Tracks**, **Solo Selected Tracks** and **Lock Selected Tracks** turn the flag on for the group, or off when all are on. The individual header buttons still work independently. **Move Selected Tracks Up** and **Move Selected Tracks Down** shift all selected tracks by one row, preserving gaps and order. The entire move is blocked if any selected track is locked or would pass the first or last row. Each group edit takes one Undo. **Move Track…** still sets the active track’s absolute position.

Use `select-tracks kick hat`, `set-track-state --selected --solo true` and `move-selected-tracks down`. Read `selected_track_ids` with `get-session-state`. Edit chat uses `select_tracks`, `set_track_state` and `move_tracks` with explicit track IDs.

### Drag mute, solo or lock

Press **M**, **S** or the padlock in an Arrange track header and drag vertically. Every crossed track takes the first button’s new state, even if you reverse direction. Release to apply the change to playback and save one undo step. Escape or loss of focus cancels the preview. Track and region selection stay intact.

Use `set-track-state --track-ids kick,snare --muted true` for the same batch operation. Edit chat accepts `set_track_state` with `track_ids` or a single `track_id`. Read the resulting track flags with `get-session-state`.

## Mix Analysis and Rhythm Grid

Arrange → Analyze Mix… measures a read-only snapshot through the master bus. The Arrange menu also measures the marked cycle, selected section, selected tracks or time spanned by the selected regions. Selected tracks still obey mute and solo. Close or Escape dismisses the report. Cancel stops an active measurement. Neither measurement seeks or writes to the song.

Select one region and choose Rhythm Grid… to inspect the edited sound before the track mixer, aligned to the song grid. The same action in Libraries and Project Media measures the original audio. The UI shows sixteenth-note energy. Original sounds use saved timing or source tempo when available, falling back to song tempo. A region uses its edited audio at song tempo. Each block shows relative RMS strength, a dot means silence, and active steps are within 20 dB of the loudest step. The panel previews up to 128 steps. Chat and the session can page through longer material.

**Estimated feel** describes repeated attacks in the 10 ms energy profile. Three evenly spaced hits per beat give triplet eighths. A repeating long–short pair gives swung eighths, with the second hit expressed as a percentage of the beat. The same test runs on half beats for sixteenths. Sparse or mixed patterns can show **Unclear**. This estimate does not move audio, quantize notes, alter Roll scoring or require a library rescan. To measure triplet energy directly, request subdivision 12 or 24 through chat or the live session.

Use `session analyze-mix` with optional JSON such as `'{"start_seconds":192,"end_seconds":200}'`, `'{"cycle":true}'`, `'{"section_id":"intro"}'` or `'{"track_ids":["kick"]}'`. Use `session analyze-rhythm-grid '{"asset_id":"asset","bpm":120,"subdivision":16,"bands":true}'`. Replace the JSON argument with `status` to poll, `show` to display the last matching report or `cancel` to stop. Only one window report runs at a time. Session state includes audio_report visibility and status.

### Auditioning loop matches

Choose Match from a library sample or the track's original source. In Sample Editor or Libraries, choose **Similar Rhythm** to replace a groove or **Interlocking Rhythm** to look for accents in gaps. Select a result to compare the first bar. **Together** plays both original speeds. **Together aligned** matches tempo and shows the pitch shift in semitones. Stop ends the audition and leaves transport alone. Enter BPM and first beat in seconds separated by a space to correct either loop locally. For example, `120 0.125` marks the first beat one sixteenth in. Submit a blank field to reset it. See [Library matches](LIBRARY_MATCHES.md) for scoring and scope.

### Agent arrangement tools

On a blank song, the Agent can search the approved pool with `find_compatible_sounds` and submit regular blocks or overlapping fractional ranges in bars, beats or seconds for loops and free-time audio through `create_arrangement`. Repeating patterns can use fractional bars, meter beats or seconds independently of the outer range. Hit offsets count from zero at each cycle start. The same pattern unit applies to cycle length, hit duration and alternate cycles for fills or rests. Each hit can also vary gain and probability. The player expands the score into normal tracks, regions, gains, fades and sections. All changes commit through the existing Agent turn and undo together. For existing songs, `update_arrangement` can place project assets and approved library sounds on existing or new tracks. It can also copy or move original phrases with their region effects intact. The existing grid, master and unrelated material are preserved. Detailed tools remain available. See [compact composition](AI_COMMANDS.md#compact-composition) for constraints and launch flags.

## Semantic search and track Roll

Install the optional model in Libraries. Open each desired library’s menu and turn on whole files, detected hits, or both. Libraries shows job progress, errors, indexed files and storage use. Cancel pauses work. Refresh resumes indexing and retries failed files. New and changed catalog entries are checked automatically for opted-in libraries. These settings and the semantic cache are specific to this machine.

The matching pane has independent **Semantic matching**, **Semantic strength**, **Description** and **Property filter** controls. See [Library matches](LIBRARY_MATCHES.md) for query examples, coverage and score interpretation.

Open the track header Roll menu and enable **Semantic**, then set strength or a description. The preference follows the track through save, undo and redo. Roll still uses Assigned Pool or Original Library Folder. Family, Folder Name, Filename and Tags narrow the eligible replacements first. Character and Rhythm can contribute to the blended rank. A single replacement serves every selected placement of an original asset. Semantic Roll skips candidates that cannot play the selected source ranges. If any original has no eligible replacement, the arrangement is unchanged.

Semantic Roll reuses whole-file embeddings across requests and reads missing vectors from the local index in batches. Each original keeps its own filters, required playback range, ranking and random draw. The shared 512 MiB measurement cache limits reuse across requests without cutting the pool short. File paths, scores and decoded audio use additional memory.

Use `get-semantic-library` for installation and coverage, and `semantic-library` with the actions listed in the [command reference](AI_COMMANDS.md). Set `same_subtype` true and `same_type` false to preserve the subtype. Use `set-semantic-roll TRACK '{"enabled":true,"strength":75,"description":"dry brushed percussion"}'` and read it back with `get-track-roll-source TRACK`. Model weights and vectors are never saved in a song.

Libraries shows semantic progress on each opted-in folder and its ancestors. The spinning badge follows the active source. The row shows ready files, progress within a file with detected hits, failures, and files awaiting hit detection. Cancelling stops the spinner and retains committed counts. When several sources share a folder, its hit counter tracks one active file until it finishes.

Semantic indexing uses the same low-priority file scheduling as signal analysis. With playback paused, audio analysis processes up to eight files concurrently and semantic indexing processes up to four. Each pool reserves one logical CPU where possible and always has at least one worker. During transport playback each submits at most two files at a time and waits 3 ms before measuring each file. Already submitted work finishes normally. Files over 16 MiB run alone within that indexer. Semantic queries and Roll take priority over background encoding between model windows.

### Background library indexing

New libraries start with discovery, metadata, audio analysis, whole-file CLAP embeddings, Harmony and acoustic tags enabled. Global holds still apply, and models must be installed before model-based analysis runs. Existing library choices survive refresh. Hit embeddings, experimental predictions and user-trained models remain separate options.

Use **Refresh library** in the footer to check the entire named library for file changes, even while analysis is pending. **Libraries → Refresh All Libraries** queues all registered roots. Discovery walks one root at a time and skips paused requests until resumed. Repeated requests for a pending root share the same job. An unavailable drive keeps its previous catalog. Enabled analysis stages process changes in the background under their existing pause settings.

The sticky footer shows saved coverage for the named library or folder. The pause buttons there apply to the named library, including when viewing a subfolder. **Pause library** holds all its stages. The button on a stage holds just that stage. Discovery and metadata share the catalog control. **Enable** on a disabled Harmony row enables Harmony for that library.

The Libraries header offers global Pause while work is active or queued, and Resume during a global hold. A completed tag pass reports unavailable results separately from queued work. Missing results alone do not enable Pause. Resuming globally preserves every local pause. Resuming a library also preserves its individual stage pauses. A file already in progress may finish. Completed files remain searchable and completed stages stay up to date when paused.

**Running** means a worker is processing a file in the displayed scope. **Checking saved results** means coverage is still loading. A finished pass can report files with errors or without tag evidence. Retry failed files from the affected stage at the library root.

Use `semantic-library '{"action":"indexing","group":"all","op":"pause"}'` for the global hold. Supply `library` to pause a library or one of its stages (`catalog`, `analysis`, `semantic`, `harmonic`, `tags`). Resume releases only that scope. The Libraries header controls global pause. The sticky footer controls its named library, including when browsing a subfolder. Read `get-semantic-library` → `indexing.scopes` for saved choices and `get-library-browser` → `entries[].stages` for coverage and activity. These machine-local controls survive relaunch and do not change the song.

### Derived tags in Roll

On Mac and Windows, open the track Roll menu and choose **Similarity Filters**. **Tags (Authored)** compares descriptive metadata. **Tags (Auto)** offers one shortcut at a time. **Off** removes the auto rules. **Same type** uses each original library asset’s predicted whole-file sound type, grouping open and closed hats under Hi-Hat. **Same subtype** preserves the original whole-file articulation or technique (Closed Hi-Hat, Open Hi-Hat, Rimshot or Sidestick). An original with only a broad label stops the Roll without replacements. Both menu rows summarize the entire track. Above 64 unique samples the menu says Per sample. Roll always checks each affected original. A named choice like **Drums and Percussion → Closed Hi-Hat** replaces the automatic rule and any previous auto tags with that specific filter. The list uses the built-in vocabulary regardless of pool coverage. All shortcuts preserve acoustic and trained filters and semantic ranking settings. Auto filtering works with semantic ranking off.

Use **Advanced tag filters** for combinations and custom labels. On macOS it opens a focused native text field. Click in the field to edit, paste with Command-V, then choose Apply or press Return. Cancel or Escape keeps the previous settings. Clear removes the required tags and leaves the same-type toggle alone. The example disappears as you type. On other desktops, type in the highlighted transport field and press Enter or Escape. The field accepts space-separated filters such as `auto:kick acoustic:bright` or `trained:industrial`. Combine both controls for tighter filtering. Empty required tags with same type off leave tag filtering disabled. Authored Tags remains independent. Missing coverage stops Roll before arrangement changes. Song history stores the settings and leaves all generated labels on this computer.

Set `same_subtype` true and `same_type` false to preserve the subtype. Use `set-semantic-roll TRACK '{"enabled":false,"same_type":true,"required_tags":"acoustic:bright"}'` to replace the settings. Read back with `get-track-roll-source TRACK`. See [tag setup and thresholds](LIBRARY_MATCHES.md#derived-tags).

### Agent menu

Choose **Agent → Preset** for Auto (Optimized), Iterative (Optimized) or Iterative (Legacy). Their session values are `preset auto`, `preset iterative` and `preset legacy`. Adjust options in **Agent → Advanced Settings**. Global [Agent experiments](PROJECTS.md#agent-experiments) apply to new requests across songs. Inspect them with `session get-agent-settings` and change them with `session --session-id TOKEN set-agent-settings KEY VALUE`. Settings changes leave the arrangement and undo history intact.

## Library status and retries

On macOS and Windows, open a library or one of its folders and choose **… → Library status**. Counts cover the entire named library. Audio, metadata, CLAP, auto tags and harmony have separate states. Off means the feature is disabled. Pending files may be waiting on another stage, including auto tags waiting for CLAP. Reopen the menu for updated counts.

Choose **Retry failed** for the affected stage. This preserves successful measurements and other libraries. Use **Manage library → Refresh library** for changed files or **Locate folder…** for a moved library. **Indexing · all libraries** controls global holds and refreshes. For the same scoped retry over a live session, use `semantic-library '{"action":"retry_failed","library":"LIBRARY_ID","group":"audio"}'` with `audio`, `metadata`, `semantic` or `harmonic`.

## Harmonic analysis

In **Libraries → …** choose **Install harmonic model (JIT-MPE)**. This copies and verifies bundled weights locally. Open a library and use the same menu to enable background harmonic analysis for that library. Folder progress counts are separate from tags and audio analysis. Pause Harmony independently using the library footer. Search with `chord:Am7`, `contains-note:C4` or both. Existing `note:` behavior is unchanged. Only completed, enabled library files can match.

Choose **View → Show Harmonic Analysis** and select regions in Arrange. Drag the upper edge of the roll to resize it. The roll starts hidden and analyzes selected sources on demand, even without library indexing. It follows Arrange time, zoom and the playhead. Gaps remain in place. Colors distinguish regions. Hover a note for pitch, tuning, frequency, time, detector strength and sample name. Gray labels indicate single pitches. A question mark means uncertain harmony. Silence and material without stable pitches can be blank.

Use **Harmony** in a Project Media file detail or **Show sample harmonic analysis** in the Libraries menu for a selected sample to inspect the full source in source time. Selecting regions returns to the timeline. The panel accounts for trim, reverse and playback rate before region effects. It does not transcribe MIDI, change the mix or save anything in the song. See [live controls and Agent scopes](AI_COMMANDS.md#harmonic-analysis) and [detector validation](embeddings/jit/README.md).

In Sample Editor, touching or keyboard-focusing a plug-in parameter displays its automation lane below the waveform. The Displayed parameter menu switches lanes without editing any points. A flat guide marked No automation shows the static setting. Use `session set-sample-editor-view true --editor --parameter feedback --stage 0` to focus the primary plug-in’s feedback, and inspect `sample_editor_view.focused_parameter` in session state.

In the Sample Editor toolbar, **Samples** opens existing Project Media by name.
**Import audio file…** copies an external file into the project and opens it in
the editor. **Open library audio file…** opens audio from a registered library.
Separation and two-sound processing each have their own group. **Plug-ins** manages
the chain, instrument notes and visible parameters. **Automation** edits a curve
or switches its parameter. **Takes** holds render settings and output selection.
In a narrow toolbar these groups share the **Editor menu**. Audition and render
remain in the footer.

Touch a horizontal plug-in slider to show its single automation lane under the waveform.
Click the lane to add a point. Drag a point in time or level and release to update the
draft. Option-click (Alt-click on Windows) removes a point. Escape cancels a drag.
For keyboard editing, choose **Automation → Edit exact point values…**. The point
form also offers deletion and step, linear and smooth interpolation. Render a new
preview to hear changes. The waveform ruler and points share the same time scale.
The live command `set-plugin-automation '[{"parameter":"feedback","beat":0,"value":0.25,"interpolation":"linear"}]' --stage 0`
replaces that stage’s points. Read the draft with `get-library-browser`.

### Editing the sample automation lane

Touch a parameter, then click a point to select it. The corresponding slider edits the point and shows its beat. Escape deselects it. Click a segment to select its starting point. Choose Step, Linear or Smooth under Automation to change the outgoing segment, or drag the segment vertically to bend it. Option-click (Alt-click on Windows/Linux) removes a point. Shift-drag horizontally across the lane to mark a range for a shape. Choose Sine, Triangle, Square (half on), Saw up or Saw down, Short pulse (quarter on), Staircase (four levels), Sidechain pump (a dip and smooth recovery), or an attack–release envelope. Repetitions and depth apply to every preset. All generated points remain editable. With no range the shape menu explicitly targets the selected segment or the whole sample.

Under Grid, choose Seconds or Beats and a snap interval in those units. Beat zero is the source range start. Changing the ruler does not move existing points. Hold Command on macOS or Ctrl on Windows/Linux to bypass snapping. An exclusively vertical drag preserves the original point time. Live in the audition footer loops the source through an editable effect chain. Press Play to start, Stop to finish. The latest changes are heard when the loop passes them. Render a preview before applying the take.

Use `session sample-automation grid beats`, `snap 0.25`, `select 2`, `value 0.65`, `segment smooth`, `bend -0.4`, `range 1,3`, `shape triangle`, `clear`, `live` or `stop` with the same command prefix. Read the view through `get-session-state` and points through `get-library-browser`. Processing tempo drives the beat grid, automation and instrument notes. Grid shows the current processing BPM. Choose Edit tempo, type a value, and press Enter. Escape or leaving the field cancels. Grid → Use song tempo copies the current project BPM once. Source plays original audio. Arrange region auditions a placement in isolation with its region edits, excluding the track mix. Use `sample-automation song-tempo` or `sample-automation arrange-region` from the session.

Time Stretch (`builtin/Time Stretch`) sets a fixed duration of 50–200% without transposing. Render a preview to hear it. Automation and Live audition are unavailable for this effect. Add Pitch separately when you need both. The pitch effect is available as `builtin/Pitch`, with normalized transpose 0–1 corresponding to −24 through +24 semitones.

The Shapes menu names the range it will fill. Shape repetitions and depth apply on the next insertion. The direct equivalents are `sample-automation cycles 4` and `sample-automation depth 0.5`.

Dragging an automation point horizontally erases points it crosses or lands on in the same parameter lane. The grabbed point keeps its outgoing curve. Crossed points stay erased if you reverse direction during the drag. Release commits the gesture, or press Escape before release to restore the original points. Other parameters and effect slots are unchanged.

### Energy Map

Choose **View → Energy Map** to measure the master. Click **Master** to switch to the combined selected tracks. Click the mode to cycle through Loudness, Bands and Activity. Drag the lower divider to resize, hover for values and click the graph to seek. After an edit or selection change, use Refresh to replace the outdated graph. Cancel stops a running job. Measurements are kept in memory only.

The lane uses the project grid and includes partial bars. Without a grid it uses one-second intervals. Loudness shows momentary (400 ms) and short-term (3 s) LUFS at 100 ms hops. Bands shows proportions of stereo power below 60 Hz, 60–160 Hz, 160–500 Hz, 500–4,000 Hz and above 4,000 Hz. The report also returns absolute levels in dBFS. Activity compares detected attacks with the fraction of sixteenths within 20 dB of the measured range's strongest cell (125 ms cells without a grid). Sustained notes can have high density and few attacks.

Use `session set-energy-map-view true --scope selected --mode bands --height 120` or `false` to hide. Scope accepts master or selected, mode accepts loudness, bands or activity, and height accepts 80–300 logical pixels. Use --refresh after edits. Read energy_map_view with get-session-state. The independent `analyze-energy-map` command and Agent tool `analyze_energy_map` are documented in AI_COMMANDS.md.
