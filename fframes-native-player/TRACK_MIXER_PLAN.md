# Track and master mixer controls

Sum each track’s regions, apply stereo balance and level, and combine the tracks before master gain and the existing limiter. Default track gain is 0 dB and balance is centered. Preserve saved master gain. Future inserts belong before their fader. No routing, inserts or limiter UI are part of this milestone.

Expose track level and pan and master level in the native inspector, live session and Agent. Preview while dragging, commit once on release, cancel on Escape and reset on double-click. Use exact numeric entry and keyboard adjustments. Save track values independently of region mix. Include mixer changes in project history.

Verify overlapping regions, track isolation, stereo balance, master before limiting, playback and render parity, mute and solo, undo, redo and reopening on a disposable project.

## Implementation and checks

Implemented in the native Inspector, the live session, Agent Edit, and the shared playback and export mixer. Agent Plan can read the values with `get_song`. Track pan uses stereo balance with unity gain on both channels at center. Live changes ramp over 5 ms. There is no master pan or dedicated mixer window in this pass.

Local checks on macOS included a disposable copy of minimaldub, edits during playback, a two-control chat edit with one undo and redo, and reopening saved settings. A separate WAV export check set the track to −6 dB and hard right and the master to −3 dB. The left output was silent and the right output was 9 dB below the reference. Automated tests cover inspector hit targets, gesture commits, overlapping regions, track isolation and live versus freshly rendered samples.
