# Agent access to native session commands

<!-- Generated from AGENT_TOOL_AUDIT.toml by tools/command_catalog.py. -->

Edit [the TOML catalog](AGENT_TOOL_AUDIT.toml), then run `python3 fframes-native-player/tools/command_catalog.py` from the repository root. CI checks the document and validates each example call against the schema advertised by that mode. Sample IDs and argument values in the TOML are test fixtures. The catalog describes access. Changing it grants no permissions.

Each command belongs to one domain according to what it controls. Domain does not determine permissions or undo. A dash means that mode cannot call a corresponding tool. Plan can inspect Edit schemas for feasibility without executing edits.

**Available** means covered. **Partial** identifies a narrower mapping. **Missing** recommends adding a capability. **Explicit live** recommends a future action only when requested because it immediately changes playback, transport or selection. **Keep out** recommends leaving the operation with the host or user. Recommendations are separate from callable tools.

## Domains

| Domain | Responsibility |
|---|---|
| agent | Conversation, turn results, queue and provider controls. |
| project | Document lifecycle, project identity and recent projects. |
| media | Project-owned assets, imports, relinking and usage. |
| library | Registered sample roots, folder discovery, search and pool assignments. |
| analysis | Authored metadata, measured descriptors, inspection and similarity search. |
| audio_processing | Offline audio processing jobs, output audition and application to a project. |
| corpus | Jobs that fit and query sample datasets and models. |
| tracks | Arrangement track creation, identity and track state. |
| regions | Placement search, selection, clipboard operations, Roll and region properties. |
| sections | Named musical sections and their boundaries. |
| transport | Playback, playhead navigation, launches and Cycle. |
| timing | Tempo, meter and the musical grid. |
| workspace | Visible panes, menus, viewport, display preferences and gestures. |
| history | Global undo and redo. |

## Agent

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `get-agent-chat` | — | — | Keep out | The host supplies conversation context. Model choices and requested settings are for user inspection. Codex and Claude token totals and optional provider API duration are included when reported and logging is enabled. Keep full history and queue management with the user. |
| `get-agent-activity` | `get_agent_activity` | `get_agent_activity` | Available | Bounded, read-only tool evidence for earlier turns in this project, including call offsets, execution time and gaps when recorded. No transcript or queue access. |
| `list-agent-turn-regions` | `list_agent_turn_regions` | `list_agent_turn_regions` | Available | Reads the same completed-edit rows as the sidebar, with live availability, change groups and stable region IDs. |
| `agent-media-citation` | — | — | Keep out | The host resolves issued citation tokens. Keep reveal and audition gestures in the citation UI. |
| `get-agent-settings` | — | — | Keep out | Agent presets and advanced settings belong to the user and external test harness. The composing Agent cannot inspect or change them. |
| `set-agent-settings` | — | — | Keep out | Agent presets and advanced settings belong to the user and external test harness. The composing Agent cannot inspect or change them. |
| `set-agent-composer` | — | — | Keep out | Keep control of provider, model, reasoning effort, speed, mode, approval, cancellation and conversation history with the user. |
| `send-agent-message` | — | — | Keep out | Keep control of provider, model, reasoning effort, speed, mode, approval, cancellation and conversation history with the user. |
| `edit-queued-agent-message` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `remove-queued-agent-message` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `implement-agent-plan` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `undo-agent-turn` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `stop-agent-turn` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |
| `resume-agent-queue` | — | — | Keep out | Keep control of provider, mode, approval, cancellation and conversation history with the user. |

## Project

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `get-project` | `get_song` | `get_song` | Partial | Current project ID and title plus draft duration. Recent documents stay private. |
| `new-project` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `open-project` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `save-project-as` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `remove-recent-project` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `locate-recent-project` | — | — | Keep out | These manage documents, paths or recent history outside the current song draft. |
| `set-master-level` | — | `set_master_level` | Available | Set the pre-limiter master fader. Plan reads master_gain_db with get_song. |

