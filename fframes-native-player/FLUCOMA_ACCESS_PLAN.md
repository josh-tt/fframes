# Plan for FluCoMa access and library search

**Phase 2 implementation, 2026-12-04.** See [Library matches](LIBRARY_MATCHES.md) for available operations, verification and remaining scale checks. No commands in this plan have shipped unless explicitly identified as existing. This continues the [completed library analysis plan](LIBRARY_ANALYSIS_PLAN.md). The [measurement inventory](FLUCOMA.md) describes the current analyzer and lists the public FluCoMa objects by family.

## What users and AI should be able to do

Given a selected kick, find files or hits in its approved pool with a similar attack and a shorter tail, see why each matched and audition the results. Given a loop, inspect how its brightness changes within one hit, compare slice detectors, or separate the loop into harmonic and percussive audio. Let users do this from Libraries or a selected region and let an AI do it through the live session. Both must resolve the same sources and produce the same results.

Today every owned sample is queued for background analysis. The AI can already search paths and embedded tags, read a file or slice summary, and audition a library file. The cached MFCC, chroma and spectral shape vectors contain channel means. Frame trajectories are discarded. Roll is random within its eligible source. The [offline matching experiment](experiments/flucoma_samples.py) compared four standardized spectral features across eight sounds. It is evidence for a search design, not a live ranking service.

## 1. Inventory and shared operation contract

