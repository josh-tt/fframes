# Six-minute composition tests

These are listening experiments and design ideas. See [Decisions API TODO](DECISIONS_API_TODO.md) for the shorter routing tests. The six-minute experiments here use Codex. The Python harness handles retrieval and audio placement. It makes no Decisions requests.

## What the existing Agent actually did

In the recorded house project, the Plan turn took 33.202 s. The Edit turn took 216.027 s. Their sum is 4:09.229 of Agent time, excluding the pause between turns. The result was 192 bars in 4/4 at 128 BPM, seven sections, and 2,707 affected region IDs. That count includes edits and cannot be compared directly to loop blocks.

- The Agent reported interpreting the bass harmonics as C and shifting the slice up two semitones to match a D minor chord tag.
- The tool history shows unsuccessful plug-in renders. The Agent reported using fading, filtered chord repeats for the breakdown tail. The rendered effects and the musical rationale are distinct from the recorded error messages.
- In a later effects turn it measured the mix, isolated 12 tracks, changed 12 track gains and measured again. The 4:30–5:30 full mix went from −16.41 to −16.40 LUFS. The isolated group measured −54.10 LUFS before adjustment. Sequence alone cannot tell us which result motivated a choice.

Tool feedback gives Codex a chance to revise search, recover from a failed render, and check the mix. A precomputed plan has fewer opportunities to adapt. A possible compromise is to retrieve a palette, compose in one response, stage editable regions, return measurements and let Codex revise. The earlier 30–60 second goal was speculative.

## First six-minute baseline

The test fixed Deep House, Dark and minor, chose the largest compatible tempo/key group and supplied ten candidates each for drums, bass and keys. One fresh Codex CLI response chose three loops and the active roles for 46 four-bar blocks and a final two-bar block. At 124 BPM these 186 bars last 360 seconds. The three plans took 13.36, 14.80 and 14.48 s including local lookup, with 87, 87 and 88 active role-blocks. The first render took 4.90 s. The often quoted 19 seconds combines the median planning time with one render. The first actual pair took about 18.26 s.

Listen locally to `House-six0-124bpm.mp3`. The first arrangement used Digging Deep Beat 01, Digging Deep Synth Bass 01 and Digging Deep Chord Stabs. It reserved the full trio for bars 145–160. A three-loop sketch cannot establish the time to create the earlier editable song.

## Exactly how the 48 tracks were chosen

I read registered files and Apple loop properties from the local catalog and metadata SQLite cache. I kept available 4/4 files with 4, 8 or 16 beats, rounded BPM equal to 124 (60 × beat count / duration in seconds), and genre Deep House, Tech House, House or Electro House. Drums and Percussion passed without a key test. All other categories required key signature A and key type minor. That left 147 files. The pool order came from a database traversal with no explicit ordering. Use filenames or the saved input snapshot to reproduce these IDs.

For the curated run I read the filenames and chose the 48 IDs directly. There was no selection model prompt or audio audition. I kept Digging Deep as the anchor because the listener preferred that trio earlier. I paired beats with corresponding bass, chords and toppers from Moonlit Sky, Orion Sky and Deeper Meaning, kept alternate takes, then added Ocean Deep pads, Liquid Flow plucks, Warm Embers percussion and vocals, fills and FX. A shared name suggested a production family. It did not prove harmonic compatibility. The six groups below were also the mixer slots.

For the automatic run a separate Codex call saw all 147 IDs with basename, genre, category, beat count and descriptors. It chose 48 under the same quotas. The two selections overlapped by 34 sources. The tempo, key, eligibility rules and quotas were still supplied by the experimenter.

Both arrangement calls saw only an ID-to-filename dictionary and the brief, including global tempo and key. They had no audio, individual analysis or editor tools. The real Agent can request file metadata and measurements from the player. The CLI tests used fresh ephemeral read-only sessions with shell tools disabled. One call means one prompt and one structured arrangement response.

### Mixer order and complete selections

