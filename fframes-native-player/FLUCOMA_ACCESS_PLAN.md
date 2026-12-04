# Plan for FluCoMa access and library search

**Proposed, 2026-12-04.** No commands in this plan have shipped unless explicitly identified as existing. This continues the [completed library analysis plan](LIBRARY_ANALYSIS_PLAN.md). The [measurement inventory](FLUCOMA.md) describes the current analyzer and lists the public FluCoMa objects by family.

## What users and AI should be able to do

Given a selected kick, find files or hits in its approved pool with a similar attack and a shorter tail, see why each matched and audition the results. Given a loop, inspect how its brightness changes within one hit, compare slice detectors, or separate the loop into harmonic and percussive audio. Let users do this from Libraries or a selected region and let an AI do it through the live session. Both must resolve the same sources and produce the same results.

Today every owned sample is queued for background analysis. The AI can already search paths and embedded tags, read a file or slice summary, and audition a library file. The cached MFCC, chroma and spectral shape vectors contain channel means. Frame trajectories are discarded. Roll is random within its eligible source. The [offline matching experiment](experiments/flucoma_samples.py) compared four standardized spectral features across eight sounds. It is evidence for a search design, not a live ranking service.

## 1. Inventory and shared operation contract

- Reconcile every object in the [upstream reference](https://learn.flucoma.org/reference/) with the pinned core revision, existing Rust bindings and our C++ adapter. Include buffer utilities, statistics and model operations. Identify host-specific examples or utilities that need an app equivalent and record any exclusions explicitly.
- Extend the existing machine-readable capability inventory. Track binding availability, actual provider and verified version separately from availability to users and AI. An operation can have automatic cached outputs, on-demand outputs, both, or no implementation yet. File readiness and null estimates remain separate. Record input types, supported parameters and defaults, output shapes, units, time coordinates and platform verification.
- Use that contract for an operation picker and live discovery. Route UI and live commands through the same typed handlers. Accept approved library files, specific detected slices, or project regions with explicit source bounds. Specify whether an input uses original media or rendered region processing. No implicit import, selection change or edit.
- Reuse authentic upstream bindings where available. Bind missing clients against the pinned C++ core. Label fframes calculations explicitly, including aggregation and distance ranking. Verify against an official CLI fixture where available or another official host with matching parameters. Keep experimental and unverified operations visibly marked.

## 2. Deliver useful similarity search first

- Add a read-only ranked query over the existing cache. Support song pool, track pool and explicit approved scope. Identify the reference file or slice, candidate granularity, hard filters, feature groups and weights, and maximum result count. Carry region source offsets through to the reference. Keep file matches and slice matches identifiable with source bounds and analysis version.
- For the kick example, filter to candidates with a shorter measured tail, then rank survivors by attack and timbre. Show that time to peak and time from peak to the last −20 dB crossing are proxies. A multi-hit loop can give a misleading whole-file tail. Let the user choose individual hits.
- Start with an exact weighted distance over standardized cached features. Specify the reference population for scaling, skip constant dimensions, balance vector groups, and report missing required evidence. Exclude self-matches, use deterministic tie-breaking and return eligible, ready, skipped and matched counts. Return IDs, measured values, units and score contributions. No decoding or reanalysis for a query on cached fields.
- In Libraries, add Find Similar from a file or hit, with scope, filters, weights, results and audition for the exact source interval. Provide the same live query, result IDs, browser readback and interval audition. Search and audition leave playback position, assignments and random Roll behavior unchanged.
- Verify on a small hand-checkable fixture and the RDAM set. Exercise shorter-tail filtering, off-scope files, identical vectors, nulls, incomplete caches and deterministic ordering. Compare UI and AI results. Benchmark whole-file and slice queries separately before adding an index.

## 3. Expand signal analysis and slicing

- Add remaining descriptor outputs, alternative pitch estimators, envelopes, novelty and sinusoidal features, other slice detectors and upstream statistics. Expose file, slice and explicit time ranges. Store alternate segmentations under their own method and settings so existing slice numbers retain their meaning within their analysis version.
- Apply each enabled automatic summary pass to **every** owned sample. Version changes, cache invalidation and progress must be visible. Keep compact summaries in the shared cache. Expose frame curves with timestamps, units, parameters and bounded range reads. Benchmark disk cost before choosing which curves to retain for all files. Allow on-demand recomputation for custom settings. Publisher metadata remains independently readable.
- Give users a measurement and slice inspector with interval audition and curve display. Give AI the same values and controls without screenshots. Compare frame counts, curves, boundaries and summaries against official tools on tones, impulses, silence, the Cooh loop and short slices. Report unsupported estimates explicitly.

## 4. Bind upstream dataset, model and utility operations

- Start with FluCoMa DataSet, Standardize and KDTree. Define a dataset row as a stable file or versioned slice identity plus a named, ordered feature vector. Store the fitted scaler, feature choices, corpus scope and analysis versions with each saved search preset. Rebuild or mark it stale when its inputs change.
- Use the exact query in phase 2 for arbitrary weights. Try a fitted upstream KDTree for recurring feature sets. Compare returned neighbors with the exact calculation on the same transformed points, including filters and ties, and measure latency. Keep the public search behavior independent of the chosen implementation.
- Expand by family to dataset queries, labels, statistics, scaling, clustering, classification, regression, dimensionality reduction and buffer operations. Provide persistent handles for datasets and models, fit/query or transform operations, save/load, deletion and job status. Expose these in the operation picker and live session. Cover fit/save/reopen/query round trips and invalid or stale inputs.

## 5. Expose decomposition and transformation as audio jobs

- Start with harmonic/percussive separation on a selected file, hit or region. Follow with sine/transient separation, NMF and upstream transformation clients. Use the existing bindings where available and extend the bridge for missing operations.
- Run work off the playback thread. Expose parameters, progress, cancellation and errors. Record source, channel handling, settings, backend version and output identities. Audition temporary results. Import or apply only on explicit request. Preserve originals, enforce track locks and use one undo step for a successful arrangement change. Redo must reuse the same result.
- Verify cancellation and failure leave the project untouched. Test mono/stereo, output duration and channels, offline input, undo/redo and save/reopen. Ship UI and live equivalents for submitting a job, inspecting it, auditioning results and applying them.

## Completion and release checks

Deliver in the order above, with the initial inventory and read-only search as the first usable release. Each phase updates session help, the command inventory, user documentation and demos. Verify UI actions via live readback and live actions in the open UI on disposable projects. Run native macOS and Windows tests. Include refresh during playback, forced exit/resume and drive removal during a scan as regression scenarios. Record observed responsiveness and any audio underruns under a specified load.

Claim full access only after auditing the pinned upstream inventory object by object. Each supported operation needs discoverable parameters, working inputs and outputs, a user workflow, a direct AI operation and a verification fixture. Publish outstanding gaps and explicit host-specific exceptions. Derived BPM/key, semantic tagging and Signalsmith stretching remain separate decisions.
