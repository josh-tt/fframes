# JIT-MPE S

The bundled ONNX weights and Rust frontend derive from [Frieve-A/jit-mpe](https://github.com/Frieve-A/jit-mpe/tree/08bbd5acbb223962895f847a86c2d47a36179896), S seed 1. The upstream [MIT notice](LICENSE) applies to code and trained weights. No training audio is included.

The native worker decodes packets at 44.1 kHz, averages stereo, and processes 32 hops per CPU call, keeping the per-file recurrent state. The hop is 882 samples (20 ms). The full head uses eight hops of lookahead and the immediate head covers the end. Only positive detections are retained. Evidence records contain decoded length, then sparse tick, count and MIDI pitch, tuning bucket and strength triples. Source hash and detector revision key evidence. Bump LABELS independently to recompute spans and search terms. A label is an interpretation of simultaneous pitch classes. Strength is model evidence, not a calibrated probability of a correct chord. Short, noisy and ambiguous chords may be missed.

## Reproduce the development comparison

With the pinned upstream checkout on PYTHONPATH, its inference dependencies, PyTorch 2.8 and ONNX installed, run from the workspace root. Export only when intentionally updating the weights and matching SHA-256 in harmonic.rs. Python is not used by the player.

```sh
python3 fframes-native-player/embeddings/jit/export.py
scratch=$(mktemp -d)
python3 fframes-native-player/embeddings/jit/reference.py "$scratch" /path/to/your/*.wav
cargo run --release -p fframes-embeddings --example jit_check -- "$scratch"/*.pcm
```

The comparison expands native ticks onto the reference 10 ms grid and checks active-pitch F1 ≥ 99% per fixture, with identical tuning buckets for matched detections. On macOS the synthetic chord sequence and silence, eight Logic sounds (Hollow Echoes piano, bass, kick, hat, percussion and vox, Angelic Warm Pad and Gentle Waves Piano Chords), and a mix gave 18,268 matched active cells with zero differences. This measures implementation parity. It does not establish transcription accuracy.