| IDs | Role / RMS target | Curated, in order | Automatic, in order |
| --- | --- | --- | --- |
| 0–7 | Main beats and kicks −17 dBFS | Digging Deep Beat 01, Digging Deep Beat 02, Deeper Meaning Beat, Moonlit Sky Beat 01, Moonlit Sky Beat 02, Orion Sky Beat 01, Orion Sky Beat 02, Warm Embers Kick 01 | Warm Embers Kick 01, Warm Embers Kick 02, Surface Deep Beat, Moonlit Sky Beat 01, Moonlit Sky Beat 02, Orion Sky Beat 01, Orion Sky Beat 02, Underground States Beat |
| 8–17 | Toppers, percussion and fills −26 dBFS | Digging Deep Topper, Deeper Meaning Topper, Moonlit Sky Topper, Orion Sky Topper, Warm Embers Hi Hat, Warm Embers Clap, Up All Night Snaps, Up All Night Claps, Up All Night Beat Fill, Warm Embers Beat Fill | Warm Embers Hi Hat, Warm Embers Clap, Up All Night Snaps, Surface Deep Topper 01, Surface Deep Topper 02, Moonlit Sky Topper, Orion Sky Topper, Underground States Topper, Warm Embers Beat Fill, Up All Night Beat Fill |
| 18–25 | Bass −20 dBFS | Digging Deep Synth Bass 01, Digging Deep Synth Bass 02, Deeper Meaning Bass 01, Deeper Meaning Bass 02, Moonlit Sky Synth Bass 03, Orion Sky Synth Bass 01, Orion Sky Synth Bass 02, Ocean Deep Synth Bass | Surface Deep Sub Bass, Moonlit Sky Synth Bass 03, Orion Sky Synth Bass 01, Orion Sky Synth Bass 02, Ocean Deep Synth Bass, Liquid Flow Synth Bass 01, Underground States Synth Bass 01, Warm Embers Synth Bass |
| 26–34 | Harmony and pads −23 dBFS | Digging Deep Chord Stabs, Moonlit Sky Chord Layers, Orion Sky Ambient Chords, Ocean Deep Chord Stabs, Liquid Flow Chord Layers 01, Liquid Flow Chord Layers 02, Ocean Deep Ambient Pad 01, Ocean Deep Ambient Pad 02, Low Gravity Ambient Pad | Moonlit Sky Chord Layers, Ocean Deep Ambient Pad 01, Ocean Deep Ambient Pad 02, Ocean Deep Chord Stabs, Orion Sky Ambient Chords, Liquid Flow Chord Layers 01, Liquid Flow Chord Layers 02, Underground States Chord Layers 01, Underground States Chord Layers 02 |
| 35–42 | Hooks and leads −27 dBFS | Liquid Flow Synth Pluck 01, Liquid Flow Synth Pluck 02, Warm Embers Synth Pluck 01, Warm Embers Synth Pluck 02, Low Gravity Synth Lead, Luminous Dreams Synth Lead, Underground States Synth Bells, Warm Embers Vocal Chop | Liquid Flow Synth Pluck 01, Liquid Flow Synth Pluck 02, Ocean Deep Pulsing Synth, Underground States Synth Bells, Warm Embers Synth Pluck 01, Warm Embers Synth Pluck 02, Warm Embers Vocal Chop, Sea Spray Synth Lead 02 |
| 43–47 | FX −28 dBFS | Warm Embers Glide FX, Warm Embers Synth Sweep FX 01, Rolled Up Tight Reverse FX, Rolled Up Tight Synth FX, Moonlit Sky Synth FX | Moonlit Sky Synth FX, Rolled Up Tight Reverse FX, Rolled Up Tight Synth FX, Warm Embers Glide FX, Warm Embers Synth Sweep FX 01 |

### Prompt record

The verbatim text before each dynamic payload follows. The local file `Composition prompts.md` in Music/fframes Composition Tests includes the expanded messages, the ordered 147-candidate payload, both ID lists and both arrangements. The prompts were reconstructed from saved benchmark templates and the local catalog. The native player supplies its own system instructions and tools.

#### Three-loop brief

```text
Compose six minutes (186 bars at 124 BPM) of moody deep house. Drumless intro, two builds, contrasting drumless breakdown at bars 89-104, save full trio for climax at bars 145-160, stripped outro. Vary phrases musically.
```

#### Curated arrangement

```text
Compose a six minute moody hypnotic deep house song at 124 BPM A minor with EXACTLY 48 tracks, each used audibly. 186 bars. Sequence 47 blocks (0-45 four bars each, 46 final two bars). Each track has one real loop which repeats while active. Use every ID 0 through 47. Return only JSON array of 47 arrays of active integer track IDs. No tools. Opening drumless 0-1, gradual first build, breakdown 22-25 drumless, climax 36-39, stripped outro. Develop a recurring Digging Deep motif. Make coherent phrases, save FX and fills for transitions, use one main beat at a time, one bass at most, avoid chord clashes. 2-7 simultaneous tracks. Use the related sound families intelligently. Plan internally and check length and coverage.
```

