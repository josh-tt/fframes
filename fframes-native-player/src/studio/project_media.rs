//! Project-local sample catalog and the native counterpart of the web Media list/grid.
use super::*;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct ProjectMedia {
    loaded: BTreeMap<String, (f32, u32)>,
    entries: std::cell::OnceCell<Vec<MediaEntry>>,
}
#[derive(Serialize)]
pub(crate) struct MediaEntry {
    key: String,
    missing: bool,
    duration_seconds: Option<f32>,
    sample_rate: Option<u32>,
    tracks: Vec<Usage>,
    #[serde(skip)]
    detail: String,
}
#[derive(Serialize)]
struct Usage {
    #[serde(skip)]
    label: String,
    track_id: String,
    name: String,
    regions: usize,
}

impl ProjectMedia {
    pub fn from_provider<'m>(media: Option<&'m dyn MediaProvider<'m>>) -> Self {
        Self {
            loaded: media
                .into_iter()
                .flat_map(|m| m.get_all_audio_data())
                .filter_map(|(data, key)| {
                    let AudioData::Preloaded(data) = data else {
                        return None;
                    };
                    Some((
                        key.to_owned(),
                        (data.duration_in_seconds(), data.sample_rate),
                    ))
                })
                .collect(),
            entries: Default::default(),
        }
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.loaded.keys()
    }
    pub fn invalidate(&mut self) {
        self.entries.take();
    }
    pub fn entries(&self, project: &fframes::SampleArrangement) -> &[MediaEntry] {
        self.entries.get_or_init(|| {
            let mut uses: BTreeMap<&str, Vec<Usage>> = self
                .loaded
                .keys()
                .map(|key| (key.as_str(), Vec::new()))
                .collect();
            for track in &project.tracks {
                let mut counts = BTreeMap::new();
                for region in &track.regions {
                    *counts.entry(region.sample.as_str()).or_insert(0) += 1;
                }
                for (key, regions) in counts {
                    uses.entry(key).or_default().push(Usage {
                        label: format!("Track · {}", track.name),
                        track_id: track.id.clone(),
                        name: track.name.clone(),
                        regions,
                    });
                }
            }
            let mut entries: Vec<_> = uses
                .into_iter()
                .map(|(key, tracks)| {
                    let info = self.loaded.get(key);
                    MediaEntry {
                        key: key.into(),
                        missing: info.is_none(),
                        duration_seconds: info.map(|x| x.0),
                        sample_rate: info.map(|x| x.1),
                        detail: info.map_or_else(
                            || "Missing sample".into(),
                            |(s, hz)| format!("{s:.2} s · {hz} Hz"),
                        ),
                        tracks,
                    }
                })
                .collect();
            entries.sort_by_key(|e| !e.missing);
            entries
        })
    }
}