## Media

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `import-library-sample` | — | `import_library_sample` | Available | Stage or reuse the exact approved source. Edit can stage up to 64 sources atomically in request order. |
| `clean-up-project` | — | — | Keep out | User-reviewed project storage maintenance. Reviewing and retiring physical files is outside the Agent draft. Use list_project_media to inspect usage. |
| `import-audio` | — | — | Keep out | Import a file in its original format or convert to WAV with --as-wav. Keep arbitrary paths user-mediated. Approved library imports have a separate action. |
| `relink-asset` | — | — | Keep out | Keep arbitrary filesystem paths and relinking user-mediated. Approved library imports have a separate action. |
| `list-project-media` | `list_project_assets` | `list_project_assets` | Available | Draft-aware asset list with IDs, usage, availability and staged imports. Includes available musical metadata, file properties, scalar measurements and derived features with bands for every eligible complete loop. |
| `audition-project-media` | — | — | Explicit live | Audition produces sound immediately. Expose on explicit request with a stop action. |

## Library

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `search-agent-library-folders` | `list_library_folders` | `list_library_folders` | Available | Folder suggestions include currently available folders from the Libraries media tree. Agent browsing returns paginated results, total, next_offset and scoped recursive audio counts. Discovery grants no permission to import. |
| `register-library` | — | `request_library_action` | Partial | Edit requests the native picker, review or confirmation. Only the user can complete the dialog. |
| `list-libraries` | `list_libraries` | `list_libraries` | Available | Registered roots by ID and name with scan, metadata and analysis progress. No absolute root paths. |
| `relocate-library` | — | `request_library_action` | Partial | Edit requests the native picker, review or confirmation. Only the user can complete the dialog. |
| `remove-library` | — | `request_library_action` | Partial | Edit requests the native picker, review or confirmation. Only the user can complete the dialog. |
| `refresh-library` | — | `refresh_library` | Available | Explicit Edit request queues the same registered-library rescan as the UI. Reports scanning, queued or paused. Read progress with list_libraries. No pool or project edits. |
| `get-library-browser` | `get_library_browser` | `get_library_browser` | Partial | Current tab, location, query, result kind, layout and pool target. Browsing grants no access to out-of-pool file details. |
| `navigate-library-folder` | — | — | Keep out | Keep browser layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `set-pool-folder-included` | — | `set_pool_folder_included` | Available | Stage native subtree inclusion and exclusion rules. A satisfied request preserves inheritance. Including a folder checks its availability and preserves other approved folders even when offline. |
| `audition-library-sample` | — | — | Explicit live | Audition produces sound immediately. Expose on explicit request with a stop action. |
| `get-track-roll-source` | `get_track_roll_source` | `get_track_roll_source` | Available | Reads the effective Roll source independently of the pool assignment. |
| `set-track-roll-state` | — | `set_track_roll_state` | Available | Configure one or more tracks in one undo step. reset-filters clears all active filters and tag rules. auto-tags takes choice off, same-type, same-subtype or a tag ID. Set a shared folder, include/exclude a subtree, inherit, choose the source or change a similarity filter. The track-name filter uses each track’s current name at Roll time. Existing regions stay in place. |
| `get-library-pool` | `get_library_pool` | `get_library_pool` | Available | Diagnose empty or inherited pools, local approval and unavailable or unknown sources. |
| `set-library-pool` | — | `set_library_pool` | Available | Repair a specified song or track pool by explicit replacement, clear its rules or restore track inheritance. Preserve unrelated assignments. |
| `search-library` | `search_library_samples` | `search_library_samples` | Partial | Search the approved song/track pool or explicitly mentioned source. An optional library_id narrows that scope by ID or exact display name. Results separate metadata, measurements and derived features including family, folder and available loop accents up to 16 bars, with frequency bands for the first five eligible complete loops per page. Scope is narrower than arbitrary native browsing. Batch independent queries with separate pagination and scope. BPM falls back to Apple beat count and duration if explicit tempo is absent. |
| `detect-metadata-sources` | `detect_metadata_sources` | `detect_metadata_sources` | Available | Discover compatible catalogs for a registered library without attaching them. |
| `preview-metadata-source` | — | `request_library_action` | Partial | Edit requests the native picker, review or confirmation. Only the user can complete the dialog. |
| `attach-metadata-source` | — | `request_library_action` | Partial | Edit requests the native picker, review or confirmation. Only the user can complete the dialog. |
| `request-library-action` | — | `request_library_action` | Available | Request a user-mediated machine-local action. Read the outcome in list-libraries. |
| `set-semantic-roll` | — | `set_semantic_roll` | Available | Stage undoable semantic ranking, same_type or same_subtype, and required_tags for an unlocked track. |

