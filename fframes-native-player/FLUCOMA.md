# What library analysis measures

See [Find matching library files and hits](LIBRARY_MATCHES.md) for the Libraries browser and live search commands.


The [library inspector](LIBRARY_INSPECTION.md) also exposes on-demand measurements and a separate experimental musical estimate. The metadata command reads publisher tags. `get-library-sample-analysis LIBRARY_ID PATH` reads signal measurements. A ready result can have null fields. A corrupt file has a failed result and an error message. `list-libraries` shows progress for each pass. Refresh retries failures. All projects on the machine share the results.

## Which implementation produces each result?

The native analyzer calls FluCoMa C++ in process. The pinned `flucoma-rs` binding supplies the original five components. A [small C++ bridge](native/flucoma/descriptors.cpp) exposes three more upstream clients through a [Rust handle](src/projects/flucoma_clients.rs). Both builds pin flucoma-core at `0626d7a3438060965231f034eca07b981ec36fc4`. The official command-line programs are needed only for independent verification.

| Measurement | FluCoMa C++ called in the app | Work done in fframes |
| --- | --- | --- |
| Onsets, loudness, pitch, Mel bands | OnsetSlice, Loudness, YINFFT and MelBands respectively. STFT supplies spectra. | Schedule frames, convert detected positions to seconds, select confident pitch frames and summarize results per file and slice |
| MFCC | MFCCClient performs its STFT, log Mel filtering and DCT | Average 13 output channels |
| Chroma | ChromaClient performs its STFT and uses ChromaFilterBank | Average 12 sum-normalized output channels in upstream order |
| Seven spectral shape measurements | SpectralShapeClient performs its STFT and uses SpectralShape | Average seven output channels, retaining upstream units |
| Duration, sample peak and envelope timing | None required | Direct measurements of the decoded mono samples |

A supported field in the capability inventory means fframes can return it. Check its algorithm and binding entries for implementation provenance. For future FluCoMa integration work, prefer binding the upstream implementation. Discuss any substitute before adding it, identify its provider in the inventory and demo, and verify upstream parity before claiming it.

## How this relates to the Learn examples

