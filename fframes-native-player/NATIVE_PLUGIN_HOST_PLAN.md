# Native plug-in host for live playback and offline rendering

Proposed. Build the track mixer first, then add a native VST3 host. The [offline helper](OFFLINE_PLUGIN_HOST_PLAN.md) can serve as a development reference. No Pedalboard fallback or old project migration is required. Review the [release licensing checklist](licensing-check-todo.md) before distribution.

The [track mixer](TRACK_MIXER_PLAN.md) is a separate prerequisite. Insert effects immediately before the track fader.

## Track-owned plug-ins and region-owned automation

- Start with one VST3 instrument and one effect. A track owns its instrument and ordered effects. The user and chat can inspect, add, remove, bypass and reorder stages. A region carries audio or notes and can carry automation targeting a stable track stage and parameter ID. Duplicating a region copies its curve without creating another plug-in instance.
- Overlapping regions share the same track plug-in state. Define and test curve precedence, the value after a curve ends, and behavior when the target stage is removed or the region moves to another track. Separate tracks or offline region processing can provide independent sounds.
- Use separate live and offline instances restored from the same track recipe. Keep region-only renders distinct from track renders that include the chain and fader. Test one adjustment in chat and the inspector, audition, undo and reopen. Reorder two effects and verify automation still targets the intended stage.

## Plan delay compensation from the first prototype

- Express latency in sample frames at the current sample rate. Read each processor’s reported latency. Sum it through serial stages. At every mixer or sidechain junction, delay each faster input by the difference from the slowest incoming path. Recalculate when routing, sample rate, bypass or reported latency changes. Prepare buffers outside the audio callback.
- Schedule notes and automation against the same project clock for playback and rendering. Account for graph latency on start, seek and loop. For an offline range, allow enough lead-in and flush the buffers so sample zero of the returned audio corresponds to the requested timeline start. Keep intentional delay, reverb and release tails. The render boundary must account for any compensation already applied by the graph.
- Test with an impulse on two parallel tracks and a transparent test effect reporting a known delay. Assert sample alignment live and offline at several block sizes. Repeat with two effects in series, a latency change, bypass, seek and loop. Verify the requested tail survives. Live monitoring still incurs real device and processing delay.

## Give the editor and chat the same parameter model

- Default to a searchable list with parameter name and plug-in-formatted value. Use switches for two-state values, selectors for enumerations, and typed values or compact sliders for continuous controls. Use plug-in-provided groups and units when available. Keep read-only values visible as appropriate and respect hidden and automation flags.
- Address a parameter by plug-in instance and parameter ID. Display names are for people. Route edits from chat and the inspector through the same validation, undo and automation path. Reflect changes from the vendor editor too. Enumerate parameters off the audio thread and refresh the list if the plug-in reports a change.
- Offer **Open Plug-in Editor** where the plug-in supplies one. Waveform editors, sample loading and modulation routing may only exist there. Preserve opaque plug-in state as well as exposed parameters.
- On a copy, change a continuous value and a discrete choice, check UI and chat readback, undo, save and reopen. Verify automation timing in both live playback and offline output. Check missing units, duplicate names and unavailable parameters.

SDK references include [parameter metadata](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ParameterInfo.html), [controller value conversion](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IEditController.html) and [processor latency and tail reporting](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IAudioProcessor.html).

## Patch loading, program switching and preset search

Expose these as three independent capabilities for each plug-in instance and format. The inspector and chat should report which are available.

| Proposed action | Behavior | Acceptance test |
| --- | --- | --- |
| Load Plug-in Patch | Load an explicitly chosen compatible patch into one stage. Preserve its resulting state in the project. Report incompatible files before replacing the current patch. | Load a known patch, undo, redo and reopen. Compare live and offline sound with the original selection. |
| Select Plug-in Program | Select an entry in a bank or program list exposed or configured by the instrument. Use the format’s program selector or a supported MIDI Program Change. Preserve bank, slot and channel where applicable. | Configure two named, audibly distinct programs. Select A, B, then A again. Verify program identity and sound in live playback and offline renders, including after reopen. |
| Search Plug-in Presets | Search names and tags from catalogs the host can actually read. Return a stable preset identity and source. Searching alone leaves the patch unchanged. | Find two same-named presets from different banks. Load the chosen result by identity. Report when a vendor browser cannot be searched. |

### Classic Massive AU feasibility check

On a disposable copy of minimaldub, the existing app rendered a Massive note (72,000 stereo frames). The same recipe with a program-change event was rejected before it reached Python. The worker currently creates only note-on and note-off messages. In a separate Pedalboard probe, the AU rendered with raw MIDI program selections 0, 1 and 0. Exposed parameter values stayed identical. The local default program list contained no named sounds, so this did not verify a switch between two presets. Audio peak or serialized-state differences alone do not establish a patch change.

For the native-host prototype, repeat with two known sounds in an enabled, isolated program list. Classic Massive’s [Programs documentation](https://docs.native-instruments.com/online-guides/massive-manual/en/the-browser-and-attributes-views.html) describes how to populate and enable it. Keep this test separate from searching its factory browser.