#### Automatic selection

```text
Pick the sounds for a six-minute moody hypnotic deep house composition in A minor 124 bpm with a gradual build, drumless break, climax and stripped outro. Choose exactly 48 distinct IDs from the entire compatible pool below. No tools. Pick coherent families and contrasting secondary material to sustain a whole song. Return only a JSON array of 48 integer IDs ordered by mixer slot: 8 main beats or kicks, 10 toppers/hat/clap/percussion/fills, 8 basses, 9 harmonic beds/chords/pads, 8 hooks/leads/plucks/vocals, 5 transitions or FX. Check count and uniqueness. No other output.
```

#### Automatic arrangement

```text
Compose a six minute moody hypnotic deep house song at 124 BPM A minor with EXACTLY 48 tracks, each used audibly. 186 bars. Sequence 47 blocks (0-45 four bars each, 46 final two bars). Each track has one real loop which repeats while active. Use every ID 0 through 47. Return only JSON array of 47 arrays of active integer track IDs. No tools. Opening drumless 0-1, gradual first build, breakdown 22-25 drumless, climax 36-39, stripped outro. Develop a recurring motif using a coherent family of your choice. Make coherent phrases, save FX and fills for transitions, use one main beat at a time, one bass at most, avoid chord clashes. 2-7 simultaneous tracks. Use the related sound families intelligently. Plan internally and check length and coverage.
```

#### Native Edit message

```text
Compose and apply a six minute moody hypnotic deep house song at 124 BPM A minor in 4/4 with EXACTLY 48 audio tracks, each used audibly. 186 bars. Use the actual editing tools in this blank project. Choose 48 different sources from the 147 compatible loops in the approved song pool, one loop per track. Use the initial track too. Aim for 8 main beats or kicks, 10 toppers/hat/clap/percussion/fills, 8 basses, 9 harmonic beds/chords/pads, 8 hooks/leads/plucks/vocals, 5 transitions or FX. Sequence 47 blocks (0-45 four bars each, 46 final two bars). Repeat each loop while active. Opening drumless 0-1, gradual first build, breakdown 22-25 drumless, climax 36-39, stripped outro. Develop a recurring motif using a coherent family of your choice. Make coherent phrases, save FX and fills for transitions, use one main beat at a time, one bass at most, avoid chord clashes. 2-7 simultaneous tracks. Use the related sound families intelligently. Balance levels and check the draft. Batch operations where possible. Finish the actual editable song in this turn.
```

### Rendering, listening and the transition experiment

Python decoded the selected files via FFmpeg to 44.1 kHz stereo. It repeated each source from its start for the active block, trimmed the last block, set the role levels above with a 0.85 sample peak cap per source, and applied short 100/300-sample edge ramps. The master fades over four seconds and is scaled to 0.86 peak before MP3 encoding. Placement counts below mean active track-block pairs, even when a short source repeats several times within the block.

| Local audio file | Selection | Composition | Render | Observations |
| --- | ---: | ---: | ---: | --- |
| `House-48-tracks-124bpm.mp3` | Handpicked, untimed | 18.38 s | 2.83 s | 185 placements, 2–6 active, 21.21 s excluding selection |
| `House-48-auto-124bpm.mp3` | 9.42 s | 21.67 s | 2.88 s | 195 placements, 2–7 active, 33.97 s excluding inventory preparation |
| `House-48-bridges-124bpm.mp3` | Same automatic selection | Same plan | 2.89 s | Added seven fades across otherwise complete changes |

The listener liked the sound and arrangement of the curated version and described some changes as abrupt, almost like switching presets. Every active source changed at 1:33, 2:04, 2:35, 2:50, 3:14, 3:37 and 4:08. In the automatic version those changes occurred at 1:02, 1:33, 2:04, 2:35, 3:06, 3:52 and 4:23. For the bridges version, restart one outgoing topper or percussion loop over the next two bars, or a harmonic part over one bar, with a cosine-squared fade. Compare those timestamps against the automatic original. This was an extra render rule. A future experiment could ask the composer to carry a part across a boundary, with room for intentional hard cuts.

## Native Agent comparison

