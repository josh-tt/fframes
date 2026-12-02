# Native preview timeline

## Implemented

The local preview work began at upstream commit `356429f`. The native player uses Rust, winit and Skia. Its upper panel renders the project's video scene. Its lower panel draws the interactive timeline.

| Feature | Behavior |
| --- | --- |
| Regions | Displays the project's scheduled regions and waveform slices on fixed instrument lanes. |
| Stems | Displays each named stem's placements on a fixed lane. |
| Auto | Packs the resolved audio clips into available lanes according to time overlap. This is the default for a project without custom lanes. |
| View selection | The upper-right buttons and V switch views during playback. |
| Dividers | Drag the horizontal divider to change picture and timeline height. Drag the vertical divider to change track-header width across views. |
| Timeline viewport | Time −/+ zooms around the visible playhead. Rows −/+ changes global lane height. Pan moves half a visible page. Reset restores the full arrangement and default lane height. The keyboard equivalents are −/+, S/W, A/D and backslash. |
| Follow | Pages when the playhead crosses the visible edge, including when playback wraps. Manual pan disengages Follow. |
| Track selection | Click a named track header to select it without seeking. Up/Down moves selection when the track list has focus. Auto lanes can combine instruments. |
| Expand selected | Gives the selected track up to three rows of height in the available space. Switching between Regions and Stems preserves instrument selection. |
| Transport | Space toggles playback, R toggles whole-song looping, Esc closes the window. Bare Q leaves it open. |

The landscape timeline provides the zoom toolbar, dividers and track-header interactions. Portrait uses the native player's compact side timeline.

### Metro Contact

The separate Metro Contact project demonstrates 48 tracks, 4,194 regions and eleven sections across 180 bars at 120 BPM. Python and FFmpeg produced the audio. The preview draws a custom upper arrangement animation and plays 48 aligned FLAC stems. The lower regions are navigation and waveform data. The composition, source media and compiled demo live outside this repository.

## Internal model

A track identifies an instrument. A lane is a display row. A stem is a rendered audio file. A region is a displayed time interval. A scene or section has a start and end. A marker denotes a point.

### Project integration and migration

Implement `Video::preview_region_lanes()` and/or `Video::preview_stem_lanes()`. Existing projects that implement neither use Auto. For projects using the earlier prototype, add a required `track_id` field to each lane literal. Assign the ID once per instrument and reuse it across both views. Display order follows the project's lane list. Labels, filenames and order can change without losing the association.

```rust
PreviewStemLane { track_id: "foundation".into(), name: "Kick", file: "01 Foundation.flac" }
```

Use the same `"foundation".into()` on the corresponding region lane. Duplicate IDs within one mode produce a startup error identifying the mode and ID. The audio map still determines the actual mix. Stem waveforms follow resolved placements of the named file; track identity alone does not isolate audio from a shared source.

### State and rendering

The app owns the studio session. Its `TimelineViewState` holds selection, mode, Follow, expansion, first visible lane, viewport and divider preferences. Each `TimelineLane` groups an optional track ID, label and displayed clips. Selection survives visiting Auto or a custom view where the instrument is absent. Auto lanes have no instrument ID.

The app handles keyboard focus and drags. Input updates the shared state, then layout derives screen rectangles from it. The app advances Follow before presentation. The presenter owns window resources and the derived layout; playback owns the playhead and loop bounds.

### Verification

The pre-refactor baseline passed 30 native-player tests. All 33 native-player release tests passed after migration. Coverage includes shared files and labels, duplicate IDs in either custom mode, cross-view selection, resizing, header hit testing, cached rendering, waveform clipping, viewport paging and manual-pan cancellation. Metro Contact was rebuilt using 24 matching IDs in each custom view and launched on macOS. The live input smoke check exercised view switching, header selection, expansion, both dividers, zoom, Follow and playback. Automated layout tests verify the resulting selection and geometry; the host did not grant screen-capture access for a screenshot comparison.

## Planned

Clip dragging and trimming, mute and solo, and looping a section are potential future features.