The [batch-processing segment example](https://learn.flucoma.org/learn/batch-processing/) separates slicing, measurement, statistical summary and storage. Our equivalent stores records in SQLite and analyzes files in the background. We do not call FluCoMa DataSet or BufStats. The same article's HPSS example produces audio files, a separate operation from descriptor indexing.

The [pitch tutorial](https://learn.flucoma.org/learn/refining-pitch-analysis/) illustrates how confidence weighting and outlier rejection affect the summary. Our confidence threshold and median are fframes decisions. The [similarity tutorial](https://learn.flucoma.org/learn/why-scale/) is relevant to future similarity search because descriptor scales affect distances between sounds.

## Library scan scheduling

New or changed files use up to four low-priority analysis workers, capped at the available parallelism minus one with a minimum of one. Playback limits new work to two workers and keeps the 3 ms pause per file. In-flight files finish normally. Files over 16 MiB run alone to limit peak memory during whole-file decoding. One writer checks file stamps again and updates SQLite. Metadata extraction and backfilling rhythm profiles for previously cached files remain serial.

The ignored `library_worker_benchmark` test takes `FFRAMES_RHYTHM_BENCH`, a newline-separated list of audio paths. It copies the inputs into a disposable library, rotates the order of three scheduling configurations across three runs and compares the saved analysis JSON and rhythm frames for every file. It uses the playback flag without starting audio output.

## Every field in analysis version 4

The native worker resamples to 44.1 kHz and averages left and right channels for mono analysis. Stereo cancellation can affect measurements. File properties retain the source channel count and rate. The worker uses FluCoMa OnsetSlice, Loudness, STFT, YINFFT and MelBands, with fframes computing the summaries below. It never consults filenames or tags. Playback and export use the original project audio.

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
| mean_flatness_db, mean_crest_db | Mean upstream flatness and crest in dB |
| median_voiced_pitch_hz, voiced_frame_fraction | Median YINFFT estimate between 50 and 2,000 Hz with confidence ≥0.85. Requires at least three qualifying frames and at least half the active frames. The fraction reports coverage. This does not infer a musical key |
| mean_mel_power | 40 linear power bands from 20 Hz to Nyquist, averaged across active frames |
| mean_mfcc | 13 mean cepstral coefficients, C0 through C12. MFCCClient defaults with 40 Mel bands over 20 Hz to 20 kHz, averaged after the transform |
| chroma | Twelve pitch-class bins in A through G♯ order, with sum normalization per frame, referenced to A4 at 440 Hz. Diffuse percussion can also produce nonzero chroma |
| onset_count, onset_seconds | Number of detected attacks and ordered candidate slice positions in seconds from the beginning of the source. Detection uses power-spectrum difference, threshold 0.15, median filter 5 and two-hop debounce |

MFCC, Chroma and SpectralShape average every retained CLI-style frame. Each independent range uses a 1,024-sample window, 256-sample hop and half-window padding at both ends. We discard the client latency. Mel power and pitch continue to use active frames. Indeterminate values serialize as null. BPM estimation remains a separate detector decision. No source separation, similarity model or stretching runs during indexing.

## File and slice records

Version 4 groups fields under `families.timing`, `level`, `timbre` and `pitch`. The same four groups are calculated on independent audio windows for every detected onset, from the source start time of that attack to the next attack or end of file (exclusive). Envelope times inside a slice are relative to its start. The whole-file timing family also contains the onset list and count. Leading audio before the first detection contributes to the file summary. Silence has no synthetic hit. At 44.1 kHz each 1,024-sample window spans about 23 ms. Very short slices use zero padding and may lack a reliable pitch. A detector may split one drum sound several times or miss a soft attack.

Read `get-library-analysis-capabilities` for the [machine-readable inventory](analysis_capabilities.json). Its reserved names are stable places to add results later. Null means a supported estimate lacks evidence. Pending, stale and failed describe a file's processing state. Metadata remains separate. Use `get-library-sample-analysis LIBRARY_ID PATH --summary-only` for a compact record or `--slice 0` for the first detected hit. With neither option the reply includes all slices. Earlier-version records can remain visible as stale until replaced.

## What is reserved and how to add it

| Reserved area | Work still needed |
| --- | --- |
| Tempo, meter-related timing and musical interpretation | Tempo, beat/downbeat tracking and loop bar counts require a rhythm detector and evaluation on loops and one-shots. Chords and MIDI remain open. Pitch curves and experimental key estimates are available in the inspector. |
| Level, timbre and stereo | Integrated LUFS requires whole-file gating. True peak can use the existing Loudness binding with true-peak detection. The inspector exposes envelopes, novelty curves and sinusoidal peaks on demand. Stereo width, correlation and channel levels require keeping the channels separate. |
| Other slicing methods | Amplitude, novelty, transient and gate sets are available on demand. Library-wide alternate indexing is deferred. |
| Classification and corpus queries | Semantic tags need labeled examples, rules or a model. Measured-field filtering, similarity, clustering and embeddings need feature normalization, an index and query operations. These belong to the corpus. |
| Decomposition and transformation | The [audio processing jobs](AUDIO_PROCESSING.md) use upstream clients for HPSS, sines, transients, BufNMF, BufNMFCross, AudioTransport, NMFFilter and NMFMorph. None runs during library indexing. |
| Toolkit utilities | Dataset, statistics and buffer utilities listed below have no public app operations. They are implementation tools rather than additional sample fields. |

## Reference check on Cooh Chipbeat

On macOS the native version 4 record matched the official FluCoMa CLI 1.0.10 (`b16b311`, reported core `f1551f70`) for the full 44.1 kHz stereo loop and **all 87 detected slices**. We compared the mean of each CLI feature channel with its corresponding stored value. All 2,816 comparisons had zero observed absolute difference on this file. This verifies the saved summaries on this input. It does not establish cross-platform bitwise identity or validate the musical correctness of the onset detector.

To repeat, save the full live response from `get-library-sample-analysis` to a JSON file. Run the following against the same source. The script averages left and right into float mono and reads the actual output WAVs from the three official tools. It also checks their feature-frame counts.

```sh
python3 fframes-native-player/experiments/verify_flucoma_clients.py CLI_BIN_DIR Cooh_172BPM_Drums_Chipbeat.wav SESSION.json
```

Version 3 used local MFCC, chroma and spectral shape calculations. Version 4 replaces them, changes chroma ordering and stores flatness and crest in dB. The version change queues automatic reanalysis. Feature consumers should inspect the record version before comparing two values.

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

The [Rust binding coverage](https://github.com/emuell/flucoma-rs/blob/5c5d20f7777a7b0c18c69cdd65dec94a57602c98/STATUS.md) is narrower than the full toolkit. The bridge also exposes frame rows, upstream statistics, gate, novelty and transient segmentation. See the inspection guide for details.

## Listening demo

Generate the local HTML report from a running app with the helper below. It embeds short audition copies so the browser can play the chosen source interval without accessing the library folder. Keep reports containing licensed samples local. Python and FFmpeg are used to build the report only.

```sh
python3 fframes-native-player/experiments/library_analysis_demo.py PLAYER OUTPUT.html LIBRARY_ID RELATIVE_FILE
```

Select a hit to see its four measurement families. Expand a vector to read the signed values. Bar heights show magnitude. The chroma bars run from A to G♯ and their tooltips give the note names.

For planned user and AI access beyond the cached measurements, see the [FluCoMa access and library search plan](FLUCOMA_ACCESS_PLAN.md).

[Optional corpus tools](CORPUS_TOOLS.md) fit datasets and models on demand. The existing exact Similar, Contrast and Layer searches and random Roll retain their behavior.