## Analysis

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `analyze-roll-source` | — | `analyze_roll_source` | Available | Explicitly requested local Character or Semantic analysis for one project reference. Live calls start a worker. Edit waits for the result, including staged imports. |
| `get-roll-analysis` | `get_roll_analysis` | `get_roll_analysis` | Available | Read status of the latest explicit reference analysis in this document session. |
| `get-library-sample-metadata` | `get_library_sample_metadata` | `get_library_sample_metadata` | Partial | Authored metadata for a candidate within the approved pool or explicit mention. Exact project assets also have a separate read. Agent requests can batch up to 64 independent reads in order. |
| `get-library-analysis-capabilities` | `get_library_analysis_capabilities` | `get_library_analysis_capabilities` | Available | Native descriptor and scope inventory. |
| `set-library-inspection` | — | — | Keep out | Drive inspection by source ID. Leave drawer selection with the user. |
| `set-library-inspection-detail` | `inspect_library_sample_detail` | `inspect_library_sample_detail` | Partial | Read an approved library source range or one page of a named curve, including pitch, confidence and envelope. Leaves the inspection drawer unchanged. |
| `audition-library-inspection` | — | — | Explicit live | Audition produces sound immediately. Expose on explicit request with a stop action. |
| `find-library-matches` | `find_library_matches` | `find_library_matches` | Available | Rank by character, Layer preferences or rhythm in a pool, mentioned folders or explicitly across approved libraries. Queue up to eight independent requests per Agent call and poll the returned job IDs. |
| `get-library-matches` | `get_library_matches` | `get_library_matches` | Partial | Read ranked source identities, intervals and citations from a job started in this turn. Batch job IDs to poll in order. |
| `cancel-library-matches` | `cancel_library_matches` | `cancel_library_matches` | Partial | Cancel only a search started in this turn. Batch job IDs to cancel in order. |
| `audition-library-match` | — | `audition_library_match` | Available | Edit can audition a match on explicit request at original speed or tempo-aligned, and stop. |
| `set-library-rhythm-timing` | — | `set_library_rhythm_timing` | Available | Save or clear a machine-local BPM and first beat correction for an indexed loop. |
| `get-library-sample-analysis` | `get_library_sample_analysis` | `get_library_sample_analysis` | Partial | Measurements for an approved candidate, whole-file summary or one slice, including cached CLAP terms and scores when present. Arbitrary filesystem paths and bulk slices stay outside chat. Agent requests can batch up to 64 independent reads in order. |
| `analyze-mix` | `analyze_mix` | `analyze_mix` | Available | Measure a read-only song snapshot or scoped draft through the master. Session jobs support status and cancellation. Agent calls return the report directly. Agent requests can batch up to 64 independent reads in order. |
| `analyze-rhythm-grid` | `analyze_rhythm_grid` | `analyze_rhythm_grid` | Available | Measure a scoped sample, project asset or edited region, including estimated rhythmic feel and optional triplet grids (12 or 24). Agent cancellation follows Stop. Agent requests can batch up to 64 independent reads in order. |
| `semantic-library` | — | `configure_semantic_library` | Partial | Edit can configure file, hit, harmonic and derived tag indexing and retry failed analysis for an entirely approved library. Edit may pause or resume an approved library or one stage. Only the user or live session controls the independent global hold. Agent configuration respects these holds. |
| `get-semantic-library` | `get_semantic_library` | `get_semantic_library` | Available | Read model readiness and approved whole-library coverage by ID or exact pool display name. |
| `analyze-harmony` | `analyze_harmony` | `analyze_harmony` | Available | Read estimated pitched notes and chord spans from a project asset, scoped library sample or draft regions. Live requests return immediately and can be polled or cancelled. |
| `analyze-energy-map` | `analyze_energy_map` | `analyze_energy_map` | Available | Read per-bar energy and timestamped loudness from the current draft or live session. Page by next_offset. Session jobs support status, show and cancel. |

