# What library analysis measures

Each registered sample has two independent records. The metadata command reads publisher tags. `get-library-sample-analysis LIBRARY_ID PATH` reads signal measurements. A ready result can have null fields. A corrupt file has a failed result and an error message. `list-libraries` shows progress for each pass. Refresh retries failures. All projects on the machine share the results.

## Every field in analysis version 3

The native worker resamples to 44.1 kHz and averages left and right channels for mono analysis. Stereo cancellation can affect measurements. File properties retain the source channel count and rate. The worker uses FluCoMa OnsetSlice, Loudness, STFT and YINFFT, with fframes computing the summaries below. It never consults filenames or tags. Playback and export use the original project audio.

| Output | Meaning |
| --- | --- |
| analysis_version, analysis_sample_rate_hz, channels | Algorithm identity, schema version and analysis signal format |
| window_samples, hop_samples | 1,024-sample Hann FFT window, advanced 256 samples per step |
| duration_seconds | Length of the decoded analysis signal |
| sample_peak_dbfs | Highest absolute mono sample level. Silence yields null |
| maximum_frame_loudness_db | Maximum K-weighted level over nonoverlapping 1,024-sample frames. This short-window measure is different from integrated LUFS or true peak |
| time_to_peak_seconds | Time from file start to the first absolute peak |
| peak_to_last_minus20db_seconds | Time after that peak until the final sample at or above one tenth of peak amplitude. Later hits and silence at the start affect these envelope summaries |
| mean_centroid_hz, mean_spread_hz | Magnitude-weighted spectral center and standard deviation |
| mean_skewness, mean_kurtosis | Standardized third and fourth spectral moments |
| mean_rolloff95_hz | Frequency below which 95% of spectral magnitude accumulates |
| mean_flatness_ratio, mean_crest_ratio | Geometric mean and maximum magnitude respectively, each divided by arithmetic mean |
| median_voiced_pitch_hz, voiced_frame_fraction | Median YINFFT estimate between 50 and 2,000 Hz with confidence ≥0.85. Requires at least three qualifying frames and at least half the active frames. The fraction reports coverage. This does not infer a musical key |
| mean_mel_power | 40 linear power bands from 20 Hz to Nyquist, averaged across active frames |
| mean_mfcc | 13 mean cepstral coefficients, C0 through C12. Orthonormal DCT-II of natural log Mel power, floored at 1e-12 |
| chroma | Twelve normalized spectral peak power bins in C through B order, referenced to A4 at 440 Hz. Diffuse percussion can also produce nonzero chroma |
| onset_count, onset_seconds | Number of detected attacks and ordered candidate slice positions in seconds from the beginning of the source. Detection uses power-spectrum difference, threshold 0.15, median filter 5 and two-hop debounce |

Spectral summaries average non-silent frame observations equally. Ends are zero-padded. Indeterminate values serialize as null. BPM estimation remains a separate detector decision. No source separation, similarity model or stretching runs during indexing.

## File and slice records

Version 3 groups fields under `families.timing`, `level`, `timbre` and `pitch`. The same four groups are calculated on independent audio windows for every detected onset, from the source start time of that attack to the next attack or end of file (exclusive). Envelope times inside a slice are relative to its start. The whole-file timing family also contains the onset list and count. Leading audio before the first detection contributes to the file summary. Silence has no synthetic hit. At 44.1 kHz each 1,024-sample window spans about 23 ms. Very short slices use zero padding and may lack a reliable pitch. A detector may split one drum sound several times or miss a soft attack.

Read `get-library-analysis-capabilities` for the [machine-readable inventory](analysis_capabilities.json). Its reserved names are stable places to add results later. Null means a supported estimate lacks evidence. Pending, stale and failed describe a file's processing state. Metadata remains separate. Use `get-library-sample-analysis LIBRARY_ID PATH --summary-only` for a compact record or `--slice 0` for the first detected hit. With neither option the reply includes all slices. Version 2 records can remain visible as stale until replaced.

## What is reserved and how to add it

