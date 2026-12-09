# Time, Beats and loop matching

See [Arrange controls](TIMELINE.md#region-timing-and-loop-matching) and [Agent timing](AI_COMMANDS.md#timing-in-the-agent).

## What the user hears

In 4/4, change the song from 120 to 100 BPM. Bar 5 moves from 8.0 to 9.6 seconds.

| Placement | Start at 100 BPM | Duration at 100 BPM |
| --- | --- | --- |
| Kick on bar 5, anchored to Beats | 9.6 s | Original 200 ms |
| Dialogue at 8 seconds, anchored to Time | 8.0 s | Original duration |
| Four-bar loop on bar 5, Beats, Follow Tempo off | 9.6 s | Original 8 s, leaving a 1.6 s gap before bar 9 |
| Same loop with Follow Tempo and Repitch | 9.6 s | 9.6 s, ending at bar 9 with lower pitch |
| Same loop with Stretch and Fit to bars | 9.6 s | 9.6 s, ending at bar 9 at the original pitch |

## Bringing a 125 BPM loop into a 120 BPM song

A four-bar 4/4 loop lasts 7.68 seconds at 125 BPM. With Match loops on, a recognized full loop uses Stretch and Follow Tempo. It plays for 8 seconds at the original pitch. Repitch plays at 0.96×, about 71 cents lower. Turn off matching before placement to keep the original speed and length.

Automatic matching is conservative. It checks tempo evidence from file metadata or the filename and checks the source length. For an uncertain recording, set Source BPM manually or fit the selected slice to a known number of bars. Recheck half-time and double-time interpretations by ear.

## Implementation and limits

- Region timing stores fractional quarter offsets for Beats and resolves playback in seconds. The ruler and snap preferences are independent. The project uses one constant tempo and meter. A meter change preserves quarter lengths.
- The native mixer prepares the source slice before region effects. Preview and export share the same transform. The engine adapter in [stretch.rs](../fframes/src/stretch.rs) uses Signalsmith Stretch. Project data describes the desired time and pitch independently of the engine. A replacement adapter needs its own cache version and must return the exact requested frame count with latency accounted for.
- The reusable in-memory cache holds up to 128 MiB. Active mixers can retain additional buffers. Preparation currently limits input and output to ten minutes each, including any padding for short inputs. A sounding region may need a seek or retrigger to pick up a newly prepared buffer.
- Future work includes variable tempo maps, warp markers and granular playback.

## Regression checks

On a disposable project, compare a timed cue, a beat-anchored kick and a following loop. Test tempo changes, locked tracks, end conflicts, cycle bounds, trim, undo, redo and reopen. Compare preview and export at the beginning and after a seek. Check a 440 Hz tone at unity and an octave up. Fit a 172 BPM drum break to 160 BPM and listen for transient smearing and loop seams on both macOS and Windows.
