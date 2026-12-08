//! Read-only library detail view. Every interval uses source seconds and an exclusive end.
pub(crate) mod detail;
use super::{Workspace, document::Result, library::Source};
use serde_json::{Value, json};

impl Workspace {
    pub(crate) fn inspect_source(
        &mut self,
        source: Option<String>,
        region: Option<String>,
        slice: Option<usize>,
        set: detail::SliceSet,
    ) -> Result<()> {
        if source.is_none() && region.is_none() {
            self.detail.stop();
            if slice.is_some() {
                return Err("Choose a source before choosing a hit".into());
            }
            if let Some(b) = &mut self.browser
                && !b.inspection.is_null()
            {
                b.inspection = Value::Null;
                if b.editor {
                    b.processing_open = true;
                }
                b.scroll = b.inspection_scroll;
            }
            return Ok(());
        }
        let (s, offset) = match (source, region) {
            (Some(s), None) => (Source::parse(&s)?, None),
            (None, Some(id)) if slice.is_none() => {
                let doc = &self.song()?.doc;
                let r = doc
                    .arrangement
                    .tracks
                    .iter()
                    .flat_map(|t| &t.regions)
                    .find(|r| r.id == id)
                    .ok_or("Unknown region")?;
                (
                    doc.assets
                        .iter()
                        .find(|a| a.id == r.sample)
                        .and_then(|a| a.origin.clone())
                        .ok_or("This region has no registered library origin")?,
                    Some(r.mix.offset as f64),
                )
            }
            _ => return Err("Choose a library source or a region".into()),
        };
        let raw = self.library_sample_analysis(&s)?;
        set.validate()?;
        let mut data = &raw["audio_file_analysis"];
        let alt;
        if set.detector != detail::Detector::Onset {
            let db = rusqlite::Connection::open_with_flags(
                set.database(&self.prefs),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .map_err(|_| "Request this detector first")?;
            let sig = serde_json::to_string(
                &self
                    .catalog
                    .get(&s.library)?
                    .file_stamps
                    .as_ref()
                    .and_then(|m| m.get(&s.path)),
            )
            .unwrap();
            let record: String = db
                .query_row(
                    "SELECT data FROM records WHERE library=? AND path=? AND stamp=? AND version=4",
                    rusqlite::params![s.library, s.path, sig],
                    |r| r.get(0),
                )
                .map_err(|_| "Slice set unavailable for this source revision")?;
            alt = serde_json::from_str::<Value>(&record).map_err(|e| e.to_string())?;
            data = &alt["analysis"];
        }
        let slices = data["slices"].as_array();
        let hit = slice.or_else(|| {
            offset.and_then(|t| {
                slices?.iter().position(|h| {
                    h["start_seconds"].as_f64().is_some_and(|a| a <= t)
                        && h["end_seconds"].as_f64().is_some_and(|b| b > t)
                })
            })
        });
        let (start, end, families) = if let Some(i) = hit {
            let h = slices.and_then(|s| s.get(i)).ok_or("Hit unavailable")?;
            (&h["start_seconds"], &h["end_seconds"], &h["families"])
        } else {
            (
                &json!(0),
                &data["families"]["timing"]["duration_seconds"],
                &data["families"],
            )
        };
        let bounds = slices
            .into_iter()
            .flatten()
            .map(|h| json!([h["start_seconds"], h["end_seconds"]]))
            .collect::<Vec<_>>();
        let mut v = json!({"source":s.spec(),"source_stamp":self.catalog.get(&s.library)?.file_stamps.as_ref().and_then(|m|m.get(&s.path)),"slice":hit,"slice_set":set,"default_bounds":raw["audio_file_analysis"]["families"]["timing"]["onset_seconds"],"musical_estimate":raw["musical_estimate"],"source_offset":offset,"start":start,"end":end,"duration":data["families"]["timing"]["duration_seconds"],"bounds":bounds,"families":families,"status":raw["audio_file_analysis_status"],"version":raw["analysis_version"],"error":raw["error"],"online":self.catalog.indexed_path(&s).is_ok(),"metadata":self.library_sample_metadata(&s)?});
        if (hit.is_none() || set == Default::default())
            && let Some(info) = super::derived_tags::inspect(&self.prefs, &self.catalog, &s)
        {
            let ix = hit.map_or(-1, |i| i as i64);
            v["derived_tags"] = json!(
                info["labels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| r["slice"] == ix)
                    .collect::<Vec<_>>()
            );
        }
        self.select_editor()?;
        let b = self.browser.as_mut().unwrap();
        if b.inspection.is_null() {
            b.inspection_scroll = b.scroll
        }
        b.processing_open = false;
        b.source_label = format!("Libraries › {}", s.path);
        b.missing_take_plugins.clear();
        b.processing_input = json!({"library":s.spec(),"start":start,"end":end});
        b.inspection = v;
        super::note::annotate(&mut b.inspection["families"]);
        b.scroll = 0.;
        b.match_search = Value::Null;
        self.detail.stop();
        if raw["audio_file_analysis_status"] == "ready" {
            self.request_detail(detail::Request {
                waveform_only: true,
                start: start.as_f64(),
                end: end.as_f64(),
                ..Default::default()
            })?
        }
        Ok(())
    }
}

impl Workspace {
    pub(crate) fn request_detail(&mut self, r: detail::Request) -> Result<()> {
        let b = self
            .browser
            .as_ref()
            .ok_or("Inspect a library file first")?;
        let s = Source::parse(
            b.inspection["source"]
                .as_str()
                .ok_or("Inspect a library file first")?,
        )?;
        let l = self.catalog.get(&s.library)?;
        let stamp = l
            .file_stamps
            .as_ref()
            .and_then(|m| m.get(&s.path))
            .copied()
            .ok_or("No catalog revision")?;
        if !self.catalog.owns(l, &s.path) || l.files.binary_search(&s.path).is_err() {
            return Err("Sample no longer owned by this library".into());
        }
        let path = if l.root.join(&s.path).exists() {
            self.catalog.indexed_path(&s)?
        } else {
            l.root.join(&s.path)
        };
        if let Err(e) = self.detail.submit(s, path, self.prefs.clone(), stamp, r) {
            self.browser.as_mut().unwrap().inspection["detail"] =
                json!({"status":"failed","error":e});
            return Err(e);
        }
        self.browser.as_mut().unwrap().inspection["detail"] = self.detail.state.clone();
        Ok(())
    }
    pub(crate) fn poll_inspection(&mut self) -> bool {
        if !self.detail.poll() {
            return false;
        }
        let mut state = self.detail.state.clone();
        if let Some(f) = state.get_mut("families") {
            super::note::annotate(f);
        }
        let Some(b) = self.browser.as_mut() else {
            return false;
        };
        if b.inspection.is_null() {
            return false;
        }
        b.inspection["detail"] = state.clone();
        if state["status"] == "ready" && state["bounds"].is_array() {
            let set = serde_json::from_value(state["request"]["set"].clone()).unwrap_or_default();
            let source = b.inspection["source"].as_str().map(str::to_owned);
            if let Err(e) = self.inspect_source(source, None, None, set) {
                self.detail.state = json!({"status":"failed","error":e});
                if let Some(b) = &mut self.browser {
                    b.inspection["detail"] = self.detail.state.clone()
                }
            }
        } else if state["status"] == "ready" && state["waveform"].is_array() {
            b.inspection["waveform"] = state["waveform"].clone();
            if state["request"]["waveform_only"] == false {
                b.inspection["custom_range"] = state["range"].clone();
                b.inspection["families"] = state["families"].clone();
                b.inspection["slice"] = Value::Null;
                b.inspection["start"] = state["range"][0].clone();
                b.inspection["end"] = state["range"][1].clone()
            }
        }
        true
    }
}
