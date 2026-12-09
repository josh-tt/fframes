# Decisions API experiments and proposed work

See [six-minute composition tests](COMPOSITION_EXPERIMENTS.md) for the historical Agent turns, exact palette selection, prompts, listening examples and native editing comparison.

Status — exploratory, December 7, 2026. The experiments ran outside the player. The existing Agent invokes Codex through the CLI. No new provider, command, or automatic routing ships with this proposal.

## Who does what

| Request | AI responsibility | Player responsibility |
| --- | --- | --- |
| Click Mute with headers selected | None | Use the selected IDs and existing bulk setter |
| Type “mute tracks 1–16” in the Agent sidebar | Codex today. Test Decisions choosing action, target kind and membership against the current numbered tracks in the user's language | Map displayed numbers to stable IDs, validate the complete range, respect locks and apply one undoable edit |
| “Select percussion in the second chorus” | Resolve ambiguous section names and classify tracks from names, tags and usage | Read sections, intersect placements with time bounds, highlight matches |
| “Show me the fill we added” | Pick from previous edit results | Retrieve the changed IDs and reveal the surviving placement |
| “Replace this snare with a shorter one” | Interpret the request, then rank eligible replacements | Read source properties, filter on duration and scope, audition or swap the chosen ID |
| “Put a fill before the second chorus” | Identify musical intent and pick a suitable fill | Compute beat-aligned placements from the section boundary and candidate durations |
| “Make the verse sparser” | Rank proposed layer combinations | Build reversible variations and preview the chosen one |
| “Make a moody house song” | Choose search criteria, instruments, samples and section patterns | Supply inventory and timing, run searches, validate and render the arrangement |

## Routing and product TODO

- [ ] Start in the existing Agent input. Reuse the same handler for a future command palette. UI gestures already supply exact actions and targets.
- [ ] For typed input, test a multilingual choice among supported workflows, clarification and full Agent. Include negation, exclusions, compound edits, ambiguous references, rearranged headers and unsupported requests. Avoid relying on English command grammar. Route to Codex when the available choices cannot express the whole request.
- [ ] Start with visible search and selection. Group independent questions in one call. Use a second call when choices depend on retrieved evidence. Offer “none fit” and preview uncertain matches. Calibrate thresholds against wrong-target rates in each language.
- [ ] For search, give the model available tags, roles and measurement fields. The player owns exact filters, numeric bounds, scope, retrieval and candidate IDs. Rank a bounded shortlist. Measure missing metadata and candidate recall. Cache stable role judgments against the asset and analysis version.
- [ ] Keep Plan read-only. In Edit, recheck session revision, IDs, pool access, locks, lengths and selection before committing through the existing draft and playback path. Group changes into one undo step. On timeout or fallback, discard stale proposals and avoid double application.
- [ ] For song creation, let AI map mood to inventory first. Group by compatible tempo, meter and key in code. Let AI choose among valid parts and section patterns. Check transitions, required breaks, peak placement, repetitions and unintended silence. Offer audition before commit. Use Codex for open-ended structure, novel constraints or revising a failed plan.
- [ ] Compare direct OpenAI Decisions and TypeSafe Jev behind the same choices. Evaluate a separate Responses API provider for general GPT tool calls. Keep the Codex path available. Direct API use requires a funded organization and project key, including eligible linked credits. For app-funded access keep credentials on a backend. Keep keys out of projects and logs. Track latency, cost, cancellation and fallback.

## Evidence from exploratory tests

All durations are wall-clock seconds. Fresh Codex CLI processes include startup. Decisions used GPT-6 Luna. These small samples establish feasibility. They do not estimate production tail latency.

| Test | Observed result | Limits |
| --- | --- | --- |
| 16 synthetic tracks, percussion selection | Decisions median 0.524 over five calls, same eight expected matches | One repeated English query |
| Six synthetic snares, shortlist to ID | Decisions 0.456 vs Codex 5.806 median, five each | Both chose the dry 205 ms snare with 7 ms attack to replace 420 ms with 8 ms attack |
| Mock read, search, swap | Codex median 7.00 to read, 9.10 to search, 11.67 to apply, 16.44 to finish. Shortcut median 0.709 to apply | Three runs each. Shortcut had the intent and shortlist ready. Codex search plus Decisions pick at 9.81 was an estimate. Initial mock failures cleared after matching player approval settings and updating instrumentation |
| Three synthetic 32-bar briefs | Codex 5.58 / 5.96 / 7.37. Decisions 1.22 / 0.41 / 0.64. Codex plan then Decisions 10.01 / 11.12 / 10.67 | Moody build, peak-first breakdown, percussion intro. Five roles × eight sections in one Decisions call. Independent choices left entire sections silent. Hybrid totals sum measured stages |

