# Sample tag vocabulary · review draft 1

8 December 2026 · [Derived tags plan](../DERIVED_TAGS_PLAN.md) · [Logic browser screenshots](../LOGIC_TAG_REFERENCE.md)

**Recommendation.** Keep Logic’s familiar browsing groups. Use Battery and Maschine to refine drum articulations, sound effects and character. Preserve the original label and its source alongside each proposed mapping. A user searching for a hi-hat should be able to narrow to open or closed without having to learn a particular vendor’s spelling.

The initial inventory used metadata only. The subsequent pilot used cached audio vectors in a disposable database. The Maschine factory download was in progress. The Maschine catalog includes Battery and expansions. The counts below do not represent a completed Maschine factory installation.

## What the two catalogs actually add

| Distinct recorded WAV paths | All | With category | With mode | Both |
| --- | ---: | ---: | ---: | ---: |
| Battery 4 catalog | 27,245 | 26,544 | 2,545 | 2,540 |
| Maschine 2 catalog | 21,733 | 17,126 | 13,111 | 12,915 |
| Combined, counting shared paths once | 37,194 | 31,886 | 15,656 | 15,455 |

The two catalogs share 11,784 recorded paths. Match by exact recorded path for this inventory. Different paths can still contain identical audio. Keep shared samples and related packs together when splitting future calibration and evaluation sets. These are catalog entries, including offline files. The earlier Maschine-only count of 25,425 entries was a different snapshot. Recheck both catalogs after installation and scanning.

The [NI inventory](ni-terms.csv) contains 335 distinct category paths and 40 modes. Counts are per exact label. Parent rows do not include descendants. A path can have multiple labels. For example, Battery has 100 paths tagged *Drums → Kick → Distorted*. Maschine lists 92 paths with *Distorted* as a mode across instruments. Those counts cannot be treated as two sets of distorted kicks.

The [Logic inventory](logic-terms.csv) includes legacy loop fields and descriptive Apple groups. Of 38,657 owned records, 15,602 have loop categories, 14,410 have subcategories, 14,923 have genres, 15,175 have descriptors and 4,271 have grouped tags. These populations overlap. The older fields recover examples missing from the grouped labels, including Bass House (311), Celesta and Timpani. Omit artist, pack, plug-in and administrative groups from this research export. Counts for weighted fields indicate presence of the field only.

## How the proposed mapping works

The [crosswalk](crosswalk.csv) maps 307 NI and 114 Logic field/term combinations onto the [120-term vocabulary](vocabulary.csv). Match an entire source path within its field. Multiple IDs on a row describe separate facets. A mapping can capture only the broad parent while finer details await review. Unmapped labels stay available as authored evidence. Do not translate these rows into predictions automatically.

| Source evidence | Proposed handling |
| --- | --- |
| Battery *Drums → Hihat Closed → Acoustic* | Hi-Hat, Closed Hi-Hat and Acoustic |
| Maschine *Drums → Hi-Hat Closed* | Hi-Hat and Closed Hi-Hat |
| Logic *Hi-Hat* with technique *Closed* | Require both on the same target to propose Closed Hi-Hat. A standalone Closed tag is ambiguous. |
| Battery *Drums → Snare → Side Stick* and Maschine *Drums → Snare Side Stick* | Snare and Sidestick. Keep Rimshot separate. |
| Battery *Loops → Kick* | Loop and Kick. A kick appearing in a loop does not make the whole loop a suitable one-shot replacement. |
| NI *Sound Effects → Metal*, Logic genre *Metal*, NI mode *Metallic* | Material, genre and perceived texture each have their own ID. |
| Logic genre *Glitch* and NI *One Shots → Glitch* | Keep musical genre separate from sound design. |
| NI *One Shots → Drill* | Preserve One Shot. Leave Drill unresolved rather than inferring a genre. |
| Logic *Bright / Dark* | Keep the axis and weight. Test the relationship with brightness measurements before deriving labels. |

For Roll, match the instrument or sound family first. Offer articulation as a separate restriction. Treat format as a separate decision. Do not require the same processing or mood by default. Each original still gets its own ranking and random draw.

## First CLAP listening test · 47 candidates

| Group | Proposed terms |
| --- | --- |
| Drums and playing techniques | Kick, Snare, Hi-Hat, Closed Hi-Hat, Open Hi-Hat, Clap, Snap, Tom, Ride, Crash, Rimshot, Sidestick |
| Percussion | Shaker, Tambourine, Cowbell, Conga, Bell |
| Instruments | Synth Bass, Electric Bass, Acoustic Guitar, Electric Guitar, Piano, Electric Piano, Organ, Violin, Flute, Synth Pad, Synth Lead |
| Voice and patterns | Voice, Choir, Drum Loop |
| Environment and texture | Mechanical, Nature, Vehicles, Noise, Crackle, Metallic |
| Processing | Distortion, Reverb, Delay |
| Sound design | Scrape, Shatter, Whoosh, Rise, Glitch, Impact, Ambience |