## Audio_Processing

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `list-audio-plugins` | `list_audio_plugins` | `list_audio_plugins` | Available | Discover installed plug-ins in standard AU and VST3 folders plus Pedalboard’s built-in Reverb. |
| `inspect-audio-plugin` | `inspect_audio_plugin` | `inspect_audio_plugin` | Available | Read plug-in identity, the exact plugin_key accepted by Render, type, latency and normalized parameter keys. |
| `get-plugin-clip` | `get_plugin_clip` | `get_plugin_clip` | Available | Read the editable recipe and patch reference by project asset ID. Agent Edit can also read assets staged by Apply in the same turn. |
| `render-audio-plugin` | — | `render_audio_plugin` | Available | Render or revise an instrument or effect with an ordered offline effects chain. Automation supports step, linear and smooth per segment. Optional render_name labels the applied project asset and its regions. Only Apply changes the project. |
| `run-audio-processing` | — | `run_audio_processing` | Available | Start a temporary Sample Editor job from committed project media, a region, or an approved library sample. |
| `get-audio-processing` | `get_audio_processing` | `get_audio_processing` | Available | Inspect the current or a retained Agent-accessible audio job by ID in the open project. |
| `cancel-audio-processing` | — | `cancel_audio_processing` | Available | Cancel an unfinished Agent audio job. |
| `audition-audio-processing` | — | `audition_audio_processing` | Available | Play a ready output from a retained, authorized job. Omit output to stop the preview. |
| `apply-audio-processing` | — | `apply_audio_processing` | Available | Stage a ready take by job ID in the turn undo step. Single-output takes default to output zero. Multi-output jobs require an index. |

## Corpus

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `run-corpus-operation` | — | `run_corpus_operation` | Partial | Fit approved folders and query or model datasets fitted in this project session. Global listing and deletion stay in Libraries. |
| `get-corpus-job` | `get_corpus_job` | `get_corpus_job` | Available | Read an Agent corpus job and its result by ID in the open project. |
| `cancel-corpus-job` | — | `cancel_corpus_job` | Available | Cancel an unfinished Agent corpus job. |

## Tracks

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `add-audio-tracks` | — | `add_audio_tracks` | Available | Append tracks to the draft, optionally with one ordered name per track. |
| `add-audio-track` | — | `add_audio_tracks` | Available | Append tracks to the draft, optionally with one ordered name per track. |
| `select-tracks` | — | `select_tracks` | Available | Select track headers by ID independently of regions. Plan and Edit read selected_track_ids via get_session_state. |
| `delete-selected-tracks` | — | `delete_tracks` | Available | Edit uses explicit track IDs. Confirm the full region count for populated tracks. Locked tracks reject the group. Project Media is retained. |
| `move-selected-tracks` | — | `move_tracks` | Available | Move selected tracks up or down one row as a group. Edit passes the observed IDs explicitly to move_tracks. |
| `move-track` | — | `move_track` | Available | Edit moves an unlocked track by stable ID to a final one-based position. Plan reads the order with get_song. |
| `rename-track` | — | `rename_track` | Available | Rename by stable track ID. |
| `set-track-mix` | — | `set_track_mix` | Available | Set one track or batch up to 64 fader and pan changes atomically via requests. Plan reads track state with get_song. |
| `set-track-state` | — | `set_track_state` | Available | Set mute, solo and lock flags on one track or multiple track IDs in one edit. Use selected headers or drag over buttons in Arrange. Edit targets explicit IDs. |