## Real Apple Loops test

Brief — Make a 32-bar moody house song. Drumless intro, gradual build, no drums in bars 17–20, biggest peak in bars 25–28, stripped-back outro.

1. Read the local catalog and cached metadata in read-only mode. Start with 14,123 indexed 4/4 loops of 4, 8, 16 or 32 beats across 29 genres. Give each model genre options and fixed mood and tonality options.
2. Both chose Deep House, Dark and minor. Local code found 338 available qualifying drum, bass and keyboard files up to 16 beats in that genre. It chose the most populous viable tempo/key group, 124 BPM and A minor. Prefer Dark tags then sort by path and cap at ten per role. Only drums among these roles had Dark tags in Deep House.
3. Both saw the same 30 filenames and descriptors. Each chose one loop per role and eight four-bar combinations from seven nonempty patterns. The harness fixed the roles, grid and duration. Models received metadata only. Render the selected audio locally with fixed relative gains, edge fades, peak normalization and an ending fade.

| Stage | Decisions | Codex |
| --- | ---: | ---: |
| Interpret brief and choose filters | 1.503 | 5.490 |
| Choose samples and arrange | 0.511 | 7.602 |
| Total including local lookup | 2.033 | 13.095 |

One paired run with two fresh CLI calls vs two HTTP calls. Timing excludes initial index load, audio decoding, rendering and editor integration. Decisions used 3,126 input tokens. Both MP3s decoded to about 62 seconds with no full second below −60 dBFS.

| Model | Drums / bass / keys | Four-bar groups, D drums, B bass, K keys |
| --- | --- | --- |
| Decisions | Deeper Meaning Beat / Diving Deeper Synth Bass / Liquid Flow Chord Layers 01 | K · K · KB · KB · K · DKB · DKB · KB |
| Codex | Digging Deep Beat 01 / Digging Deep Synth Bass 01 / Digging Deep Chord Stabs | K · KB · DK · DB · K · DB · DKB · KB |

Codex reserved the full trio for bar 25. Decisions used the same trio at bars 21 and 25, so the requested peak had no added layer. Nonempty patterns fixed silent sections by construction. The test leaves musical quality to listening.

### Listening examples and real-library hybrid follow-up

The project owner strongly preferred the Codex render and found its wait too long. Listen around 0:31 for the breakdown, 0:39 for the return and 0:46 for the requested peak. Codex also chose three loops from the same Digging Deep family. The listening comparison changes both sample choice and arrangement, so it cannot isolate which difference drove the preference.

The two local examples are in the tester's Downloads folder. Keep the licensed audio outside the repository.

| Search filters chosen by | Samples and arrangement chosen by | Filter time | Music time | Total with lookup | Listening example |
| --- | --- | ---: | ---: | ---: | --- |
| Codex | Codex | 5.490 s | 7.602 s | 13.095 s | `House-codex-124bpm.mp3` |
| Decisions | Codex | 1.021 s | 8.209 s | 9.234 s | Same as `House-codex-124bpm.mp3` |
| Codex | Decisions | 6.332 s | 0.631 s | 6.971 s | Same as `House-decisions-124bpm.mp3` |
| Decisions | Decisions | 1.503 s | 0.511 s | 2.033 s | `House-decisions-124bpm.mp3` |

The original real-library test covered the two single-provider paths. The follow-up ran both mixed paths sequentially with live calls, using the same brief and retrieval rules. All four chose the same filters. Local lookup therefore returned the same shortlist. Each mixed run exactly matched the second model's original render inputs, including paths, tempo, key and all eight patterns. The two existing renders cover all four outcomes.

Try Decisions for filter selection and Codex for the musical choices first. This preserved the preferred arrangement and saved 3.861 seconds (29.5%) in one comparison. Test more briefs before routing automatically. These runs used a fresh CLI per Codex stage. The earlier synthetic hybrid asked Codex to write a detailed section plan, a different job from selecting filters here.

### Narrowing 30 loops to nine before one Codex call