I opened a separate player with isolated preferences, created a blank Native 48 song and registered a temporary folder containing clones of the same 147 eligible files, preserving filenames and embedded metadata. The Agent saw a flat approved pool. It received the Native Edit message above, with no shortlist of 48 or Python arrangement. It had to work through the native tools. This bypasses full-library discovery and keeps the eligible sounds comparable.

The Edit turn completed in **125.003 s**. Its activity included two library searches, 59 metadata reads, 48 imports, one add-tracks call, six batch region edits, 48 renames, ten section creations and 51 mix analyses. It also set the musical grid, read the song twice and listed project assets. Counts are tool calls, not separate model round trips. Native export and MP3 encoding followed separately.

| Measure | Curated Python | Automatic Python | Native Agent |
| --- | ---: | ---: | ---: |
| Selection and composition before final export | 18.38 s plus untimed curation | 31.09 s | 125.00 s including editor work and mix checks |
| Active track-block pairs | 185 | 195 | 197 |
| Tracks active at once on the block grid | 2–6 | 2–7 | 2–7 |
| Adjacent blocks with no common track | 7 | 7 | 11 |
| MP3 integrated loudness | −17.5 LUFS | −18.5 LUFS | −17.1 LUFS |

The native result has 48 populated tracks with one distinct source each, 241 editable regions, ten named sections, and 360 seconds of audio at 124 BPM. The player repeats shorter loops with multiple regions. The native block count samples each block 0.1 s after its start. It shares 33 sources with the curated version and 36 with the automatic version. Liquid Flow Synth Pluck 01 and 02 carry the returning motif. The native mix analysis reported −17.08 LUFS and −0.91 dBTP with zero clipped samples. FFmpeg measured the encoded MP3 at −17.1 LUFS and −0.7 dB true peak.

Listen to `House-48-native-124bpm.mp3` and open `Native 48/Project.json` in the same local Music folder. All 48 files are copied into the project. Export reported no missing files. The temporary test pool belongs to the isolated player profile. Future searches or rolls in another profile may require assigning a library. The native Agent used about four times the automatic Python planning time in this single comparison. It also built a persistent session and measured the mix. More boundary changes make continuity worth auditioning at 0:46, 1:17 and 2:50. A change in every track is a proxy for a possible abrupt transition, not a listening judgment.

## Native compact composition, December 7

Replayed the original full-library Edit request verbatim on separate blank projects, each with one default track and no Agent history. The approved pool contained 39,549 eligible files. All three Codex runs chose 124 BPM and A minor. The provider used its default model setting. These are individual observations across builds, not repeated controlled trials.

| Full library workflow | Elapsed | Agent tools | Sum of tool timings | Regions |
| --- | ---: | ---: | ---: | ---: |
| Original native | 144.956 s | 414 | 8.566 s | 202 |
| Batched native | 183.977 s | 15 | 8.094 s | 196 |
| Compact native, batching available | 62.395 s | 10 | 5.473 s | 216 |

The external high-level prototype saved an editable project at 36.583 s and finished rendering and measuring at 38.508 s. Native times include the entire Agent turn, including any refinements and final response. MP3 exports were separate. Tool counts do not count model round trips.

The compact run inspected the song, queried A minor at 128, 120 and 124 BPM, then called compose_arrangement once (2.143 s inside the tool, including the first master measurement). It reread the song and regions, refined the outro, moved the master from −3 to −5 dB and remeasured. Integrated loudness changed from −13.99 to −16.09 LUFS. Final true peak was −0.86 dBTP. The full turn was 57% shorter than the original and 66% shorter than the batched run. No separate timestamp for first completed draft was recorded.

Verified 48 populated tracks with 48 distinct sources, ten sections, 2–7 concurrent tracks and an exact 360-second endpoint. Thirty-three sources overlap the original and thirty overlap the batched song. At 12 of 46 four-bar boundaries no active track carried over, compared with 15 for the batched version and 11 in the external high-level project. This measures continuity of track identity, not perceived smoothness. Listen in the Music composition tests folder under `Full library - Native compact B0XKna/Compact.mp3`.

## Fractional timing and one-shots

The benchmark prompt itself asks for loops at one chosen tempo, one loop per track and consecutive four-bar blocks. These were benchmark choices. Neither the new compact tool nor the blank-song guidance requires those musical choices. The two runs below replayed the same saved text against a 39,549-file pool with new blank projects and the Codex provider default. The original 62.395-second compact turn predates token logging, so the comparison uses a fresh control on the previous build.