## Regions

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `search-regions-by-sample-name` | `search_regions_by_sample_name` | `search_regions_by_sample_name` | Available | Search draft placements by sample name. Chat renders live results on demand. |
| `roll-tracks` | — | `roll_tracks` | Available | Roll populated tracks together with independent pools and filters. By default a blocked populated track cancels the edit. With explicit permission set skip_affected to keep successful tracks together and return skipped names and reasons. Live repeats can report prepared_ahead when reusing a prediction. Skipped tracks are rechecked. |
| `roll-regions` | — | `roll_regions` | Available | Roll a whole track or explicit regions. One replacement per distinct original asset. Missing Character or CLAP reference data requires explicit analysis. Live single-track replies include prepared_ahead=true when a prediction was reused. |
| `place-region` | — | `place_sample_regions` | Available | Place by seconds or quarters with optional anchor override. Retry an unknown project asset or track ID with only that ID corrected before publishing the turn. Match recognized loops using the project default or explicit playback and tempo settings. |
| `reveal-region` | — | — | Explicit live | Already available on clickable result rows. A direct provider action would change selection and optionally transport. |
| `adjust-region-gain` | — | `adjust_region_gain` | Available | Relative dB on stable IDs, preserving differences. |
| `set-region-mute` | — | `set_region_property` (`muted`) | Available | Plan reads the mute flag with list_regions. Edit sets it on explicit IDs in the draft. Committing the turn creates one undo step. Track mute is independent. |
| `set-region-reverse` | — | `set_region_property` (`reverse`) | Available | Absolute value on draft region IDs. |
| `set-region-voice` | — | `set_region_property` (`voice`) | Available | Apply an explicit native inspector value to unlocked regions. |
| `set-region-ducking` | — | `set_region_property` (`ducking`) | Available | Apply an explicit native inspector value to unlocked regions. |
| `set-region-fade-curve` | — | `set_region_property` (`fade_curve`) | Available | Apply an explicit native inspector value to unlocked regions. |
| `copy-cycle-range` | — | `copy_cycle_range` | Available | Clip to captured Cycle bounds using a private draft clipboard. |
| `select-all-regions` | — | `select_all_regions` | Available | Select every region in the arrangement, including locked tracks, regardless of Cycle or zoom. |
| `select-regions-in-cycle` | — | `select_regions_in_cycle` | Available | Stage selection of whole overlapping regions. |
| `delete-selected-regions` | — | `delete_selected_regions` | Available | Delete region placements in one undo step. Project assets remain available. Any locked track in the selection rejects the whole action. |
| `duplicate-selected-regions` | — | `duplicate_selected_regions` | Available | Duplicate whole selected regions immediately after the group, preserving tracks and spacing. Select the copies. One undo step. |
| `copy-selected-regions` | — | `copy_selected_regions` | Available | Copies whole regions from captured selection or explicit IDs. |
| `paste-at-playhead` | — | `paste_at_playhead` | Partial | Uses the private turn clipboard and the position captured at Send. Never reads the system clipboard or moves the playhead. |
| `select-track-regions` | — | `select_track_regions` | Available | Activate a track and select all regions that overlap the enabled Cycle, or all on the track when disabled. |
| `select-regions` | — | `select_regions` | Available | Select exact stable IDs or clear selection with an empty array. No song undo. |
| `move-regions` | — | `move_regions` | Available | Move a group by selected anchor and signed row offset with native bounds, locks and optional snap. Set copy to duplicate the group. |
| `list-regions` | `list_regions` | `list_regions` | Available | Paged draft read by track or exact IDs. Plan and Edit can read up to 64 ordered pages per call. Each page includes a cached analysis summary once per sample when available, including up to three CLAP auto-tags. |
| `get-region-properties` | `get_region_properties` | `get_region_properties` | Available | Draft values and native inspector actions for exact IDs or the captured selection, including mixed values. |
| `set-region-property` | — | `apply_region_inspector_row` | Available | Apply a current inspector row and label, including Anchor, Playback, Source BPM, Follow Tempo, Fit to bars, BBT positions, Transpose and Fine Tune (linked to Rate in Repitch), effect edits and Trim start/end signed deltas in seconds. Source changes use the project sample key. The picker itself remains in the UI. |
| `set-region-gain` | — | `set_region_property` (`gain_db`) | Available | Absolute value on draft region IDs. |