The 9.234 s run above already used one Codex call. This follow-up added a second Decisions request after retrieval. It scored each of 30 names and tag sets for top-three suitability in its role, including whether other roles had related parts. Local code kept three per role. Codex picked the final trio and all eight patterns together. The same nine candidates survived each time, including all three loops from the preferred original.

| Local MP3 in Downloads | Filters | Ranking | Codex | Total with lookup | Changes from the preferred version |
| --- | ---: | ---: | ---: | ---: | --- |
| `House-short0-124bpm.mp3` | 0.993 s | 0.659 s | 8.649 s | 10.306 s | Same loops. Bass stays at bar 17, keys replace bass at 21, keys alone at 29 |
| `House-short1-124bpm.mp3` | 0.426 s | 0.488 s | 13.117 s | 14.042 s | Beat 02. Full trio at 13 and 25, bass stays at 17, keys alone at 29 |
| `House-short2-124bpm.mp3` | 0.486 s | 0.757 s | 7.581 s | 8.829 s | Beat 02 and Bliss Abyss Chord Layers 01. Same pattern sequence as short0 |

Median 10.306 s. The extra ranking pass did not demonstrate a speed gain over the single 9.234 s baseline. Test paired repetitions before drawing a latency conclusion. Compare short0 to the original to hear arrangement changes with the same sources.

## Ideas for preserving creative iteration

These are experiments to consider. The tool names are sketches. We have yet to compare the current Agent and a single composition call on the same end-to-end song task.

Giving Codex the brief, timing, candidate metadata and allowed placements together could reduce round trips. Codex can reason about the whole arrangement in one response, but it cannot hear or inspect an applied edit during that response. A narrow shortlist can also hide a better direction. How often would a second search or a revision improve the result enough to justify the wait?

### Possible Agent tools

Codex could choose which tools to call for each request. For example, adding three empty tracks already takes one call to `add_audio_tracks`. Developing a song from an eight-bar idea might involve several searches and auditions.

| Proposed tool | Purpose |
| --- | --- |
| `find_sound_recipe` | What types of sounds could work for this musical direction? |
| `find_compatible_sounds` | Which actual samples work together? |
| `find_arrangement_recipe` | How could these musical ideas develop over time? |
| `create_arrangement` | Build a new arrangement on a blank draft. |
| `update_arrangement` | Develop an existing arrangement with new placements and editable phrase copies or moves. |
| `find_mix_recipe` | What mixing approach suits this material? |
| `analyze_arrangement` | What does the resulting composition measure like? Report gaps, repetition, timing and loudness. |

### What could make sounds compatible?

Codex could specify reference sounds, instrument roles and which criteria matter for each search. The player could use existing analysis and metadata to rank matches using these criteria.

- Harmonic compatibility
- Tempo compatibility
- Rhythmic similarity
- Rhythmic interlocking
- Spectral overlap
- Complementary frequency content
- Transient density
- Instrument roles
- Sample-family relationships

For example, Codex could prioritize rhythmic similarity for a replacement kick and rhythmic interlocking for a shaker that fills gaps around that kick. The player could return sample IDs, compact metadata, timing and the evidence for each match. Decisions could optionally rerank the results.

Keep the musical choices with Codex and the listener. An optional `preview_palette` tool could audition a temporary combination before committing. If the bass clashes, Codex could keep the drums and keys and search again for just the bass.

Try a full Agent run, a single composition response and an iterative run with these larger operations on matched briefs. Include a case where the first bass shortlist is poor. Measure time to first playable draft and time to an accepted revision separately. Record extra searches, corrections, missing candidates and listener preference. Keep the musical judgment with the listener when measurements alone cannot resolve it.

## Next comparison

- [ ] Repeat with varied languages, genre coverage and seeds. Compare warm sessions, one Codex turn with tools, two Decisions calls and a hybrid. Include the routing cost, real search, imports and time to audible preview. Report median, p95, constraint violations, user acceptance and undo rate.
- [ ] Evaluate richer patterns, fills and automation, multiple candidates per role and loop compatibility beyond key tags. Compare against a deterministic baseline. Keep production changes behind a separate implementation decision.

References — [Agent tools](AI_COMMANDS.md), [library matching](LIBRARY_MATCHES.md), [provider](src/agent/provider.rs), [OpenAI Decisions](https://developers.openai.com/api/docs/guides/decisions), [TypeSafe](https://docs.typesafe.ai/llms.txt).