| Measurement | Shorthand control | Flexible build |
|---|---:|---:|
| Full turn | 45.328 s | 102.414 s |
| Native composition call | 2.172 s | 2.196 s |
| Native sound search time | 0.155 s | 3.635 s |
| Search calls | 1 | 18 |
| All tool calls | 5 | 29 |
| Input tokens including cached | 220,882 | 903,722 |
| Cached input | 192,000 | 865,280 |
| Uncached input | 28,882 | 38,442 |
| Output tokens | 1,518 | 3,330 |
| Tempo | 124 | 128 |
| Editable regions | 221 | 185 |

Both used shorthand, with 48 distinct sources on 48 tracks, 2–7 active tracks and a 360-second endpoint. The flexible run explored more tempos and keys and made follow-up edits. It retried a pad placement after using a filename as an asset ID. This is one pair of autonomous runs. Timings do not isolate the effect of adding range support. Token totals describe usage, not monetary cost. The final build also corrects active-track reporting for overlapping ranges and gaps.

A separate four-second native Agent turn searched for short drum hits without BPM, using the same composition tool. The saved kick at bar 1.125 started at 0.250 s, the snare at beat 0.58 at 0.290 s and the clap at 0.312 s. All three played once at their natural lengths. Only the extra snare range repeated, from 1.123 s to 2.321 s. The final sixth hit was trimmed. All three MP3 renders had no missing files.

## Major checkpoint — 8 December 2026, before parallel mix analysis

This checkpoint includes derived library and rhythm features, family and folder filters, richer Agent search and project metadata, token reporting, optional request batching, compatible sound search and flexible composition. Repeating patterns expand into editable regions with fractional timing, hit gains, probability and variations. Existing detailed editing remains available.

In the six-minute 48-track one-shot experiment, the earlier run placed 3,822 regions in 105.9 s. The pattern run placed 5,091 in 113.1 s and also made 21 individual track mix calls. These were different musical decisions. The comparison cannot isolate composition speed.

### Mixer batching control

Two empty-history copies of the same 3,822-region song used GPT-6.2 Sol, low reasoning, standard speed and the same request, “Mix this song using track levels, panning and master level. Keep the arrangement unchanged.” Only mixer request batching differed. Both analyzed all 48 tracks in one request, executed sequentially.

| Measurement | Single mixer calls | Batched mixer calls |
|---|---:|---:|
| Full turn | 109.337 s | 126.204 s |
| Individual track analysis | 65.481 s | 66.471 s |
| Mixer tool calls | 47 | 1 |
| Input / cached input | 462,810 / 419,456 | 586,954 / 547,712 |
| Output | 1,264 | 1,483 |
| Integrated LUFS | −17.14 | −17.11 |

The 47 mixer calls arrived within 21 ms. The batched run made additional mix checks and master revisions. Neither changed any region. One pair establishes no reliable mixer batching speedup. Use the 48 individual reports as a separate performance benchmark and compare every returned field before changing measurement behavior.

### Parallel track analysis — 8 December 2026

The release-mode Agent benchmark called `analyze_mix` directly on a disposable copy of the same six-minute, 3,822-region project. Each of 48 requests isolated one track for the full 360 seconds. No model, prompt, media import time or disk export was included in the timer. Each run used a fresh test process on the same 14-core Mac.

| Worker limit | Time for 48 reports | Speedup | Peak test process memory |
|---|---:|---:|---:|
| 1 | 67.57 s | 1.00× | 183 MiB |
| 4 (default) | 17.55 s | 3.85× | 558 MiB |
| 8 | 9.50 s | 7.12× | 1,054 MiB |

All three sets of 48 ordered reports matched byte for byte (100,712 bytes each). The one-worker run uses the new shared snapshot. The pre-change Agent turns above provide separate historical timings. This single trial per configuration measured analysis speed only.

The mixer still processes silence, effects and limiter history. Integrated LUFS gates quiet windows, while timing within partly active windows still matters. Four workers leave more memory and CPU available for playback than eight. The worker limit applies per batch.

To reproduce, set `FFRAMES_MIX_BENCH_PROJECT` to a disposable project with 2–64 tracks, `FFRAMES_MIX_ANALYSIS_WORKERS` to 1, 4 or 8, and optionally `FFRAMES_MIX_BENCH_REPORT` to a fresh output path for each run. Run `cargo test --release -p fframes_native_player --lib --no-default-features --features metal,audio benchmark_track_mix_reports -- --ignored --nocapture` on macOS. Compare the report files using `cmp`.
