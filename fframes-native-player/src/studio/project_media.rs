//! Project-local sample catalog and the native counterpart of the web Media list/grid.
use super::*;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct ProjectMedia {
    declared: BTreeMap<String, String>,
    loaded: BTreeMap<String, (f32, u32)>,
    entries: std::cell::OnceCell<Vec<MediaEntry>>,
    pub query: String,
    filtered: std::cell::OnceCell<Vec<MediaEntry>>,
    web_rows: std::cell::OnceCell<std::sync::Arc<String>>,
}
#[derive(Clone, Serialize)]
pub(crate) struct MediaEntry {
    pub key: String,
    pub(crate) asset_id: Option<String>,
    pub(crate) missing: bool,
    duration_seconds: Option<f32>,
    sample_rate: Option<u32>,
    pub tracks: Vec<Usage>,
    #[serde(skip)]
    detail: String,
}
#[derive(Clone, Serialize)]
pub(crate) struct Usage {
    #[serde(skip)]
    pub placements: Vec<(String, f64, f64)>,
    #[serde(skip)]
    label: String,
    pub track_id: String,
    name: String,
    regions: usize,
}

impl ProjectMedia {
    pub(crate) fn placement_label(
        grid: Option<fframes::MusicalGrid>,
        beat_ruler: bool,
        start: f64,
        duration: f64,
    ) -> String {
        PlacementTime::new(grid, beat_ruler, start, duration).primary
    }
    pub fn from_provider<'m>(media: Option<&'m dyn MediaProvider<'m>>) -> Self {
        Self {
            declared: Default::default(),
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
            ..Default::default()
        }
    }
    // The audio bank also retains samples needed by Undo and Redo.
    pub(crate) fn retain_declared(&mut self) {
        self.loaded
            .retain(|name, _| self.declared.contains_key(name));
        self.invalidate();
    }
    pub fn declare(&mut self, key: &str, id: &str) {
        self.declared.insert(key.into(), id.into());
        self.invalidate();
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.loaded.keys()
    }
    pub fn invalidate(&mut self) {
        self.entries.take();
        self.filtered.take();
        self.web_rows.take();
    }
    pub fn visible(&self, project: &fframes::SampleArrangement) -> &[MediaEntry] {
        let all = self.entries(project);
        if self.query.trim().is_empty() {
            return all;
        }
        self.filtered.get_or_init(|| {
            let q = self.query.trim().to_lowercase();
            all.iter()
                .filter(|e| {
                    e.key.to_lowercase().contains(&q)
                        || e.tracks.iter().any(|t| t.name.to_lowercase().contains(&q))
                })
                .cloned()
                .collect()
        })
    }
    // Keep the virtualizer independent of round trips. Placement trees stay native.
    pub fn web_rows(&self, project: &fframes::SampleArrangement) -> &std::sync::Arc<String> {
        self.web_rows.get_or_init(|| {
            let rows: Vec<_> = self.visible(project).iter().map(|e|
                serde_json::json!({"key":e.key,"missing":e.missing,"duration_seconds":e.duration_seconds,"sample_rate":e.sample_rate})
            ).collect();
            std::sync::Arc::new(serde_json::to_string(&rows).unwrap())
        })
    }
    pub fn entries(&self, project: &fframes::SampleArrangement) -> &[MediaEntry] {
        self.entries.get_or_init(|| {
            let mut uses: BTreeMap<&str, Vec<Usage>> = self
                .loaded
                .keys()
                .chain(self.declared.keys())
                .map(|key| (key.as_str(), Vec::new()))
                .collect();
            for track in &project.tracks {
                let mut counts = BTreeMap::new();
                for region in &track.regions {
                    counts
                        .entry(region.sample.as_str())
                        .or_insert_with(Vec::new)
                        .push((region.id.clone(), region.start, region.duration));
                }
                for (key, mut placements) in counts {
                    placements.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
                    let regions = placements.len();
                    uses.entry(key).or_default().push(Usage {
                        label: format!("Track · {}", track.name),
                        track_id: track.id.clone(),
                        name: track.name.clone(),
                        regions,
                        placements,
                    });
                }
            }
            let mut entries: Vec<_> = uses
                .into_iter()
                .map(|(key, tracks)| {
                    let info = self.loaded.get(key);
                    MediaEntry {
                        key: key.into(),
                        asset_id: self.declared.get(key).cloned(),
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

impl Studio {
    pub fn set_media_query(&mut self, query: String) {
        if self.project_media.query == query {
            return;
        }
        self.project_media.query = query;
        self.project_media.filtered.take();
        self.project_media.web_rows.take();
        self.media_highlight = None;
        self.media_detail = None;
        self.media_scroll = 0.;
        self.media_list_scroll = 0.;
    }

    pub fn reveal_selection(
        &self,
        id: &str,
        mode: crate::session::RegionSelectionMode,
    ) -> Result<(std::collections::BTreeSet<String>, Option<String>), String> {
        use crate::session::RegionSelectionMode::*;
        let mut ids = match mode {
            Toggle | AddRange => self.selection.clone(),
            Replace | Range => Default::default(),
        };
        let entry = self.media_detail.as_ref().and_then(|k| {
            self.project_media
                .entries(&self.arrangement)
                .iter()
                .find(|e| &e.key == k)
        });
        let order = entry
            .into_iter()
            .flat_map(|e| &e.tracks)
            .filter(|t| self.media_expanded.contains(&t.track_id))
            .flat_map(|t| t.placements.iter().map(|r| r.0.as_str()))
            .collect::<Vec<_>>();
        let end = order.iter().position(|v| *v == id);
        let mut anchor = end.map(|_| id.to_owned());
        match mode {
            Replace => {
                ids.insert(id.into());
            }
            Toggle => {
                if !ids.remove(id) {
                    ids.insert(id.into());
                }
            }
            Range | AddRange => {
                let end =
                    end.ok_or("Range selection requires a placement in an expanded Used in track")?;
                let start = self
                    .media_selection_anchor
                    .as_ref()
                    .and_then(|a| order.iter().position(|v| v == a))
                    .unwrap_or(end);
                ids.extend(
                    order[start.min(end)..=start.max(end)]
                        .iter()
                        .map(|v| (*v).to_owned()),
                );
                anchor = Some(order[start].to_owned());
            }
        }
        Ok((ids, anchor))
    }
}

/// The same ordered labels are used by the native browser and its live readback.
struct PlacementTime {
    start_musical: Option<fframes::MusicalPosition>,
    duration_beats: Option<f64>,
    primary: String,
    secondary: Option<String>,
}
impl PlacementTime {
    fn new(
        grid: Option<fframes::MusicalGrid>,
        beat_ruler: bool,
        start: f64,
        duration: f64,
    ) -> Self {
        let seconds = format!("{start:.3} s  ·  Length {duration:.3} s");
        let start_musical = grid.map(|g| g.position(start));
        let duration_beats = grid.map(|g| duration / g.beat());
        let musical = start_musical.zip(duration_beats).map(|(p, beats)| {
            let ticks = if p.tick == 0 {
                String::new()
            } else {
                format!(" +{}t", p.tick)
            };
            let beats = format!("{beats:.3}");
            let beats = beats.trim_end_matches('0').trim_end_matches('.');
            format!(
                "Bar {}.{}{}  ·  Length {beats} {}",
                p.bar,
                p.beat,
                ticks,
                if beats == "1" { "beat" } else { "beats" }
            )
        });
        let (primary, secondary) = match musical {
            Some(m) if beat_ruler => (m, Some(seconds)),
            m => (seconds, m),
        };
        Self {
            start_musical,
            duration_beats,
            primary,
            secondary,
        }
    }
}
impl StudioLayout {
    pub(super) fn draw_media_title(ui: &Ink, title: &str, top: f32, right: f32) {
        ui.clipped_text(
            title,
            Rect::from_ltrb(10., top, right, top + 40.),
            top + 24.,
            14.,
            TEXT,
            true,
        );
    }

    pub fn media_panel(&self) -> Option<Rect> {
        (!self.portrait && self.stage.left > 0.)
            .then(|| Rect::from_ltrb(0., 0., self.stage.left, self.timeline.bottom))
    }
    pub(crate) fn media_tab_height(model: &Studio) -> f32 {
        if model.workspace.is_some() { 32. } else { 0. }
    }
    fn project_body(&self, model: &Studio) -> Option<Rect> {
        self.media_panel().map(|r| {
            Rect::from_xywh(
                0.,
                0.,
                r.width(),
                (r.height() - Self::media_tab_height(model)).max(0.),
            )
        })
    }
    pub(super) fn draw_media_layout_button(ui: &Ink, r: Rect, grid: bool, active: bool) {
        ui.round(r, if grid == active { LINE } else { CANVAS }, 6.);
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
    pub(super) fn draw_speaker_button(ui: &Ink, rect: Rect, active: bool) {
        ui.round(rect, if active { LINE } else { CANVAS }, 5.);
        let x = rect.center_x() - 7.;
        let y = rect.center_y();
        let color = if active { TEXT } else { QUIET };
        let mut speaker = PathBuilder::new();
        speaker
            .move_to((x, y - 2.5))
            .line_to((x + 3., y - 2.5))
            .line_to((x + 8., y - 6.5))
            .line_to((x + 8., y + 6.5))
            .line_to((x + 3., y + 2.5))
            .line_to((x, y + 2.5))
            .close();
        if active {
            speaker
                .move_to((x + 10., y - 5.))
                .quad_to((x + 16., y), (x + 10., y + 5.))
                .line_to((x + 10., y + 3.))
                .quad_to((x + 13., y), (x + 10., y - 3.))
                .close();
        }
        ui.canvas.draw_path(&speaker.detach(), &Ink::paint(color));
    }
    pub(super) fn draw_audio_glyph(ui: &Ink, icon: Rect, grid: bool) {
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
    }
    pub(super) fn media_layout_buttons(panel: Rect) -> [(bool, Rect); 2] {
        [false, true].map(|grid| {
            (
                grid,
                Rect::from_xywh(panel.right - if grid { 34. } else { 62. }, 8., 26., 24.),
            )
        })
    }
    pub fn media_hit(&self, point: Point, model: &Studio) -> Option<Control> {
        let point = Point::new(point.x, point.y - Self::media_tab_height(model));
        let panel = self
            .project_body(model)
            .filter(|p| p.contains(point) && point.y < p.bottom - 6.)?;
        let entries = model.project_media.entries(&model.arrangement);
        if point.y < 40.
            && Self::media_speaker_rect(panel, model.media_detail.is_some()).contains(point)
        {
            return Some(Control::MediaAuto);
        }
        if let Some(key) = &model.media_detail {
            if Self::locate_rect(panel).contains(point) {
                return Some(Control::MediaLocate);
            }
            if point.y < 40.
                && point.x >= panel.right - 112.
                && point.x < panel.right - 36.
                && model.workspace.is_some()
            {
                return Some(Control::MediaHarmony);
            }
            if point.y < 40. {
                return Some(Control::MediaBack);
            }
            if let Some(i) = entries.iter().position(|e| &e.key == key) {
                let entry = &entries[i];
                if (42. ..74.).contains(&point.y) && point.x < 44. && !entry.missing {
                    return Some(Control::MediaAudition(i));
                }
                if point.y >= 98. {
                    let mut hit = Control::Bar;
                    Self::usage_rows(model, entry, panel, |control, r| {
                        if r.contains(point) {
                            hit = control;
                        }
                    });
                    return Some(hit);
                }
            }
            return Some(Control::Bar);
        }
        if point.y < 42. {
            return Some(
                Self::media_layout_buttons(panel)
                    .into_iter()
                    .find(|(_, r)| r.contains(point))
                    .map_or(Control::Bar, |(g, _)| Control::MediaGrid(g)),
            );
        }
        let mut hit = Control::Bar;
        self.media_rows(model, panel, |i, entry, r| {
            if r.contains(point) {
                hit = if Self::icon_rect(r, model.media_grid).contains(point) {
                    if entry.missing {
                        Control::Bar
                    } else {
                        Control::MediaAudition(i)
                    }
                } else {
                    Control::MediaItem(i)
                };
            }
        });
        Some(hit)
    }
    pub fn visible_media_rows(&self, model: &Studio) -> Vec<serde_json::Value> {
        let mut rows = Vec::new();
        if model
            .workspace
            .as_ref()
            .is_some_and(|w| w.lock().unwrap().browser.is_some())
        {
            return rows;
        }
        if let Some(p) = self.project_body(model) {
            if let Some(key) = &model.media_detail {
                if let Some(entry) = model
                    .project_media
                    .entries(&model.arrangement)
                    .iter()
                    .find(|e| &e.key == key)
                {
                    Self::usage_rows(model, entry, p, |c, _| match c {
                        Control::MediaGroup(i) => rows.push(
                            serde_json::json!({"kind":"track","track_id":entry.tracks[i].track_id}),
                        ),
                        Control::MediaPlacement(i, j) => {
                            let (id, start, duration) = &entry.tracks[i].placements[j];
                            let t = PlacementTime::new(
                                model.arrangement.music,
                                model.beat_ruler,
                                *start,
                                *duration,
                            );
                            rows.push(serde_json::json!({"kind":"region","region_id":id,"track_id":entry.tracks[i].track_id,"start":start,"duration":duration,"start_musical":t.start_musical,"duration_beats":t.duration_beats,"primary_label":t.primary,"secondary_label":t.secondary}));
                        }
                        _ => {}
                    });
                }
            } else {
                self.media_rows(model, p, |_, e, _| {
                    rows.push(serde_json::json!({"kind":"sample","sample_key":e.key}))
                });
            }
        }
        rows
    }
    fn locate_rect(p: Rect) -> Rect {
        Rect::from_xywh(p.right - 105., 74., 97., 22.)
    }
    pub(super) fn media_speaker_rect(panel: Rect, detail: bool) -> Rect {
        Rect::from_xywh(panel.right - if detail { 34. } else { 90. }, 8., 26., 24.)
    }
    fn play_icon(ui: &Ink, center: Point, playing: bool, missing: bool) {
        let color = if missing { LINE } else { TEXT };
        if playing {
            ui.fill(
                Rect::from_xywh(center.x - 5., center.y - 5., 10., 10.),
                color,
            );
        } else {
            for i in 0..8 {
                let h = 14. - 1.6 * i as f32;
                ui.fill(
                    Rect::from_xywh(center.x - 4. + i as f32, center.y - h * 0.5, 1.2, h),
                    color,
                );
            }
        }
    }
    fn icon_rect(r: Rect, grid: bool) -> Rect {
        Rect::from_xywh(
            r.left + 3.,
            r.top + 3.,
            if grid { r.width() - 6. } else { 38. },
            if grid { 53. } else { 38. },
        )
    }
    fn usage_rows(
        model: &Studio,
        entry: &MediaEntry,
        panel: Rect,
        mut visit: impl FnMut(Control, Rect),
    ) -> f32 {
        let mut y = 98. - model.media_scroll;
        let mut row = |c, height| {
            let r = Rect::from_xywh(8., y, panel.width() - 16., height);
            if r.bottom > 98. && r.top < panel.bottom {
                visit(c, r);
            }
            y += height;
        };
        for (i, t) in entry.tracks.iter().enumerate() {
            row(Control::MediaGroup(i), 24.);
            if model.media_expanded.contains(&t.track_id) {
                for j in 0..t.placements.len() {
                    row(
                        Control::MediaPlacement(i, j),
                        if model.arrangement.music.is_some() {
                            40.
                        } else {
                            24.
                        },
                    );
                }
            }
        }
        (y + model.media_scroll - panel.height()).max(0.)
    }
    fn media_rows(
        &self,
        model: &Studio,
        panel: Rect,
        mut visit: impl FnMut(usize, &MediaEntry, Rect),
    ) -> f32 {
        self.visit_media_rows(model, panel, true, &mut visit)
    }
    fn visit_media_rows(
        &self,
        model: &Studio,
        panel: Rect,
        visible_only: bool,
        visit: &mut impl FnMut(usize, &MediaEntry, Rect),
    ) -> f32 {
        let grid = model.media_grid;
        // ProjectPane uses fixed-height rows without the native track usage lines.
        let web = cfg!(any(target_os = "macos", windows)) && model.workspace.is_some();
        let inset = if web { 16. } else { 12. };
        let cols = if grid {
            ((panel.width() - inset) / 135.).floor().max(1.) as usize
        } else {
            1
        };
        let w = (panel.width() - 16.) / cols as f32;
        let mut top = 44.;
        for (group, row) in model
            .project_media
            .visible(&model.arrangement)
            .chunks(cols)
            .enumerate()
        {
            let height = if web {
                if grid { 80. } else { 44. }
            } else {
                (if grid { 97. } else { 42. })
                    + 15. * row.iter().map(|e| e.tracks.len().max(1)).max().unwrap_or(1) as f32
            };
            for (i, e) in row.iter().enumerate() {
                let rect =
                    Rect::from_xywh(8. + i as f32 * w, top - model.media_scroll, w - 4., height);
                if !visible_only || (rect.bottom > 42. && rect.top < panel.bottom) {
                    visit(group * cols + i, e, rect);
                }
            }
            top += height;
        }
        (top - panel.height()).max(0.)
    }
    pub fn reveal_media_sample(&self, model: &Studio, index: usize, scroll: f32) -> f32 {
        let Some(panel) = self.project_body(model) else {
            return scroll;
        };
        let mut next = scroll;
        let limit = self.visit_media_rows(model, panel, false, &mut |i, _, r| {
            if i == index {
                let top = r.top + model.media_scroll;
                let bottom = r.bottom + model.media_scroll;
                if top - scroll < 42. || r.height() > panel.height() - 42. {
                    next = top - 42.;
                } else if bottom - scroll > panel.bottom {
                    next = bottom - panel.bottom;
                }
            }
        });
        next.clamp(0., limit)
    }
    pub fn media_scroll_limit(&self, model: &Studio) -> f32 {
        self.project_body(model).map_or(0., |p| {
            if let Some(key) = &model.media_detail {
                model
                    .project_media
                    .entries(&model.arrangement)
                    .iter()
                    .find(|e| &e.key == key)
                    .map_or(0., |e| Self::usage_rows(model, e, p, |_, _| {}))
            } else {
                self.media_rows(model, p, |_, _, _| {})
            }
        })
    }
    pub(super) fn draw_project_media(&self, ui: &Ink, model: &Studio) {
        if model.library_web_visible {
            return;
        }
        if model
            .workspace
            .as_ref()
            .is_some_and(|w| w.lock().unwrap().browser.is_some())
        {
            return;
        }
        let Some(panel) = self.project_body(model) else {
            return;
        };
        ui.canvas.save();
        ui.canvas.translate((0., Self::media_tab_height(model)));
        ui.canvas.clip_rect(panel, None, false);
        ui.fill(panel, SURFACE);
        let detail = model.media_detail.is_some();
        let auto = Self::media_speaker_rect(panel, detail);
        Self::draw_speaker_button(ui, auto, model.media_auto_preview);
        if let Some(key) = &model.media_detail {
            if model.workspace.is_some() {
                ui.text("Harmony", panel.right - 102., 24., 12., TEXT, true)
            }
            ui.clipped_text(
                "‹  Project Media",
                Rect::from_ltrb(12., 0., panel.right - 112., 40.),
                24.,
                13.,
                TEXT,
                true,
            );
            let entries = model.project_media.entries(&model.arrangement);
            if let Some(e) = entries.iter().find(|e| &e.key == key) {
                let playing = model.media_playing.as_ref() == Some(key);
                ui.round(Rect::from_xywh(9., 42., 32., 32.), AUDIO, 5.);
                Self::play_icon(ui, Point::new(25., 58.), playing, e.missing);
                ui.clipped_text(
                    key,
                    Rect::from_ltrb(
                        49.,
                        42.,
                        panel.right
                            - if model.workspace.is_some() {
                                if e.missing { 96. } else { 37. }
                            } else {
                                5.
                            },
                        76.,
                    ),
                    62.,
                    13.,
                    TEXT,
                    true,
                );
                let locate = Self::locate_rect(panel);
                ui.round(
                    locate,
                    if model.media_locate_region {
                        LINE
                    } else {
                        CANVAS
                    },
                    5.,
                );
                ui.text(
                    "Locate playhead",
                    locate.left + 6.,
                    89.,
                    11.,
                    if model.media_locate_region {
                        TEXT
                    } else {
                        QUIET
                    },
                    false,
                );
                let n: usize = e.tracks.iter().map(|t| t.regions).sum();
                ui.text(
                    &format!(
                        "Used in · {n} regions{}",
                        if e.missing { " · Missing" } else { "" }
                    ),
                    12.,
                    91.,
                    12.,
                    QUIET,
                    true,
                );
                ui.canvas.clip_rect(
                    Rect::from_ltrb(0., 98., panel.right, panel.bottom.max(98.)),
                    None,
                    false,
                );
                Self::usage_rows(model, e, panel, |c, r| match c {
                    Control::MediaPlacement(i, j) => {
                        let (id, start, duration) = &e.tracks[i].placements[j];
                        if model.selection.contains(id) {
                            ui.round(r, LINE, 4.);
                        }
                        let time = PlacementTime::new(
                            model.arrangement.music,
                            model.beat_ruler,
                            *start,
                            *duration,
                        );
                        let bounds = Rect::from_ltrb(r.left + 8., r.top, r.right - 2., r.bottom);
                        for (line, baseline, size, color, medium) in [
                            (Some(&time.primary), 16., 12., TEXT, true),
                            (time.secondary.as_ref(), 32., 11., QUIET, false),
                        ] {
                            if let Some(text) = line {
                                let font = if medium { &ui.medium } else { &ui.font };
                                let width = font
                                    .with_size(size)
                                    .unwrap()
                                    .measure_str(text, None)
                                    .0
                                    .max(1.);
                                ui.clipped_text(
                                    text,
                                    bounds,
                                    r.top + baseline,
                                    size * (bounds.width() / width).min(1.),
                                    color,
                                    medium,
                                );
                            }
                        }
                    }
                    Control::MediaGroup(i) => {
                        let t = &e.tracks[i];
                        let sign = if model.media_expanded.contains(&t.track_id) {
                            "−"
                        } else {
                            "+"
                        };
                        ui.clipped_text(
                            &format!("{sign}  {}  ({})", t.name, t.regions),
                            r,
                            r.top + 16.,
                            12.,
                            TEXT,
                            false,
                        );
                    }
                    _ => {}
                });
            } else {
                ui.text("Sample no longer in project", 12., 64., 12., QUIET, false);
            }
            ui.canvas.restore();
            return;
        }
        Self::draw_media_title(
            ui,
            "Project Media",
            0.,
            if model.workspace.is_some() {
                (panel.right - 118.).min(112.)
            } else {
                auto.left
            },
        );
        for (grid, r) in Self::media_layout_buttons(panel) {
            Self::draw_media_layout_button(ui, r, grid, model.media_grid);
        }
        ui.canvas.clip_rect(
            Rect::from_ltrb(0., 42., panel.right, panel.bottom.max(42.)),
            None,
            false,
        );
        if model.project_media.visible(&model.arrangement).is_empty() {
            ui.text("No project samples", 14., 65., 12., QUIET, false);
        }
        self.media_rows(model, panel, |_, entry, r| {
            let grid = model.media_grid;
            if model.media_highlight.as_ref() == Some(&entry.key) {
                ui.round(r, LINE, 5.);
            }
            let icon = Self::icon_rect(r, grid);
            ui.round(icon, AUDIO, 7.);
            let active = model.media_playing.as_ref() == Some(&entry.key);
            if active {
                Self::play_icon(ui, icon.center(), true, false);
            } else {
                Self::draw_audio_glyph(ui, icon, grid);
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
    fn placement_formats_use_ruler_order_and_meter_beats() {
        let grid = fframes::MusicalGrid {
            bpm: 120.,
            numerator: 6,
            denominator: 8,
        };
        let make = |ruler| PlacementTime::new(Some(grid), ruler, 1.510, 0.125);
        let bars = make(true);
        let time = make(false);
        assert_eq!(bars.primary, "Bar 2.1 +19t  ·  Length 0.5 beats");
        assert_eq!(time.primary, "1.510 s  ·  Length 0.125 s");
        assert_eq!(bars.secondary.as_ref(), Some(&time.primary));
        assert_eq!(time.secondary.as_ref(), Some(&bars.primary));
        assert!(PlacementTime::new(None, false, 0., 1.).secondary.is_none());
    }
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
            timing: Default::default(),
            master_gain_db: None,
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