- Reconcile every object in the [upstream reference](https://learn.flucoma.org/reference/) with the pinned core revision, existing Rust bindings and our C++ adapter. Include buffer utilities, statistics and model operations. Identify host-specific examples or utilities that need an app equivalent and record any exclusions explicitly.
- Extend the existing machine-readable capability inventory. Track binding availability, actual provider and verified version separately from availability to users and AI. An operation can have automatic cached outputs, on-demand outputs, both, or no implementation yet. File readiness and null estimates remain separate. Record input types, supported parameters and defaults, output shapes, units, time coordinates and platform verification.
- Use that contract for an operation picker and live discovery. Route UI and live commands through the same typed handlers. Accept approved library files, specific detected slices, or project regions with explicit source bounds. Specify whether an input uses original media or rendered region processing. No implicit import, selection change or edit.
- Reuse authentic upstream bindings where available. Bind missing clients against the pinned C++ core. Label fframes calculations explicitly, including aggregation and distance ranking. Verify against an official CLI fixture where available or another official host with matching parameters. Keep experimental and unverified operations visibly marked.

### Evidence controls shared by Libraries and future chat

Offer **Use embedded metadata** and **Use audio analysis** as independent, request-scoped choices, both on by default. Show the effective choices and return which evidence actually contributed. Apply them to filtering, ranking, explanations and the evidence supplied to chat. An audio-derived estimate requires analysis to be enabled. If a future estimate combines several sources, all its inputs must be allowed. Keep filename and folder hints identifiable and independently excludable for blind comparisons. Identifiers needed to locate or audition a result are separate from ranking features.

Turning either choice off leaves automatic collection, stored records and other requests unchanged. With both off, pool navigation and explicit sample selection still work. If a requested similarity metric or filter requires a disabled source, explain which source is needed. Never silently re-enable it or substitute name matching. Test all four combinations with conflicting tags and estimates and a filename that gives away the key. Include both UI and live readback. Pausing background work would be a separate operational control.

## 2. Deliver useful similarity search first

Here **k** is the maximum number of ranked results requested. For a similarity query these are the nearest eligible samples under the chosen criteria. Return up to k and explain shortfalls. Phase 2 provides exact ranked results. Phase 4 offers a separate, opt-in KDTree operation on an explicitly fitted dataset. Musical-key inference is independent and does not gate this release.

- Add a read-only ranked query over the existing cache. Support song pool, track pool and explicit approved scope. Identify the reference file or slice, candidate granularity, hard filters, feature groups and weights, and maximum result count. Carry region source offsets through to the reference. Keep file matches and slice matches identifiable with source bounds and analysis version.
- Offer **Similar**, **Contrast** and **Layer** as editable starting points for one query. The Libraries UI and the AI can start from a preset or build the same query directly. Show and return the effective criteria so the user can see what a preset or chat request chose.
- For each property, allow matching or favoring difference from the reference. For ordered values such as duration or centroid, also allow higher, lower or within a range. A criterion can be a required filter or a weighted preference. Omitted properties do not influence ranking. For example, keep the attack close while favoring a different timbre. For a kick needing a click layer, favor a quick attack and more upper-frequency energy while requiring a short tail.
- For the kick example, filter to candidates with a shorter measured tail, then rank survivors by attack and timbre. Show that time to peak and time from peak to the last −20 dB crossing are proxies. A multi-hit loop can give a misleading whole-file tail. Let the user choose individual hits.
- Evaluate required filters first. For ordinary similarity, rank by exact weighted distance over standardized cached features. For mixed requests, score each preference in its requested direction before combining scores. Bound contrast rewards so a single extreme value cannot dominate. Specify the reference population for scaling, skip constant dimensions, balance vector groups, and report missing required evidence. Exclude self-matches, use deterministic tie-breaking and return eligible, ready, skipped and matched counts. Return IDs, measured values, units and score contributions. No decoding or reanalysis for a query on cached fields.
- In Libraries, add Find Similar from a file or hit, with scope, filters, weights, results and audition for the exact source interval. Provide the same live query, result IDs, browser readback and interval audition. Search and audition leave playback position, assignments and random Roll behavior unchanged.
- For Layer, offer **Reference**, **Candidate** and **Together** audition so users can hear what the candidate adds. Together starts the two requested intervals at the same preview time, respecting their source offsets. Enable it when one playable reference and one playable candidate are identified. Otherwise explain what is missing. Keep solo audition available in every preset. Expose the same audition choices and stop action live. Previewing a pair never imports it, places a region or moves the transport.
- Verify on a small hand-checkable fixture and the RDAM set. Exercise shorter-tail filtering, off-scope files, identical vectors, nulls, incomplete caches and deterministic ordering. Verify that changing only timbre from match to contrast changes the ranking while required tail limits still hold. Confirm identical UI and AI criteria yield the same order. Test Together on two slices with nonzero offsets and an offline candidate, and verify the arrangement and playhead remain unchanged. Benchmark whole-file and slice queries separately before adding an index.

### Large-library release checks

The [FluCoMa batch-processing guide](https://learn.flucoma.org/learn/batch-processing/) treats a segment as a source interval with an independently summarized descriptor. Preserve those identities across search and audition. Keep analysis jobs bounded and resumable. Test progress, cancellation and playback under load before raising worker concurrency.

The [FluCoMa KDTree reference](https://learn.flucoma.org/reference/kdtree/) requires fitting a dataset before querying it and warns that increasing dimension reduces the advantage over exact search. Benchmark fit time, memory and query latency on both file and hit populations. Keep the public radius semantics stable when adapting to FluCoMa, whose example uses zero to disable the radius limit. Our exact query uses an omitted radius for unlimited distance and zero for exact matches.

Use the [measured search fixtures and outstanding release checks](LIBRARY_MATCHES.md#scale-and-remaining-work) when evaluating large libraries. Report file count, slice count, cache size and storage medium alongside source bytes. Whole-library startup and initial signal analysis require separate tests from cached search latency.

## 3. Expand signal analysis and slicing

Delivered features and measured validation live in [Inspect a library sound](LIBRARY_INSPECTION.md). Library-wide alternate indexing, disk retention policy and long-file benchmarks remain release follow-ups.

- Add remaining descriptor outputs, alternative pitch estimators, envelopes, novelty and sinusoidal features, other slice detectors and upstream statistics. Expose file, slice and explicit time ranges. Store alternate segmentations under their own method and settings so existing slice numbers retain their meaning within their analysis version.
- Apply each enabled automatic summary pass to **every** owned sample. Version changes, cache invalidation and progress must be visible. Keep compact summaries in the shared cache. Expose frame curves with timestamps, units, parameters and bounded range reads. Benchmark disk cost before choosing which curves to retain for all files. Allow on-demand recomputation for custom settings. Publisher metadata remains independently readable.
- Give users a measurement and slice inspector with interval audition and curve display. Give AI the same values and controls without screenshots. Compare frame counts, curves, boundaries and summaries against official tools on tones, impulses, silence, the Cooh loop and short slices. Report unsupported estimates explicitly.

### Store musical interpretations separately from measurements

Add a machine-local SQLite table for versioned musical estimates alongside the shared analysis cache. Identify the source by owning library ID, relative path and file stamp. Identify the estimate by source range (whole file initially), estimator/version, parameter set and input analysis version. Reuse it across projects. A changed file or input version invalidates dependent estimates. An estimator upgrade can reuse current measurements if they contain all required inputs. Leave source audio, embedded tags and song documents unchanged.

Expose three distinct records in Libraries and live reads. An embedded musical key is a publisher claim. The 12 chroma bins are measured pitch-class weights summarized over time. A proposed `likely_musical_key` is an inference with tonic and mode, `likely_musical_key_confidence`, and estimator provenance. Keep pitched one-shot root-note estimates separate from tonal key. Do not silently resolve disagreements between estimates and tags. A sample's own tonal estimate belongs to that sample. Any future key or similarity result conditioned on a specific pool must also identify the pool and its version.

Evaluate the estimator on labeled tonal loops, ambiguous material, single notes, drums and silence. Document what confidence means, its scale and the threshold for withholding a key. Do not present an uncalibrated score as a probability. Return an unknown value and reason when evidence is insufficient. If whole-file chroma means prove inadequate, evaluate time-resolved inputs before shipping. Verify offline cache reuse, stale detection, and that disabling analysis excludes both the measurements and their musical estimates from a query.

## 4. Bind upstream dataset, model and utility operations

[Optional corpus tools](CORPUS_TOOLS.md) fit datasets and models on demand. The existing exact Similar, Contrast and Layer searches and random Roll retain their behavior.

- Start with FluCoMa DataSet, Standardize and KDTree. Define a dataset row as a stable file or versioned slice identity plus a named, ordered feature vector. Store the fitted scaler, feature choices, corpus scope and analysis versions with each saved search preset. Rebuild or mark it stale when its inputs change.
- Use the exact query in phase 2 for arbitrary weights. Try a fitted upstream KDTree for recurring nearest-neighbor queries. Keep mixed match/contrast requests on the exact scorer unless indexed results demonstrate equivalent rankings. Compare returned neighbors with the exact calculation on the same transformed points, including filters and ties, and measure latency. Keep the public search behavior independent of the chosen implementation.
- Expand by family to dataset queries, labels, statistics, scaling, clustering, classification, regression, dimensionality reduction and buffer operations. Provide persistent handles for datasets and models, fit/query or transform operations, save/load, deletion and job status. Expose these in the operation picker and live session. Cover fit/save/reopen/query round trips and invalid or stale inputs.

## 5. Expose decomposition and transformation as audio jobs

Implemented as optional [audio processing jobs](AUDIO_PROCESSING.md), including explicit component import, audition and application to the arrangement.

- Start with harmonic/percussive separation on a selected file, hit or region. Follow with sine/transient separation, NMF and upstream transformation clients. Use the existing bindings where available and extend the bridge for missing operations.
- Run work off the playback thread. Expose parameters, progress, cancellation and errors. Record source, channel handling, settings, backend version and output identities. Audition temporary results. Import or apply only on explicit request. Preserve originals, enforce track locks and use one undo step for a successful arrangement change. Redo must reuse the same result.
- Verify cancellation and failure leave the project untouched. Test mono/stereo, output duration and channels, offline input, undo/redo and save/reopen. Ship UI and live equivalents for submitting a job, inspecting it, auditioning results and applying them.

## Related future chat and arrangement work

Library reads, evidence controls and nearest-sample lookup belong in phases 1–2. Three operations use the arrangement engine and can ship independently: validate and apply batch track/region edits as one undoable transaction, compare mixes over a Cycle range from a snapshot without changing the live transport or mute/solo state, and apply undoable track gain at a distinct mix stage. A chat client should use the same operations as the UI. Reference-song groove inspection remains a separate design decision. Bundling a Python runtime is deferred. Library search, key estimation and the initial chat commands can proceed without it. Revisit packaging if a concrete user workflow needs it.

## Completion and release checks

Deliver in the order above, with the initial inventory and read-only search as the first usable release. Each phase updates session help, the command inventory, user documentation and demos. Verify UI actions via live readback and live actions in the open UI on disposable projects. Run native macOS and Windows tests. Include refresh during playback, forced exit/resume and drive removal during a scan as regression scenarios. Record observed responsiveness and any audio underruns under a specified load.

Claim full access only after auditing the pinned upstream inventory object by object. Each supported operation needs discoverable parameters, working inputs and outputs, a user workflow, a direct AI operation and a verification fixture. Publish outstanding gaps and explicit host-specific exceptions. Derived BPM, semantic tagging and Signalsmith stretching remain separate decisions.