## Sections

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `create-arrangement-section` | — | `create_arrangement_section` | Available | Create a named musical boundary in the draft. Edit can create up to 64 sections atomically in request order. |
| `rename-section` | — | `rename_arrangement_section` | Available | Rename a musical section by stable ID. |
| `move-section-boundary` | — | `move_section_boundary` | Available | Move a shared musical section boundary without crossing its neighbors. |

## Transport

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `navigate` | — | — | Explicit live | Transport changes are immediate. Offer deliberately outside draft commit, only on request. |
| `set-cycle-scene` | — | — | Explicit live | Marks a video scene and seeks. Make both consequences explicit. |
| `set-snap-playhead` | — | `set_snap_playhead` | Available | Edit toggles grid snapping for pointer seeks in the live Arrange view. Both modes read snap_playhead and effective_snap with get_session_state. Exact navigation keeps its target. |
| `set-cycle-range` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `move-cycle` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `resize-cycle` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `set-cycle-bars` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
| `set-cycle-section` | — | — | Explicit live | Changes the user’s transport loop. Expose only for explicit Cycle requests. |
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

## Timing

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `set-timeline` | — | `set_timeline` | Available | Set placement defaults, automatic loop matching, section or end anchors. |
| `set-grid` | — | `set_musical_grid` | Available | Tempo moves Beats anchors and refits following loops. Meter preserves quarter positions. |
| `set-tempo` | — | `set_musical_grid` | Available | Tempo moves Beats anchors and refits following loops. Meter preserves quarter positions. |
| `set-meter` | — | `set_musical_grid` | Available | Tempo moves Beats anchors and refits following loops. Meter preserves quarter positions. |

