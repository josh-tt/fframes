# What library analysis measures

Each registered sample has two independent records. The metadata command reads publisher tags. `get-library-sample-analysis LIBRARY_ID PATH` reads signal measurements. A ready result can have null fields. A corrupt file has a failed result and an error message. `list-libraries` shows progress for each pass. Refresh retries failures. All projects on the machine share the results.

## Every field in analysis version 2

The native worker resamples to 44.1 kHz and averages left and right channels for mono analysis. Stereo cancellation can affect measurements. File properties retain the source channel count and rate. The worker uses FluCoMa OnsetSlice, Loudness, STFT and YINFFT, with fframes computing the summaries below. It never consults filenames or tags. Playback and export use the original project audio.

| Output | Meaning |
| --- | --- |
| backend, analysis_version, analysis_sample_rate_hz, channels | Algorithm identity, schema version and analysis signal format |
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
| onset_count, onset_seconds | Number of detected attacks and ordered candidate slice positions in seconds from the beginning of the source. Detection uses power-spectrum difference, threshold 0.15, median filter 5 and two-hop debounce |

Spectral summaries average non-silent frame observations equally. Ends are zero-padded. Indeterminate values serialize as null. BPM estimation remains a separate detector decision. No source separation, similarity model or stretching runs during indexing.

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
