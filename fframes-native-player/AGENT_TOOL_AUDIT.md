# Agent access to native session commands

This inventory compares the native project session CLI with the MCP tools actually callable by the in-app Codex and Claude providers. Plan can inspect Edit tool schemas for feasibility. It cannot call those edit operations. Context supplied once at turn start, clickable chat controls and ordinary desktop automation are distinct from provider tools.

A dash means there is no corresponding callable tool in that mode. **Available** means the operation is covered. **Partial** names a related tool and explains the boundary. **Missing** is a recommended capability without a complete tool. **Explicit live** is a candidate for a future opt-in action with immediate transport, selection or audition effects. **Keep out** is a recommendation for provider access. The native command remains available to the host or external live client.

Keep draft reads consistent with staged edits, preserve pool approvals and stable IDs, and commit a successful editing turn as one undo step. Do not forward native writes directly into the live window. Add proposed tools in musical groups. Start with scoped library candidate analysis and capabilities, then ranked search, track state and the remaining region and section edits.

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `get-agent-chat` | — | — | Keep out | The host supplies conversation context. Keep full history and queue management with the user. |
| `search-regions-by-sample-name` | `search_regions_by_sample_name` | `search_regions_by_sample_name` | Available | Search draft placements by sample name. Chat renders live results on demand. |
| `list-agent-turn-regions` | — | — | Missing | The sidebar can display a past edit by turn ID. A provider tool for the same read would support follow-up questions. |
| `agent-media-citation` | — | — | Keep out | The host resolves issued citation tokens. Keep reveal and audition gestures in the citation UI. |
| `search-agent-library-folders` | `list_library_folders` | `list_library_folders` | Available | Folder discovery grants no permission to import. |
| `set-agent-composer` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `send-agent-message` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `edit-queued-agent-message` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `remove-queued-agent-message` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `implement-agent-plan` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `undo-agent-turn` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `stop-agent-turn` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `resume-agent-queue` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `get-project` | `list_project_assets` | `list_project_assets` | Partial | Asset IDs, names and origins only. Project identity and duration also come from turn context. Keep recent projects outside the provider response. |
| `register-library` | — | — | Keep out | Changing the machine-local catalog or starting a rescan should be an explicit library-management action. |
| `roll-regions` | — | — | Missing | Add draft-aware Roll with explicit track and region targets, staged imports, locks and one turn undo. |
| `set-roll-menu` | — | — | Keep out | Opening a native menu is a presentation detail. |
| `list-libraries` | `list_library_folders` | `list_library_folders` | Partial | Lists registered roots by name/ID. Full catalog and scan status are outside this tool. |
| `get-library-sample-metadata` | `get_project_asset_metadata` | `get_project_asset_metadata` | Partial | Exact project asset to indexed origin. Arbitrary scoped library candidates are a future extension. |
| `get-library-analysis-capabilities` | — | — | Missing | Expose the read-only descriptor and scope inventory. |
| `run-audio-processing` | — | — | Missing | Add explicit background jobs with bounded inputs, provenance and ownership. Starting work consumes resources. |
| `get-audio-processing` | — | — | Missing | Expose progress and results scoped to the requesting job. |
| `cancel-audio-processing` | — | — | Missing | Allow cancellation by owned job ID. |
| `audition-audio-processing` | — | — | Explicit live | Audition produces sound immediately. Expose on explicit request with a stop action. |
| `apply-audio-processing` | — | — | Missing | Stage import or replacement of a completed result in the editing turn. |
| `set-audio-processing-browser` | — | — | Keep out | Opening or closing a panel is host UI. Expose its underlying jobs separately. |
| `run-corpus-operation` | — | — | Missing | Add explicit background jobs with bounded inputs, provenance and ownership. Starting work consumes resources. |
| `get-corpus-job` | — | — | Missing | Expose progress and results scoped to the requesting job. |
| `cancel-corpus-job` | — | — | Missing | Allow cancellation by owned job ID. |
| `set-corpus-browser` | — | — | Keep out | Opening or closing a panel is host UI. Expose its underlying jobs separately. |
| `set-library-inspection` | — | — | Keep out | Drive inspection by source ID. Leave drawer selection with the user. |
| `set-library-inspection-detail` | — | — | Missing | Separate the analysis query from its drawer side effect before exposing. |
| `audition-library-inspection` | — | — | Explicit live | Audition produces sound immediately. Expose on explicit request with a stop action. |
| `find-library-matches` | — | — | Missing | Expose scoped ranked search with request IDs, polling and cancellation. |
| `get-library-matches` | — | — | Missing | Expose scoped ranked search with request IDs, polling and cancellation. |
| `cancel-library-matches` | — | — | Missing | Expose scoped ranked search with request IDs, polling and cancellation. |
| `set-library-match-search` | — | — | Keep out | Use the search operation and result IDs without changing the visible results list. |
| `select-library-match-result` | — | — | Keep out | Use the search operation and result IDs without changing the visible results list. |
| `audition-library-match` | — | — | Explicit live | Audition produces sound immediately. Expose on explicit request with a stop action. |
| `get-library-sample-analysis` | `get_project_asset_analysis` | `get_project_asset_analysis` | Partial | Exact project asset to indexed origin. Whole-file summary or one slice. No arbitrary library source or bulk slice dump. |
| `refresh-library` | — | — | Keep out | Changing the machine-local catalog or starting a rescan should be an explicit library-management action. |
| `get-library-browser` | — | — | Missing | Offer a scoped read of what the user is looking at, including current assignment target. |
| `set-media-tab` | — | — | Keep out | Keep browser layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `set-library-viewport` | — | — | Keep out | Keep browser layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `navigate-library-folder` | — | — | Keep out | Keep browser layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `set-library-layout` | — | — | Keep out | Keep browser layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `set-library-pool-menu` | — | — | Keep out | Opening a native menu is a presentation detail. |
| `set-pool-folder-included` | — | — | Missing | Stage one membership change with inherited rules and local approvals intact. |
| `audition-library-sample` | — | — | Explicit live | Audition produces sound immediately. Expose on explicit request with a stop action. |
| `get-track-roll-source` | — | — | Missing | Expose the effective source as a read and an explicit draft setter, independently of pool assignment. |
| `set-track-roll-source` | — | — | Missing | Expose the effective source as a read and an explicit draft setter, independently of pool assignment. |
| `get-library-pool` | `get_library_pool` | `get_library_pool` | Available | Read standing song or effective track pool. |
| `set-library-pool` | — | `set_track_library_pool` | Partial | Only explicit track replacement, clearing or inheritance. No song-pool setter. |
| `search-library` | `search_library_samples` | `search_library_samples` | Partial | Search the approved song/track pool or explicitly mentioned source. Scope is narrower than arbitrary native browsing. |
| `import-library-sample` | — | `import_library_sample` | Available | Stage or reuse the exact approved source. |
| `set-library-browser` | — | — | Keep out | Keep browser layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `new-project` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `open-project` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `save-project-as` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `remove-recent-project` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `locate-recent-project` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `import-audio` | — | — | Keep out | Keep arbitrary filesystem paths and relinking user-mediated. Approved library imports have a separate action. |
| `relink-asset` | — | — | Keep out | Keep arbitrary filesystem paths and relinking user-mediated. Approved library imports have a separate action. |
| `add-audio-tracks` | — | `add_audio_tracks` | Available | Append one or more tracks to the draft. |
| `add-audio-track` | — | `add_audio_tracks` | Available | Append one or more tracks to the draft. |
| `place-region` | — | `place_sample_regions` | Available | Place a project asset on an explicit track at one or more positions. |
| `set-file-menu` | — | — | Keep out | Opening a native menu is a presentation detail. |
| `get-session-state` | `get_song` | `get_song` | Partial | Track flags, grid, sections, captured selection and Cycle are available. Live transport and view state are missing. |
| `get-track-string-info` | — | — | Missing | Expose a read of the visualizer or visible arrangement so chat can identify the same tracks and hits. |
| `list-project-media` | `list_project_assets` | `list_project_assets` | Partial | Lists project assets, including staged imports. Native missing-file and usage detail are not fully mapped. |
| `set-project-media` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `browse-project-media` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `inspect-project-media` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `audition-project-media` | — | — | Explicit live | Audition produces sound immediately. Expose on explicit request with a stop action. |
| `set-media-auto-preview` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `set-media-track-expanded` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `set-media-locate-region` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `reveal-region` | — | — | Explicit live | Already available on clickable result rows. A direct provider action would change selection and optionally transport. |
| `get-visible-arrangement` | — | — | Missing | Expose a read of the visualizer or visible arrangement so chat can identify the same tracks and hits. |
| `get-interaction` | — | — | Keep out | Pending pointer gestures and unsubmitted fields are transient. Keep draft actions tied to committed state. |
| `inspect-section` | — | — | Keep out | Keep focus, display source, zoom and scroll under UI control. Add explicit navigation separately. |
| `set-marker-source` | — | — | Keep out | Keep focus, display source, zoom and scroll under UI control. Add explicit navigation separately. |
| `list-lanes` | — | — | Missing | Expose a read of the visualizer or visible arrangement so chat can identify the same tracks and hits. |
| `set-viewport` | — | — | Keep out | Keep focus, display source, zoom and scroll under UI control. Add explicit navigation separately. |
| `set-scroll` | — | — | Keep out | Keep focus, display source, zoom and scroll under UI control. Add explicit navigation separately. |
| `adjust-region-gain` | — | `adjust_region_gain` | Available | Relative dB on stable IDs, preserving differences. |
| `set-region-mute` | — | `set_region_property` | Available | Absolute value on draft region IDs. |
| `set-region-reverse` | — | `set_region_property` | Available | Absolute value on draft region IDs. |
| `set-region-voice` | — | — | Missing | Add the native value domains to the draft region setter. |
| `set-region-ducking` | — | — | Missing | Add the native value domains to the draft region setter. |
| `set-region-fade-curve` | — | — | Missing | Add the native value domains to the draft region setter. |
| `navigate` | — | — | Explicit live | Transport changes are immediate. Offer deliberately outside draft commit, only on request. |
| `create-arrangement-section` | — | `create_arrangement_section` | Available | Create a named musical boundary in the draft. |
| `rename-track` | — | `rename_track` | Available | Rename by stable track ID. |
| `rename-section` | — | — | Missing | Support named musical boundaries in the draft with existing validation. |
| `move-section-boundary` | — | — | Missing | Support named musical boundaries in the draft with existing validation. |
| `set-cycle-scene` | — | — | Explicit live | Marks a video scene and seeks. Make both consequences explicit. |
| `set-grid` | — | — | Missing | Stage project grid changes. Preserve the native timing and undo semantics. |
| `set-tempo` | — | — | Missing | Stage project grid changes. Preserve the native timing and undo semantics. |
| `set-meter` | — | — | Missing | Stage project grid changes. Preserve the native timing and undo semantics. |
| `set-ruler` | — | — | Keep out | Editor display and snapping preferences. Draft placements already accept precise coordinates. |
| `set-snap` | — | — | Keep out | Editor display and snapping preferences. Draft placements already accept precise coordinates. |
| `set-cycle-range` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `move-cycle` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `resize-cycle` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `set-cycle-bars` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `set-cycle-section` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `copy-cycle-range` | — | `copy_cycle_range` | Available | Clip to captured Cycle bounds using a private draft clipboard. |
| `select-regions-in-cycle` | — | `select_regions_in_cycle` | Available | Stage selection of whole overlapping regions. |
| `copy-selected-regions` | — | `copy_selected_regions` | Available | Copies whole regions from captured selection or explicit IDs. |
| `paste-at-playhead` | — | `paste_time_range` | Partial | Agent supplies destination seconds or bar. There is no implicit live-playhead target. |
| `set-cycle-to-selection` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `mark-in` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `mark-out` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `clear-cycle` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `set-cycle-enabled` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `seek` | — | — | Explicit live | Transport changes are immediate. Offer deliberately outside draft commit, only on request. |
| `play-from-cycle-start` | — | — | Explicit live | Transport changes are immediate. Offer deliberately outside draft commit, only on request. |
| `launch-section` | — | — | Explicit live | Transport changes are immediate. Offer deliberately outside draft commit, only on request. |
| `cancel-section-launch` | — | — | Explicit live | Transport changes are immediate. Offer deliberately outside draft commit, only on request. |
| `set-section-launch-quantization` | — | — | Explicit live | Changes future live launches. Require an explicit request. |
| `set-playing` | — | — | Explicit live | Transport changes are immediate. Offer deliberately outside draft commit, only on request. |
| `select-track-regions` | — | — | Missing | Add explicit track/ID selection with the same Cycle rules where applicable. |
| `select-regions` | — | — | Missing | Add explicit track/ID selection with the same Cycle rules where applicable. |
| `move-regions` | — | `set_region_property` | Partial | Individual start edits only. Group-relative moves and moving between tracks are missing. |
| `list-regions` | `list_regions` | `list_regions` | Available | Paged draft read by track or exact IDs. |
| `get-region-properties` | `list_regions` | `list_regions` | Partial | Per-region serialized properties. The inspector’s mixed values and editable operations are not returned. |
| `set-region-property` | — | `set_region_property` | Partial | Gain, pan, rate, start, duration, offset, fades, mute and reverse. The full inspector/effects surface is missing. |
| `set-region-gain` | — | `set_region_property` | Available | Absolute value on draft region IDs. |
| `undo` | — | — | Keep out | Global history can undo another user action. Keep user undo and turn-scoped undo in the host. |
| `redo` | — | — | Keep out | Global history can undo another user action. Keep user undo and turn-scoped undo in the host. |
| `set-view` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `select-row` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-follow` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-expand` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-mix-visualizer` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-normalize-display` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-agent-pane` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-inspector` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-layout` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-fullscreen` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-focus-view` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-controls-visible` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `zoom` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-track-state` | — | — | Missing | Expose explicit track mute, solo and lock setters with existing lock and playback semantics. |

## Additional provider operations

| Provider tool | Mode | Purpose |
|---|---|---|
| `copy_time_range` | Edit | Capture an explicit seconds or musical range across tracks without moving Cycle. |

The audit test enumerates the compiled Clap commands and both provider catalogs. Update this inventory in the same change as any addition, removal or rename. It verifies catalog coverage, not the behavior of each tool.
