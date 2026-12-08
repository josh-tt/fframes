# Semantic matching verification on Apple Silicon

The native release was exercised with disposable project copies and a separate preferences directory. The 13-file listening fixture contained two kicks, hats, snares, percussion, a granular texture and four CAF loops. No normal library was opted in.

| Check | Observed result |
| --- | --- |
| Published 1 kHz fixture, 15 text labels | Beep probability 0.71863, published 0.7187. Repeated audio inference cosine exceeded 0.99999. The parity test also passed in a macOS sandbox denying all network access. |
| Whole-file indexing with playback running | 13 files in 10.15 s (1.28 files/s), 86,016-byte database, frame advanced from 1 to 305, zero reported unfilled audio frames. |
| File and default-hit coverage | 13 whole files and 1,448 detected hits, 6,873,088-byte SQLite file. Hit results retained source, index and exact bounds across restart. |
| Text searches | “a deep bass drum kick” ranked Sound Kick08 and Fat Analogue Kick first. “soft sustained ethereal ambient texture” ranked Granular Nebula C3 first. Repeating the first description restored its ranking. |
| Session round trip | Cold text search 2.25 s, warm text 60–63 ms, cached audio search 28 ms. These measurements include local CLI invocation and completion polling. |
| Exact scan | On a synthetic 4,096-vector SQLite fixture, scoring 2,048 eligible 512-dimensional vectors took 15.9–16.4 ms. This excludes inference and filesystem validation. |
| Memory | The full test player reached an observed resident size of about 2.8 GiB with a warm text encoder and hit indexing active. This is a whole-process sample, not an isolated model allocation or a guaranteed maximum. |
| Layer | All eight valid brightness/decay combinations ran with semantic matching off, at 0% and at 50%. The zero-strength result order matched the disabled order in every case. |
| Roll | The real-model Agent test passed all 64 combinations of Character, Rhythm, Filename, Family, Folder Name and Tags in an approved folder. Live tests covered both Roll sources, two placements of one asset, 0.1 s offset, 0.15 s duration, 1.5× rate, reverse, playback, undo and redo. Empty coverage left the document byte-identical and reported 0/11 indexed alternatives. |
| Agent | Plan text search with a scoped library mention returned only the two approved sources, even with all-libraries requested. Plan rejected Roll writes. Edit staged and committed the track preference and respected the approved-library indexing boundary. |
| Mac UI and live session | The track menu displayed a session-set 64% and description. An edit to 39% in the native menu appeared in live readback. The Layer pane displayed session-set 64%, then reported 72% and eight results after a UI edit. |
| Index lifecycle | Cancellation, resume, app restart, changed revisions, deletion and cache removal were exercised on disposable libraries. Other files retained their vectors. |

## Reproduce

From the repository root on macOS, point `FFRAMES_SEMANTIC_TEST_HOME` at a profile with the installed model. The native library test uses a temporary song, library and index. The live smoke test generates its own WAV fixtures in a temporary directory and opens a disposable copy of the project supplied on the command line.

```sh
export FFRAMES_SEMANTIC_TEST_HOME="$HOME/Library/Application Support/fframes Projects"
cargo test --release -p fframes-embeddings -- --include-ignored --nocapture
cargo test --release -p signal-lab -p fframes_native_player --no-default-features \
  --features fframes_native_player/metal,fframes_native_player/audio --lib --test command_reference
cargo test --release -p signal-lab -p fframes_native_player --no-default-features \
  --features fframes_native_player/metal,fframes_native_player/audio --lib \
  real_semantic_roll_combinations -- --ignored
cargo build --release -p signal-lab --bin fframes-projects
python3 fframes-native-player/tests/semantic_library.py target/release/fframes-projects \
  "/path/to/portable/project" "$FFRAMES_SEMANTIC_TEST_HOME"
python3 fframes-native-player/tools/command_catalog.py --check
```