## Workspace

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `set-roll-menu` | — | — | Keep out | Opening the song-pool-first track menu is a presentation detail. Explicit track overrides remain available through set_track_roll_state. |
| `show-audio-processing-result` | — | — | Keep out | User-initiated navigation to a particular temporary result. Chat renders leave the editor alone. |
| `set-audio-processing-browser` | — | — | Keep out | Opening or closing a panel is host UI. Expose its underlying jobs separately. |
| `set-corpus-browser` | — | — | Keep out | Opening or closing a panel is host UI. Expose its underlying jobs separately. |
| `set-library-match-search` | — | — | Keep out | Use the search operation and result IDs without changing the visible results list. |
| `select-library-match-result` | — | — | Keep out | Use the search operation and result IDs without changing the visible results list. |
| `set-media-tab` | — | — | Keep out | Choose Libraries or Project Media on the left, or open the separate Sample Editor beside the waveform. Keep workspace navigation in the host. |
| `set-library-viewport` | — | — | Keep out | Keep browser layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `set-library-layout` | — | — | Keep out | Keep browser layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `set-library-pool-menu` | — | — | Keep out | Opening a native menu is a presentation detail. |
| `set-library-browser` | — | — | Keep out | Keep browser search type, layout, focus and navigation in the host. Folder discovery is available without moving the UI. |
| `set-file-menu` | — | — | Keep out | Opening a native menu is a presentation detail. |
| `get-session-state` | `get_session_state` | `get_session_state` | Partial | Timestamped live transport, selection and view. Omits unrelated host state. Draft song values come from get_song. |
| `get-track-string-info` | `get_track_string_info` | `get_track_string_info` | Available | Timestamped live visualizer track, active hit and held display label. |
| `set-project-media` | — | — | Keep out | Project Media search, layout and scrolling belong to the user. Session queries filter the view only. |
| `browse-project-media` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `inspect-project-media` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `set-media-auto-preview` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `set-media-track-expanded` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `set-media-locate-region` | — | — | Keep out | Presentation and browsing preferences belong to the user. Add placement/usage reads independently. |
| `get-visible-arrangement` | `get_visible_arrangement` | `get_visible_arrangement` | Available | Timestamped window rows, visible interval and inspector. Web inspector bounds exclude hidden fields. |
| `get-interaction` | — | — | Keep out | Pending pointer gestures and unsubmitted fields, including the Advanced tag filters draft, are transient. Keep draft actions tied to committed state. |
| `inspect-section` | — | — | Keep out | Keep focus, display source, zoom and scroll under UI control. Add explicit navigation separately. |
| `set-marker-source` | — | — | Keep out | Keep focus, display source, zoom and scroll under UI control. Add explicit navigation separately. |
| `list-lanes` | `list_lanes` | `list_lanes` | Available | Packed window lanes and contributing clips with native point and range filters. |
| `set-viewport` | — | — | Keep out | Keep focus, display source, zoom and scroll under UI control. Add explicit navigation separately. |
| `set-scroll` | — | — | Keep out | Keep focus, display source, zoom and scroll under UI control. Add explicit navigation separately. |
| `set-ruler` | — | — | Keep out | Editor display and snapping preferences. Draft placements already accept precise coordinates. |
| `set-snap` | — | — | Keep out | Editor display and snapping preferences. Draft placements already accept precise coordinates. |
| `set-view` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `select-row` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-follow` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-expand` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-sample-editor-view` | — | — | Keep out | Open or close the lower Sample Editor pane. Use --expanded to choose the layout and --height to resize the shared lower pane. Read the effective height and detail visibility with get_session_state. Use --parameter and optional --stage to focus one processing lane. Chat reads the focused parameter, visible source and highlighted range through get_session_state. |
| `set-mix-visualizer` | — | — | Keep out | Songs open with Strings enabled. The user or a direct session command controls the visualizer. |
| `set-arrange-overview-visible` | — | — | Keep out | Arrange overview presentation is controlled by the user or a direct session command. |
| `set-arrange-overview-style` | — | — | Keep out | Songs open with Strings. The user or a direct session command can switch to Video Frames. |
| `set-normalize-display` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-agent-pane` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-track-headers` | — | `set_track_headers` | Available | Edit shows or hides Arrange track headers in the live window. Plan and Edit read the state with get_session_state. |
| `set-inspector` | — | `set_inspector` | Available | Edit shows or hides the live Arrange Inspector. Plan and Edit read the state with get_session_state. |
| `set-layout` | — | `set_library_width` | Partial | Edit can resize the library column. Other layout dimensions remain user controls. In split view the last divider adjusted takes priority when space is limited. Both modes can inspect layout. |
| `set-fullscreen` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-focus-view` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `set-controls-visible` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `zoom` | — | — | Keep out | Keep workspace presentation under user control. Use explicit reveal for targeted navigation. |
| `remove-sample-plugin` | — | `remove_sample_plugin` | Available | Edit the current Sample Editor chain. Slot numbering starts at one. Applied media is unchanged. |
| `sample-automation` | — | — | Keep out | Direct local editor gesture, processing tempo, ruler, isolated Arrange region and live audition control. Chat reads sample_editor_view with get_session_state and authors automation through render_audio_plugin. |
| `set-plugin-automation` | — | — | Keep out | Edits an open local Sample Editor draft. Chat reads plugin_draft with get_library_browser and authors preview automation through render_audio_plugin. |
| `set-plugin-interpolation` | — | — | Keep out | The Sample Editor selector changes a local preview draft. Chat reads plugin_automation_lanes with get_session_state and revises automation via render_audio_plugin. |
| `set-harmonic-view` | — | — | Keep out | User and direct session control the read-only harmonic roll and divider. Agent reads the underlying evidence via analyze_harmony. |
| `set-energy-map-view` | — | — | Keep out | Lane visibility, height and display mode are user and direct session controls. The Agent reads energy_map_view through get_session_state and measures any scope with analyze_energy_map. |

