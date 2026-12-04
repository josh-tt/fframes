# Audio ideas to revisit

Working notes for future conversations. These are possibilities, with no implementation order or dependency choice agreed.

## Likely libraries for audio processing and visualization

These are candidates for the native app. Listing them here does not add a build dependency.

| Library | Likely use in fframes | First useful test |
| --- | --- | --- |
| [Signalsmith Stretch](https://signalsmith-audio.co.uk/code/stretch/) (C++, MIT) | Pitch shifting and pitch-preserving time stretching. Start with fitting a region to a chosen number of bars. Later, fframes could store editable warp markers that map source times to beats. | Stretch a 172 BPM Cooh break to two bars at 160 BPM. Check the snare attacks, exact end time and loop seam in preview and export. |
| [Signalsmith Plot](https://signalsmith-audio.co.uk/code/plot/html/) (C++, 0BSD) | A separate library for SVG charts. Use it for analysis reports and before-and-after comparisons. The interactive arrange view can keep drawing from the same underlying measurements in Skia. | Plot original and stretched attacks against the destination beat grid so timing errors are visible. |
| [FluCoMa core](https://github.com/flucoma/flucoma-core) (C++, BSD-3-Clause) | Batch analysis of files and slices for browsing, audition and similarity-based Roll. Candidate descriptors include onset positions, loudness, pitch and spectral shape. | Compare detected slices with our Night Carrier approach, then audition similar hits from an assigned pool. See the folder batch example below. |

Granular region playback is a separate idea. A Rust grain engine could play short, overlapping fragments of a source sample, optionally using FluCoMa measurements to choose fragments. It does not depend on adopting a stretch engine or building a MIDI sampler.

## Sample analysis, browsing and Roll

See the [automatic library analysis plan](LIBRARY_ANALYSIS_PLAN.md) for the shipped scan-on-add behavior and the [FluCoMa access plan](FLUCOMA_ACCESS_PLAN.md) for the remaining work.

[Sound Into Sound](https://learn.flucoma.org/explore/constanzo/) describes Rodrigo Constanzo’s sound matching and links to demonstration patches. The Folder Batch Processing example chooses a folder, calculates 28 values per file, and lets the musician inspect and save the dataset. The interesting part for fframes is doing the expensive work once so browsing and auditioning can stay fast. The 28 values are one artist’s choices.

- Try [FluCoMa](https://learn.flucoma.org/reference/) for onset positions, loudness, pitch and spectral shape. Compare its cuts by ear with the Night Carrier approach on Cooh breaks and RDAM one-shots. Listen for ghost hits, flams, clipped attacks and ringing tails. Check [Rust binding coverage](https://github.com/emuell/flucoma-rs) before choosing an integration.
- Consider background folder analysis and a versioned cache shared by Libraries, Project Media and live AI reads. Save whole-file measurements and source-time slice boundaries separately. An onset count helps describe a break. The actual timestamps let us cut it.
- Try “audition five snares from this track’s pool that resemble the selected hit but have a brighter attack.” Match the slice the region actually plays. Decide whether a Roll keeps its source offset or moves to a matching attack. Keep user tags, publisher metadata and machine suggestions distinguishable.
- Revisit the sibling project `tt-beast-streaming-bpm-detection-ai-core-ml` (BPM Tempo Lab) for offline beat analysis. Preserve ambiguous half/double tempo estimates and allow short loops to have unknown tempo. Consider text-to-audio search if tags and measurements miss useful matches.

## Arrangement, mix and interchange

- Compare the same Cycle range with and without selected tracks. Start with the existing mix analyzer for loudness and peaks, then audition what changed. Spectral and attack measurements may help pinpoint passages worth hearing.
- Let chat resolve a reference such as a track or Cycle to live project IDs or bounds. Explore submitting many existing region edits as one undoable action for fills. A cached analysis should be available to any agent without requiring a user-installed Python runtime.
- Explore MIDI trigger export derived from audio regions, with track names, tempo, meter and a sample or slice map. One intact drum loop produces one trigger unless we separately transcribe the hits inside it. Audio stems preserve processing that MIDI alone cannot express.
- Revisit a playable sampler when pads, pitched notes, velocity, note release or MIDI recording become important. Source separation is a separate possibility for imported mixed recordings. Project tracks can already be rendered in isolation.