The vocabulary supplies one starting prompt per pilot ID. Search aliases are for users. Test competing prompts and difficult negatives before selecting any default tags. Scrape, Shatter and Whoosh have no direct mapping here. Use reviewed Twisted Tools examples for these. A catalog match for the other 44 is a lead for evaluation, not proof of recognition or audio availability.

The remaining 73 concepts have separate roles. Eight are browsing groups, six are measurement candidates, 13 retain authored evidence only for now and 46 need further review. All 20 initial sound-design terms are preserved across Material, Action, Motion, Design and Function. Additional Twisted Tools terms and the Live comparison remain open. Keep the vocabulary extensible without requiring users to install any particular library.

## Reproduce and extend

Run from this directory with a registered Logic library ID. The script reads the two local Native Instruments databases and the native player metadata cache in read-only mode. It writes only aggregated CSV reports. Use a separate output directory for the next snapshot.

```sh
python3 inventory.py --library LOGIC_LIBRARY_ID --out /tmp/fframes-tag-comparison
```

Compare the new inventories with this snapshot before editing the curated vocabulary or crosswalk. Verify the new factory content root and usable audio separately. Review third-party terminology before distributing any lists. The next evaluation should contrast closed and open hats, sidesticks and rimshots, claps and snaps, cymbal crashes and designed impacts, and instrument tone versus genre. Record abstentions and false positives by pack. Do not choose thresholds from counts alone.

## Pilot v1 · offline evaluation

The [Live manual](https://www.ableton.com/en/live-manual/12/working-with-the-browser/) describes grouped filters, automatic tags and editing. [Pack updates](https://help.ableton.com/hc/en-us/articles/12955161906076-Updated-Packs-in-Live-12) can affect coverage. Live Lite coverage and the complete Twisted Tools crosswalk remain unverified.

Run `cargo run --release -p fframes-embeddings --example tag_eval -- PROFILE SCRATCH_DB LIBRARY_ID`, then `python3 report.py SCRATCH_DB METADATA_DB LIBRARY_ID` from this directory. Keep the scratch database private. The [comparison](results.csv) covers 38,571 cached Logic file vectors. The first prompt produced 42,769 labels on 33,726 files. The normalized two-prompt mean produced 52,001 on 35,114, abstaining on 3,457. Both use a provisional cosine floor of 0.28 and a single winner among competing sound types. Texture, design and effects can coexist. Overlap counts use exact stamped positive category, subcategory and grouped clues. Unlabelled examples are unknown.

The mean is the experimental recipe. Higher coverage alone cannot establish accuracy. No term has passed independent held-out listening review (at least 30 independent predictions and 90% precision per term and interval type). Split by pack and keep variations together before judging precision, recall and confusions. No hit or Maschine audio quality claims are made.

### Mac performance check

Run the ignored native test `benchmark_cached_tags` with `FFRAMES_SEMANTIC_TEST_HOME` pointing to an installed profile and `FFRAMES_TAG_LIBRARY` set to a catalog ID. It snapshots the embedding database and uses temporary tag storage. The timer starts after copying and reading the catalog. With 38,571 whole files, two runs took 12.27 s during a concurrent build and 3.27 s on the final run. The SQLite file occupied 27,082,752 bytes. Peak resident memory for the complete final test process was 906,067,968 bytes, including model inference and fixture setup.

| Lookup | File count | First call | Warm median |
| --- | ---: | ---: | ---: |
| `auto:kick` | 2,535 | 16.2 ms | 16.2 ms |
| `auto:kick auto:distorted` | 59 | 37.0 ms | 35.7 ms |
| `auto:metallic` | 2,073 | 13.3 ms | 13.2 ms |

These are indexed tag lookups with catalog stamp checks. The OS cache was not flushed. Browser rendering, duration filtering, playback and Roll are outside the lookup timer.

### Roll comparison

On a disposable Mac project with 50 regions and two original assets, four whole-track Rolls with undo between runs had a median of 1.005 s at 50% semantic strength and a blank description. The same fixture with `auto:drums` required took 0.403 s median. The tag filter narrowed 38,656 candidates to 11,412 for each original before scoring. The frozen library contained 38,571 indexed files and 86 pending files. This measures a deliberately restricted search. It does not imply that the restricted candidate set fits every musical use.
