# Optional FluCoMa corpus tools

Open **Libraries → … → Corpus tools**. Fit a file dataset or a hit dataset for the current folder. At the library root this uses all registered libraries. The default three columns measure brightness (spectral centroid), flatness, and time to peak. A fit saves a local snapshot. It does not change a song, pool assignment, Roll, playback, background analysis, or ordinary Similar / Contrast / Layer search.

Choose **Saved datasets and models** to reopen a handle. Select a model to see its output. Rows and columns are numbered from zero. The operations accept row numbers, column numbers or labeled examples as indicated. Press Enter to submit an input, or Escape to discard it. **Custom operation (JSON)** accepts the same requests as the live command, including custom ordered features, folder scope and output pagination.

## Live interface

Send one JSON argument to `run-corpus-operation`. It immediately returns a job ID. Poll `get-corpus-job ID` until complete, failed or cancelled. `cancel-corpus-job ID` requests cancellation. A running upstream numerical call finishes before the worker can observe cancellation. Only one job runs at a time. Read the current browser and selected handles through `get-library-browser`. Open it with `set-corpus-browser true`.

```json
{"operation":"fit","name":"Kick character","scopes":["LIBRARY_ID/Drums"],"features":["time_to_peak_seconds","mean_centroid_hz"],"hits":false}
```

Use the returned dataset ID in subsequent calls. Scopes use registered library IDs and optional relative folder paths. Overlapping roots follow the normal ownership rule. Fits read ready, versioned file or default-onset hit measurements. Rows missing a requested feature are omitted. Inspect coverage, resolved columns, means and scales with `describe`. Vector features expand in component order. Each row identifies its source and optional slice and carries bounds in seconds. Use its dataset ID when referring to a row ordinal.

| Operation | Arguments and result |
|---|---|
| list | Saved dataset and model names and IDs |
| fit | Name, scopes, ordered matching feature names, optional hits flag |
| describe / rows | Dataset summary or a page of row identities |
| neighbors | Dataset, reference row and k (1–200). Optional case-insensitive path substring `contains`, inclusive `radius` in standardized Euclidean distance, and `exact` for comparison. The reference row is excluded and equal distances resolve by row number. |
| filter | Dataset, zero-based column, comparison (`==`, `!=`, `<`, `<=`, `>`, `>=`) and numeric value in the column's original units |
| stats | Dataset and column. Returns upstream Stats and the name of each statistic. |
| buffer | Dataset, optional standardized flag. Returns frames in column order. Supply `flatten:"rows"` or `"columns"` for a single float32 BufFlatten output. This buffer contains descriptor values. |
| fit_model | Dataset, model name and a model recipe (examples below). Saves outputs and returns a model ID. |
| predict | Dataset, model_id and either a dataset row or an external raw vector in the original column order |
| model_rows | Dataset and model_id. Returns output alongside each source identity. |
| delete_model / delete | Delete a saved model, or a dataset and its dependent models. Song and library files stay unchanged. |

Rows, model_rows, buffer and filter accept an optional zero-based offset and return up to 50 rows. A fit accepts up to 100,000 complete rows and eight million scalar values. Use narrower folders or file-level rows for larger libraries. Search timing in microseconds covers neighbor lookup, filtering and sorting inside the worker, excluding session dispatch and snapshot loading.

### Model recipe examples

```json
{"kind":"kmeans","clusters":4}
{"kind":"pca","dimensions":2}
{"kind":"classify","labels":{"3":"kick","9":"rim"}}
{"kind":"regress","values":{"3":0.2,"9":0.9},"k":2}
```

K-means returns numeric cluster IDs. PCA returns projected coordinates. Classification uses the nearest labeled exemplar. Regression averages the k nearest labeled numeric examples. Labels are supplied by the user or AI and stored with that model. They never become file metadata or inferred genre tags.

### Storage and semantics

The separate machine-local database `flucoma-corpus-v1.sqlite` stores ordered rows, fitted scaler, analysis version, scoped file manifest, model recipes and row predictions. The worker holds one native dataset and its tree in memory. Reopening recreates the tree using the saved scaler. Existing row predictions are saved. An external vector prediction recreates the requested model from its saved training recipe and uses the training scaler. When scoped files or measurement readiness change, queries reject the stale dataset. Fit a fresh handle and delete the old one when convenient.

KDTree ranks by Euclidean distance with equally weighted standardized columns. The existing exact library matching command retains its independent per-property weights, directional preferences, evidence controls, scopes and explanations. The exact option **inside the corpus tool** compares the same fitted points as the tree, which makes ranking parity measurable. A corpus fit is never required to use the existing library.

## Verification

On the two-pack Cooh and Analogue Microcosm fixture, separate three-column fits covered 698 whole files and 42,163 default-onset hits. Five references per dataset, including a path-filtered query, produced identical top-eight row IDs with the tree and its exact comparator. Median worker lookup time on the hit dataset was 0.31 ms indexed and 0.95 ms scanning. These are warm lookup measurements on one Mac, not estimates for a terabyte library.

The native regression fixture covers duplicate points, boundary ties, inclusive zero radius, filtering, saved scaler and model reload, predictions, both flatten axes, stale inputs and cascading deletion. A disposable native preview also verified UI Fit through live readback and reopening the picker through the session. The project document remained byte-identical.