## History

| Native command | Plan tool | Edit tool | Disposition | Scope or next step |
|---|---|---|---|---|
| `undo` | — | — | Keep out | Global history can undo another user action. Keep user undo and turn-scoped undo in the host. |
| `redo` | — | — | Keep out | Global history can undo another user action. Keep user undo and turn-scoped undo in the host. |

## Additional provider operations

| Domain | Plan tool | Edit tool | Purpose |
|---|---|---|---|
| regions | — | `copy_time_range` | Capture an explicit seconds or musical range across tracks without moving Cycle. |
| analysis | `get_project_asset_metadata` | `get_project_asset_metadata` | Read the indexed source by exact project asset ID, including staged imports. Agent requests can batch up to 64 independent reads in order. |
| analysis | `get_project_asset_analysis` | `get_project_asset_analysis` | Read measurements by project asset ID from the applied render itself or the indexed source of a library import, including available CLAP terms and scores for imports. Agent requests can batch up to 64 independent reads in order. |
| regions | — | `paste_time_range` | Paste the turn clipboard at explicit seconds or a bar without moving the playhead. |
| analysis | `listen_to_mix` | `listen_to_mix` | Listen to up to 20 seconds of the current draft through the master. Available in chat with an explicitly selected audio-capable Codex model. Returns stereo WAV audio for a time range, section or cycle, optionally scoped to tracks. |
| regions | — | `batch_edit_regions` | Apply placements and Inspector edits atomically. Successful explicit updates can resolve rejected set_region_property edits for the same region and property. |
| library | `find_compatible_sounds` | `find_compatible_sounds` | Read compact audio candidates, optionally filtered to whole-bar loops from the approved song pool or explicit mention. BPM is exact by default. Positive bpm_tolerance ranks nearby source tempos by distance before pagination. Rows include cached summaries with estimated rhythmic feel and up to three CLAP auto-tags when available. Use pack for an exact top-level folder. Batch up to 64 searches when enabled. Numeric IDs are turn-local. Cite selections from the sources map for validated source_ref reuse. |
| regions | — | `create_arrangement` | Expand regular blocks, fractional ranges and repeating patterns timed independently in bars, beats or seconds with hit variations into editable regions on a blank single-track draft. Stage imports, names, initial levels, sections and master measurement together. Tracks accept numeric IDs or named source_id or source_ref objects. |
| regions | — | `update_arrangement` | Add placements on existing or new tracks and copy or move phrases in an Edit draft. Preserve unspecified material, grid and master. Respect track locks and library scope. Accept asset_id, source_id or a revalidated source_ref. Only new tracks take names. |
| analysis | — | `control_library_indexing` | Pause or resume only a fully approved library or one stage in Edit. Global holds remain user-controlled. |
| analysis | — | `retry_library_analysis` | Edit invokes semantic-library retry_failed for one approved library and one group. Successful files, other libraries, disabled features and global indexing settings are preserved. |
| analysis | — | `configure_derived_tags` | Edit may configure derived tags for a fully approved library. Require explicit opt-in for experimental terms. Corrections, classifier publication and vocabulary edits stay local to the player. |
| analysis | — | `configure_harmonic_library` | Enable or disable harmonic analysis for a whole approved library. Model installation and machine-wide holds stay with the user. |
