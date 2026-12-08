# Logic browser vocabulary and Maschine comparison

Working reference for [Phase 1 of the derived tags plan](DERIVED_TAGS_PLAN.md#phase-1--choose-a-producer-vocabulary). Transcribed from four user-supplied Logic screenshots on 8 December 2026. This records visible terms, not a final shipping dictionary or a claim of CLAP accuracy.

Each table compares the visible wording with exact label strings in the 19 Apple tag groups from the main Logic library cache. A dash means none in that column. Absence here says nothing about other Apple metadata fields, other packs or support in Logic. Rows follow the screenshot groupings where possible. Menu headings and weighted pairs are handled separately.

## Instruments

67 of 88 labels matched exactly.

| Seen in grouped metadata | Visible only in this comparison |
| --- | --- |
| Piano, Guitar, Bass | — |
| Drums, Kick, Snare, Hi-Hat, Cymbal, Tom, Ride, Crash | — |
| Percussion, Agogo, Block, Bongo, Cabasa, Cajon, Claps, Clave, Conga, Cowbell, Kalimba, Maracas, Shaker, Snap, Tambourine, Timbale, Triangle, Wind Chimes | Castanets, Guiro, Timpani |
| Synth, Lead, Pad | — |
| Keyboard, Accordion, Clavinet, Mellotron, Organ | Celesta, Harpsichord |
| Mallets, Bells, Chimes, Glockenspiel, Marimba, Vibraphone | Crotales, Gamelan, Xylophone |
| Strings, Violin, Other Strings | Double Bass, Cello, Viola |
| Brass, Trumpet | French Horn, Trombone, Tuba |
| Woodwinds, Clarinet, Flute, Saxophone, Other Winds | Bassoon, English Horn, Oboe, Piccolo |
| Voice, Choir, Female, Male | — |
| Soundscapes, Artificial | Realistic |
| Sound Effects, Foley, Futuristic, Impacts, Mechanical, Noise, People, Riser | Nature, Vehicles |

## Properties

41 of 44 labels matched exactly.

| Seen in grouped metadata | Visible only in this comparison |
| --- | --- |
| Acoustic, Electric, Electronic, Monophonic, Polyphonic, Full Kit, Kit Piece, Solo, Ensemble, Rhythmic, Arpeggiated, Reverse, Chord, Decaying, Sustaining, Upright, Grand, 808, Glide | — |
| Alto, Tenor, Baritone, Steel Strings, Bowed, Brushes, Fingers, Picked, Plucked, Closed, Legato, Muted, Open, Pedal, Rimshot, Sidestick, Staccato, Strummed, Swell, Vibrato | Fretless, Pizzicato, Slide |
| Swing, Track Stack | — |

Five additional visible menus are **Synthesis Type**, **Attack**, **Release**, **Feel** and **Part**. Their expanded options are not visible. Likely counterparts include synthesis labels under Instrument Specifics, Fast / Slow Attack, Short / Long Release, Loose / Tight and the Part group. Verify the actual menu mappings before adopting them.

## Genre

59 of 69 labels matched exactly.

| Seen in grouped metadata | Visible only in this comparison |
| --- | --- |
| Electronic Music | — |
| House, Acid House, Classic House, Disco House, Deep House, Electro House, Slap House, Tech House | Bass House, Nu-Disco |
| Techno | Acid Techno, Dub Techno, Minimal Techno |
| Bass Music, Drum'n'Bass, Dubstep, Future Bass | — |
| Hip Hop, Boom Bap, Drill, Trap | — |
| R&B, Classic R&B, Contemporary R&B, Disco, Funk | — |
| Rock, Hard Rock, Indie & Alternative, Metal, Punk | — |
| Regional, Asian, African, Caribbean | Indian, Irish & Celtic, Middle Eastern, Scandinavian |
| Latin, Reggaeton | Salsa |
| Afrobeats, Ambient, Blues, Chillwave, Chiptune, Cinematic, Classical, Country, Folk & Acoustic, Garage, Glitch, Jazz, Reggae & Ska, Synthpop, LoFi, Experimental, Pop, Vintage, 60s, 70s, 80s, 90s, Ballad, Singer / Songwriter, Chill | — |

## Descriptors

6 of 6 paired labels matched exactly.

| Seen in grouped metadata | Visible only in this comparison |
| --- | --- |
| Cold / Warm, Bright / Dark, Simple / Complex, Smooth / Rough, Tonal / Non-Tonal, Low / High | — |

The six pairs represent twelve visible endpoints. Preserve the numeric weights. Bright / Dark, for example, occurs with values of 0, 0.33, 0.66, 0.8 and 1 in this snapshot.

## Maschine and Twisted Tools

A read-only check of the local Maschine 2 catalog found 25,425 WAV entries. Of those, 20,729 had categories, 14,870 had modes, and 141 distinct category paths were used. Only 169 category-tagged WAV entries resolved to files at their recorded paths, including 162 with modes. The catalog can inform the terminology now. Verify file locations and category coverage before using those examples for evaluation.

Keep the existing Twisted Tools naming as an input to a crosswalk. No explicit Twisted Tools match was found in the checked Maschine vendor, author and filename fields. The local player had cached TT01 and LE05 entries but their registered folders were unavailable. Retrieve the original tag lists or mappings before deciding which terms to merge. Folder names and filename hints are weaker evidence than confirmed tags.

Prefer shared concepts with source-specific mappings. For example, Maschine’s Hi-Hat Closed can map to Logic’s Hi-Hat plus Closed. Keep meaningful distinctions when the source taxonomy has finer detail. Preserve author-supplied labels and separately test predicted ones.

## Sound design extension

Keep these five independent categories as the starting point for the Twisted Tools vocabulary review. A sound can have labels from several categories.

| Category | Starting terms |
| --- | --- |
| Material | Metal, Glass, Rubber, Organic |
| Action | Scrape, Crush, Shatter, Tear |
| Motion | Whoosh, Pass-by, Rise, Fall |
| Design | Glitch, Granular, Morph, Mutation |
| Function | Impact, Transition, UI, Ambience |

Keep category identity when terms overlap. For instance, Metal as a material and Metal as a genre need separate IDs. Compare the terms with the producer’s existing sound-design collections and test which can be predicted, measured or supplied only by the author.