impl StudioLayout {
    pub fn media_panel(&self) -> Option<Rect> {
        (!self.portrait && self.stage.left > 0.)
            .then(|| Rect::from_ltrb(0., 0., self.stage.left, self.stage.bottom))
    }
    fn media_layout_buttons(panel: Rect) -> [(bool, Rect); 2] {
        [false, true].map(|grid| {
            (
                grid,
                Rect::from_xywh(panel.right - if grid { 34. } else { 62. }, 8., 26., 24.),
            )
        })
    }
    pub fn media_hit(&self, point: Point) -> Option<Control> {
        let panel = self
            .media_panel()
            .filter(|p| p.contains(point) && point.y < p.bottom - 6.)?;
        Some(
            Self::media_layout_buttons(panel)
                .into_iter()
                .find(|(_, r)| r.contains(point))
                .map_or(Control::Bar, |(g, _)| Control::MediaGrid(g)),
        )
    }
    fn media_rows(
        &self,
        model: &Studio,
        panel: Rect,
        mut visit: impl FnMut(&MediaEntry, Rect),
    ) -> f32 {
        let grid = model.media_grid;
        let cols = if grid {
            ((panel.width() - 12.) / 135.).floor().max(1.) as usize
        } else {
            1
        };
        let w = (panel.width() - 16.) / cols as f32;
        let mut top = 44.;
        for row in model.project_media.entries(&model.arrangement).chunks(cols) {
            let height = (if grid { 97. } else { 42. })
                + 15. * row.iter().map(|e| e.tracks.len().max(1)).max().unwrap_or(1) as f32;
            for (i, e) in row.iter().enumerate() {
                let rect =
                    Rect::from_xywh(8. + i as f32 * w, top - model.media_scroll, w - 4., height);
                if rect.bottom > 42. && rect.top < panel.bottom {
                    visit(e, rect);
                }
            }
            top += height;
        }
        (top - panel.height()).max(0.)
    }
    pub fn media_scroll_limit(&self, model: &Studio) -> f32 {
        self.media_panel()
            .map_or(0., |p| self.media_rows(model, p, |_, _| {}))
    }
    pub(super) fn draw_project_media(&self, ui: &Ink, model: &Studio) {
        let Some(panel) = self.media_panel() else {
            return;
        };
        ui.canvas.save();
        ui.canvas.clip_rect(panel, None, false);
        ui.fill(panel, SURFACE);
        ui.text("Project Media", 14., 24., 15., TEXT, true);
        for (grid, r) in Self::media_layout_buttons(panel) {
            ui.round(
                r,
                if grid == model.media_grid {
                    LINE
                } else {
                    CANVAS
                },
                6.,
            );
            for y in 0..2 {
                for x in 0..if grid { 2 } else { 1 } {
                    ui.fill(
                        Rect::from_xywh(
                            r.left + 7. + x as f32 * 7.,
                            r.top + 7. + y as f32 * 6.,
                            if grid { 5. } else { 12. },
                            if grid { 4. } else { 2. },
                        ),
                        QUIET,
                    );
                }
            }
        }
        ui.canvas.clip_rect(
            Rect::from_ltrb(0., 42., panel.right, panel.bottom.max(42.)),
            None,
            false,
        );
        if model.project_media.entries(&model.arrangement).is_empty() {
            ui.text("No project samples", 14., 65., 12., QUIET, false);
        }
        self.media_rows(model, panel, |entry, r| {
            let grid = model.media_grid;
            let icon = Rect::from_xywh(
                r.left + 3.,
                r.top + 3.,
                if grid { r.width() - 6. } else { 38. },
                if grid { 53. } else { 38. },
            );
            ui.round(icon, AUDIO, 7.);
            // Draw the audio waveform as geometry so it also works without symbol fonts.
            let scale = if grid { 1.25 } else { 1. };
            for (i, height) in [6., 14., 22., 11., 5.].into_iter().enumerate() {
                ui.round(
                    Rect::from_xywh(
                        icon.center_x() + ((i as f32 - 2.) * 4.5 - 1.25) * scale,
                        icon.center_y() - height * scale / 2.,
                        2.5 * scale,
                        height * scale,
                    ),
                    TEXT,
                    1.25 * scale,
                );
            }
            let x = if grid { r.left + 3. } else { icon.right + 9. };
            let bounds = Rect::from_ltrb(x, r.top, r.right, r.bottom);
            let baseline = r.top + if grid { 72. } else { 16. };
            ui.clipped_text(&entry.key, bounds, baseline, 13., TEXT, true);
            ui.clipped_text(
                &entry.detail,
                bounds,
                baseline + 16.,
                11.,
                if entry.missing { ORANGE } else { QUIET },
                false,
            );
            if entry.tracks.is_empty() {
                ui.clipped_text("Unused", bounds, baseline + 31., 11., QUIET, false);
            }
            for (i, t) in entry.tracks.iter().enumerate() {
                ui.clipped_text(
                    &t.label,
                    bounds,
                    baseline + 31. + 15. * i as f32,
                    11.,
                    QUIET,
                    false,
                );
            }
        });
        ui.canvas.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inventory_includes_unused_and_missing_and_updates_track_usage() {
        let mut catalog = ProjectMedia {
            loaded: BTreeMap::from([("hat".into(), (0.25, 48000)), ("pad".into(), (2., 44100))]),
            ..Default::default()
        };
        let region = |id: &str, key: &str| fframes::SampleRegion {
            id: id.into(),
            sample: key.into(),
            start: 0.,
            duration: 0.25,
            mix: Default::default(),
        };
        let lane = |id: &str, regions| fframes::SampleLane {
            id: id.into(),
            name: id.to_uppercase(),
            regions,
            state: Default::default(),
        };
        let mut song = fframes::SampleArrangement {
            tracks: vec![
                lane(
                    "a",
                    vec![
                        region("1", "missing"),
                        region("2", "hat"),
                        region("3", "hat"),
                    ],
                ),
                lane("b", vec![region("4", "hat")]),
            ],
            ..Default::default()
        };
        let rows = catalog.entries(&song);
        assert!(rows[0].missing && rows[0].sample_rate.is_none());
        assert_eq!(
            rows[1]
                .tracks
                .iter()
                .map(|t| (t.track_id.as_str(), t.regions))
                .collect::<Vec<_>>(),
            vec![("a", 2), ("b", 1)]
        );
        assert!(rows[2].tracks.is_empty());
        song.tracks[0].regions[0].sample = "pad".into();
        song.tracks[0].name = "New".into();
        catalog.invalidate();
        let rows = catalog.entries(&song);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].tracks[0].name, "New");
        assert_eq!(rows[1].sample_rate, Some(44100));
    }
}