| Reserved area | Work still needed |
| --- | --- |
| Tempo, meter-related timing and musical interpretation | Tempo, beat/downbeat tracking and loop bar counts require a rhythm detector and evaluation on loops and one-shots. Key, chords and MIDI require inference on top of features such as chroma. Pitch contours need frame-level storage. |
| Level, timbre and stereo | Integrated LUFS requires whole-file gating. True peak can use the existing Loudness binding with true-peak detection. Envelopes, novelty curves and sinusoidal peaks have bound algorithms but need stored time series. Stereo width, correlation and channel levels require keeping the channels separate. |
| Other slicing methods | AmpSlice, NoveltySlice and TransientSlice already have bindings. They need named segmentation results and verification. AmpGate needs an implementation or binding. |
| Classification and corpus queries | Semantic tags need labeled examples, rules or a model. Measured-field filtering, similarity, clustering and embeddings need feature normalization, an index and query operations. These belong to the corpus. |
| Decomposition and transformation | HPSS, sine and transient separation, NMF, AudioTransport, NMFFilter and NMFMorph have bindings. They need explicit jobs and managed audio outputs. NMFCross requires a binding or alternative implementation. No stems, transformed audio or stretched loops are generated by indexing. |
| Toolkit utilities | Dataset, statistics and buffer utilities listed below have no public app operations. They are implementation tools rather than additional sample fields. |

**Direct FluCoMa parity.** The app uses the pinned Rust wrapper for MelBands. Its safe API does not expose the C++ ChromaFilterBank, DCT or SpectralShape classes. Version 3 implements its own chroma, MFCC transform and spectral summaries. For exact agreement with FluCoMa clients, extend the pinned binding or a maintained fork. Add create/init/process/destroy wrappers in `flucoma-sys`, map checked Rust slices into the C++ tensor views, implement a safe owning Rust type with dimension checks and Drop, then match the upstream client's windowing, scaling, pitch reference and coefficient settings. Compare silence, single tones, chords and drum loops with reference outputs on macOS and Windows. Bump the analyzer version before replacing existing measurements. This requires no Python or C++ toolchain on end-user machines running a built app.

## Full public FluCoMa object inventory

The [official reference](https://learn.flucoma.org/reference/) groups the public objects below. Each name there links to its complete controls and outputs. These are toolkit capabilities. Only the measurements in the table above are computed for every library file.

| Family | Public objects |
| --- | --- |
| Sound descriptors | AmpFeature, BufNMFSeed, BufSTFT, Chroma, Loudness, MelBands, MFCC, NMFMatch, NoveltyFeature, OnsetFeature, Pitch, SineFeature, SpectralShape |
| Slice detection | AmpGate, AmpSlice, NoveltySlice, OnsetSlice, TransientSlice |
| Decomposition | BufNMF, HPSS, Sines, Transients |
| Transformation | AudioTransport, BufNMFCross, NMFFilter, NMFMorph |
| Statistics, data and models | BufStats, DataSet, DataSetQuery, Grid, KDTree, KMeans, KNNClassifier, KNNRegressor, LabelSet, MDS, MLPClassifier, MLPRegressor, Normalize, PCA, Plotter, RobustScale, SKMeans, Standardize, Stats, UMAP |
| Buffer utilities | BufCompose, BufFlatten, BufScale, BufSelect, BufSelectEvery, BufThreadDemo, BufThresh |

The [Rust binding coverage](https://github.com/emuell/flucoma-rs/blob/5c5d20f7777a7b0c18c69cdd65dec94a57602c98/STATUS.md) is narrower than the full toolkit. In particular, the seven spectral summaries here are fframes calculations on FluCoMa STFT magnitudes. Their units and averaging rules are defined above.

## Listening demo

Generate the local HTML report from a running app with the helper below. It embeds short audition copies so the browser can play the chosen source interval without accessing the library folder. Keep reports containing licensed samples local. Python and FFmpeg are used to build the report only.

```sh
python3 fframes-native-player/experiments/library_analysis_demo.py PLAYER OUTPUT.html LIBRARY_ID RELATIVE_FILE
```

Select a hit to see its four measurement families. Expand a vector to read the signed values. Bar heights show magnitude. The chroma bars run from C to B and their tooltips give the note names.
