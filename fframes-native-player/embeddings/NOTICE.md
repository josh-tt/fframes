# Local semantic model and runtime

The optional pack uses LAION CLAP HTSAT unfused, converted to ONNX by CodeBucket Solutions. The [pinned model export](https://huggingface.co/codebucketsolutions/clap-htsat-unfused-onnx/tree/59c01294eefe1dec2978aebbd6494c7eb1def888) supplies the audio encoder, RoBERTa text encoder, tokenizer and preprocessing metadata. Its Apache License 2.0 text is installed with the weights. Keep that license and attribution with any redistribution. The player downloads the pack only when requested. Model files are excluded from this repository.

The native CPU runtime is Microsoft ONNX Runtime. The Mac build uses version 1.31.0 via the Rust ort and ort-sys crates. See the [ONNX Runtime license](licenses/onnxruntime-LICENSE) and [third-party notices](licenses/onnxruntime-ThirdPartyNotices.txt). Hugging Face Tokenizers runs locally. [Rust dependencies and notices](licenses/Rust-dependencies.txt) lists the locked native dependency versions, license expressions and packaged notices.

## Reproducing inference

Run the following with a disposable preference directory to install and compare the model against the exporter's published 1 kHz tone fixture. The same command reuses and verifies previously installed files. No network is needed once all files match their pinned digests.

```sh
FFRAMES_SEMANTIC_TEST_HOME="$PWD/semantic-test-profile" cargo test --release -p fframes-embeddings -- --include-ignored --nocapture
```

Audio uses 48 kHz mono. Each ten-second window repeats a short final chunk in full and zero-fills the remainder, following the model's repeatpad convention. The encoder normalizes each window vector, averages windows with equal weight and normalizes the result. Signed dot products of unit vectors give cosine similarities. Exact opposite or zero queries cannot be normalized and produce an error.

See the [verification report](VERIFICATION.md) for native player checks, measured latency, indexing storage and reproducible tests.
