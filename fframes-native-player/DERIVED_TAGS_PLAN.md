# Derived tags for the native sample library

**8 December 2026 · Experimental native implementation**

See [setup and filters](LIBRARY_MATCHES.md#derived-tags), [Roll](TIMELINE.md#derived-tags-in-roll), [session operations](AI_COMMANDS.md#derived-tag-operations) and [evaluation](tag-research/README.md#pilot-v1--offline-evaluation). The sections below preserve the original plan and acceptance targets. Independent listening validation, a complete vendor crosswalk, Windows device tests and a controlled large-library Roll comparison remain open. Hybrid feature training and a persistent Roll vector cache are deferred.

Start with local CLAP auto-tagging. Let producers find and replace sounds by category even when filenames are unhelpful. Keep the familiar language of Logic, Maschine and Ableton in mind. The first deliverable is a small, tested vocabulary and a report on which terms work. The complete dictionary can evolve after launch.

## Decisions to carry forward

- Keep authored tags untouched. Present them alongside independently selectable semantic, acoustic and trained tags. Always show where a label came from, including when two sources agree.
- Reuse existing CLAP audio vectors. Compare them with cached text prompt vectors locally. Adding vocabulary should require no audio decoding or model training for already indexed material.
- Keep ordinary search, Find Similar, Layer and Arrange Roll usable with every new option off. Keep existing Filename, Family, Tags, Character, Rhythm, Contrast and Layer preferences intact.
- Separate category filtering from similarity ranking. A user can filter to predicted kicks with Semantic ranking off, or rank those kicks by CLAP similarity. A blank Roll description continues to use the original audio alone.
- Keep FluCoMa, CLAP and Corpus independent. A common way to read labels does not require a common analysis pipeline. Corpus integration comes later.
- **Park Stage 2**, the persistent in-memory vector cache across Rolls. Measure auto-tag filtering first. Do not make that cache a prerequisite for this plan.

## Starting point

[Semantic matching](LIBRARY_MATCHES.md#local-semantic-matching) already stores normalized 512-dimensional vectors for whole files and optional detected hits in a machine-local SQLite database. It does not generate categories. [Corpus tools](CORPUS_TOOLS.md) already save model predictions against dataset rows. Those predictions are private to each fitted model. [Regular analysis](FLUCOMA.md) provides measured properties. Existing library tag queries and Roll Tags use authored evidence.

Stage 1 of the separate Roll optimization shipped in `0153be64`. It reads up to 300 candidate keys per batch and reuses up to 128 MiB of vector payload within a Roll. Overflow still participates. A disposable Mac benchmark with 33,525 indexed files, 50 regions and two originals went from 2.32 s to 1.45 s median over four runs each. Treat that as a historical comparison, not a latency target. Library scale depends on candidate count, hit count and coverage as well as audio size. The requested scale is **100 GB or more of external library audio**. Project audio loading is a separate issue.

## Phase 1 — Choose a producer vocabulary

**Review draft available.** [Battery, Maschine and Logic metadata study](tag-research/README.md) includes a proposed vocabulary, pilot prompts, source mappings and repeatable inventories. The initial file-vector comparison is available. Listening review remains open.

1. Inventory the actual Logic metadata, including older loop categories, subcategories and descriptors alongside grouped tags. Compare with Maschine types, subtypes and character tags, and Live browser tags using official documentation and available local content. Verify what Live Lite exposes before drawing conclusions about the full vocabulary. Record sources, versions, coverage and gaps. See the [Logic screenshot inventory and local Maschine comparison](LOGIC_TAG_REFERENCE.md). The full Twisted Tools crosswalk, official vocabulary comparisons and Live edition check are pending. Include the [five sound-design categories and starting terms](LOGIC_TAG_REFERENCE.md#sound-design-extension) in the vocabulary review.
2. Create a crosswalk from source terms to stable internal IDs, display names, synonyms, parent categories and supported evidence sources. Keep source-specific distinctions visible. Review redistribution terms before shipping any third-party lists or descriptions.
3. Select a pilot covering drums, percussion, instruments, synths, voices, loops, textures, effects and field recordings. Prioritize common browsing and replacement decisions. Test a few difficult distinctions such as open versus closed hats and percussion versus impacts. Expand toward 150–250 terms only if quality warrants it.
4. Distinguish things a listener can infer from things only the author knows. Preserve pack, artist, plug-in and production provenance as authored data. Prefer measurements for duration, onset and brightness where reliable. Preserve continuous axes such as Bright / Dark instead of treating both poles as simultaneous positive labels.

**Local evidence.** A read-only inspection of the Logic Pro Library metadata cache found 38,657 owned records. Of these, 4,271 had nonempty Apple tag groups, with 19 groups and 317 distinct label strings across groups. These include administrative and pack labels. The count does not cover every other form of Logic metadata or establish the complete Logic vocabulary.

| Observed Logic group | Distinct labels | Examples |
| --- | ---: | --- |
| Source | 73 | Synth, Drums, Voice, Percussion, Bass |
| Genres | 48 | House, Garage, Drill, Boom Bap |
| Effects | 28 | Reverb, Clean, Delay, Distortion |
| Playing Techniques | 26 | Picked, Muted, Plucked, Sidestick |
| Instrument Specifics | 20 | Pad, Lead, 808, Steel Strings |
| Sound Descriptors | 15 | Soft / Hard, Bright / Dark, Smooth / Rough |
| Development Over Time | 9 | Percussive, Decaying, Sustaining, Evolving |

**Exit check** — Review the crosswalk, pilot terms, unresolved aliases and coverage gaps before committing to default terminology. Avoid treating one installed collection as exhaustive.

## Phase 2 — Validate CLAP predictions offline

Start with locally available Logic audio and existing embeddings. The producer started the Maschine sample installation during Phase 1. After the download and library scan, refresh the inventory and verify which tagged entries resolve to audio before using them as test data.

- Give each term a stable ID such as `instrument.kick`, a category, aliases such as BD and bass drum, and multiple independently editable prompts. Separate search aliases from inference prompts. Renaming a display label should not force a rescore.
- Encode each prompt once per model revision and prompt version. Compare normalized audio and text vectors using cosine similarity. Test individual prompts against normalized prompt averages or another documented aggregation. Record the winning recipe per category.
- Build a representative listening set spanning tagged Logic sounds, other libraries, untagged files, confusing negatives, loops and isolated hits. Use existing tags as clues. Independently review examples, keep related sample variations together, and reserve held-out packs for evaluation. Missing authored tags are not negative evidence.
- Measure per-term precision, recall, coverage, common confusions and abstentions. Raw cosine scores are not probabilities. Calibrate thresholds and any margin between competing labels separately by category and interval type. Allow several compatible tags or none. Keep weak or ambiguous terms experimental.
- Measure scoring time, peak memory and disk growth on the current library. Compare a small and an expanded vocabulary. Avoid retaining the complete file-by-term score matrix.

**Exit check** — Save reproducible prompts, model and vocabulary revisions, a per-term report and representative false positives. Ship only terms that meet agreed quality targets. Verify that relabelling cached files reads no audio.

## Phase 3 — Build the shared local tag index

Use a common query interface with independent data owners.

| Source | Evidence | Initial behaviour |
| --- | --- | --- |
| Authored | Embedded metadata and existing tag groups | Read through existing paths. Preserve current semantics. |
| Semantic | CLAP prompt scores for a file or hit | First derived provider. Optional per library. |
| Acoustic | Versioned rules over FluCoMa measurements | Later provider. Keep raw measurements available. |
| Trained | Explicitly published Corpus predictions | Later provider. Keep dataset and model identity. |

- Store derived assignments in a separate machine-local database, proposed as `audio-file-derived-tags.sqlite`. Keep source audio, authored metadata, the embeddings database and song documents free of generated assignments.
- Identify a target by owning library, relative path, source revision and interval. Include detector identity and exact bounds for hits. Store term ID, provider, recipe and model revisions, score, decision threshold and evidence version. Distinguish pending, unavailable, failed, evaluated with no match, and matched.
- Index by provider, term and target for fast lookup in either direction. Read only current assignments. Version prompt sets independently so adding a term scores that term alone unless its category uses competing labels. Recompute affected groups when thresholds or competition change.
- Score in bounded background batches after successful embedding commits. Backfill existing vectors, resume after restart, support cancellation, retry and independent removal. Invalidate on source, bounds, model or recipe changes. Reject late results and retire missing sources. Respect nested-library ownership and offline state.
- Reuse [playback-aware library scheduling](TIMELINE.md#semantic-search-and-track-roll), interactive query priority and folder indicators. Distinguish embedding and tagging progress in list, grid, tooltips and session readback. Show coverage and disk use. Never silently enable hit detection, acoustic indexing or additional libraries.

**Exit check** — A disposable library survives restart, file edits, deletion, partial coverage, vocabulary edits, cancellation and model removal without stale matches. Verify offline operation and unchanged song and audio bytes.

## Phase 4 — Ordinary search and inspection

- Preserve `tag:` for authored evidence. Prototype `auto:kick` for semantic predictions, with separate future selectors for acoustic and trained sources. Decide final syntax after reviewing the existing query grammar. Do not silently broaden existing searches.
- Support aliases, category disambiguation, multiple filters and existing folder, pool, exclusion, name and property filters. Default repeated terms to intersection, consistent with existing tag queries. Define union explicitly before exposing it.
- Use indexed assignments to narrow the catalog before extra checks. A saved-label lookup should run without loading CLAP, decoding audio or scanning the vector table. Keep natural-language semantic search available for unlisted descriptions.
- Show source, matched term, score interpretation and coverage in inspection. Keep hit matches tied to their exact audition and placement interval. Whole-file labels must not automatically describe every hit.

**Exit check** — Compare results with the stored assignments and measure cold and warm query latency for `auto:kick`, `auto:kick auto:distorted` and `auto:metallic duration:..500ms`. Verify source isolation and unchanged authored searches.

## Phase 5 — Find Similar, Layer and Arrange Roll

- Make tag sources independently selectable. Start with explicit required terms and an optional same-category filter based on the original. Prefer instrument or source categories for replacement. Avoid accepting an unrelated sample solely because it shares a broad mood or effect.
- Apply scope, ownership, exclusions and required filters before reading candidate embeddings. Preserve per-original Filename, Family, Folder Name and Tags rules, randomized selection, repeated-asset consistency, source-range checks and atomic failure. Roll uses whole-file evidence. Find Similar and Layer can use interval evidence.
- Keep semantic strength, optional description, acoustic scoring and rhythm independent. Preserve all eight valid Layer brightness and decay combinations. Surface which filters narrowed the pool, how many candidates remain and which evidence is missing. Never silently relax required filters.
- Persist only explicit musical preferences and stable term references where appropriate. Preserve undo, redo and old projects. Report unavailable vocabulary on a different machine without silently changing the sound selection.

**Exit check** — Test semantic tags alone, combined with Filename, authored tags and acoustic filters, and with semantic ranking at 0%, mixed and 100%. Cover empty descriptions, missing tags, stale files, both Roll sources, restricted pools, repeated and trimmed regions, undo/redo and failure without partial edits. Compare the same frozen Roll fixture with and without tag narrowing. Reconsider Stage 2 only after measuring remaining latency.

## Phase 6 — Extend and personalise

1. Add editable custom vocabulary and local user confirmations or rejections. Preserve corrections separately from regenerated predictions. Reclassify existing vectors without retraining CLAP.
2. Add acoustic rules with explicit units, thresholds and versioning. Let users distinguish measured brightness from a semantic interpretation of brightness.
3. Offer opt-in publication of saved Corpus classifications. Map row IDs to versioned source identities and bounds. Invalidate published results when a dataset becomes stale or a model is removed. Keep cluster IDs and regression values separate unless explicitly mapped to meaningful tags.
4. Explore using reviewed CLAP suggestions as labelled Corpus examples. CLAP or hybrid feature datasets would need separate evaluation of scaling, distance metrics and current dataset limits. Defer this work until the independent providers are proven.

## Delivery and verification for every phase

- Keep implementation changes reviewable and commit verified milestones separately. This document is a plan only.
- For new controls, provide native UI, live-session operation and readback, and appropriate Agent access with approved-library boundaries. Consult the [command reference](AI_COMMANDS.md) and executable help first. Update the TOML catalog, generated guide, help and relevant feature guides together. Test actual Plan and Edit operations and UI/session round trips.
- Test with disposable projects and profiles. Run focused Rust tests, the real-model fixtures, release build, command-reference tests, catalog verification and lint checks. Measure large-library throughput, memory, storage, warm and cold latency, and playback responsiveness. Report macOS and Windows results separately.
- Preserve the normal project, unsaved work, cycle, playhead, playback and library opt-ins through any player rebuild. Close test instances and leave one updated normal player open.
