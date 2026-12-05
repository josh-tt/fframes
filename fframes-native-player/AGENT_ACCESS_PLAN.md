# Agent access rollout

The original audit identified 32 missing and 12 partial native command mappings. This plan tracks those 44 entries. The [generated access guide](AGENT_TOOL_AUDIT.md) records current access for each mode. One Agent tool can cover several native commands. No changes to model prompting are required.

| Batch | Native commands | Delivery and acceptance |
| --- | --- | --- |
| 1. Read-only tools for Plan and Edit | `list-agent-turn-regions`, `get-project`, `list-project-media`, `list-libraries`, `get-library-browser`, `get-track-roll-source`, `search-library`, `get-library-analysis-capabilities`, `get-library-sample-metadata`, `get-library-sample-analysis`, `get-session-state`, `get-track-string-info`, `get-visible-arrangement`, `list-lanes`, `get-region-properties` | Read past edit IDs and groups, draft media usage and mixed values, timestamped editor context, and cached records for an approved candidate before import. Check both modes on a disposable song, denied candidates, missing assets, and zero changes to the song, selection, playback or history. |
| 2. Arrangement edits (implemented) | `set-track-state`, `set-tempo`, `set-meter`, `set-grid`, `rename-section`, `move-section-boundary`, `set-region-voice`, `set-region-ducking`, `set-region-fade-curve`, `set-region-property`, `move-regions`, `paste-at-playhead`, `select-track-regions`, `select-regions` | Use native inspector validation, locks and Cycle selection rules. Verify group timing across tracks, shared section boundaries, audible track mute, and one undo after commit. Paste at the position captured at Send. Verify selection alone adds no song undo. |
| 3. Matching, assignments and Roll (implemented) | `set-library-inspection-detail`, `find-library-matches`, `get-library-matches`, `cancel-library-matches`, `set-pool-folder-included`, `set-library-pool`, `set-track-roll-source`, `roll-regions` | Both modes may inspect bounded detail and run scoped matching jobs. Test “use the second one” by source ID. Edit stages only explicitly requested assignment changes. Test inheritance, exclusions, repeated hits, no alternative, one undo and deterministic redo. |
| 4. Processing and corpus jobs (implemented) | `run-audio-processing`, `get-audio-processing`, `cancel-audio-processing`, `apply-audio-processing`, `audition-audio-processing`, `run-corpus-operation`, `get-corpus-job`, `cancel-corpus-job` | Both modes can read authorized job results. Edit starts jobs and applies chosen outputs. Test cancellation, failure and foreign project IDs. Finishing a job leaves originals and placements alone. Verify application, undo, redo and reopen. |

## Access that should stay partial

- Project and session reads exclude recent documents and unrelated host state.
- Browser context and folder discovery grant no permission to read or import samples. Search uses the approved song pool, track pool or explicit mention.
- File metadata and analysis accept authorized library sources or exact project assets with indexed origins. Analysis returns a summary or one detected hit per request. Arbitrary paths and bulk slice dumps remain outside chat.
- Detailed inspection requests should leave the user's drawer alone. Paste should use the captured playhead and private turn clipboard.

For every batch, update the TOML only for working mappings, regenerate the guide, verify both actual MCP schemas, and test through the native bridge on a disposable song on macOS and Windows. Editing batches must also verify locks, commit, playback where relevant, and undo.
