use super::*;
use crate::projects::MenuAction;

// All chooser geometry is shared between painting and hit testing.
struct Chooser {
    left: f32,
    right: f32,
    top: f32,
    row: f32,
}
impl Chooser {
    fn new(width: f32, height: f32, count: usize) -> Self {
        let inset = (width * 0.06).clamp(12., 48.);
        let span = (width - inset * 2.).clamp(1., 630.);
        let row = ((height - 170.) / count.max(1) as f32).clamp(20., 54.);
        let top = ((height - 155. - row * count.max(1) as f32) * 0.26).clamp(12., 98.);
        Self {
            left: (width - span) / 2.,
            right: (width + span) / 2.,
            top,
            row,
        }
    }
    fn recent(&self, i: usize) -> Rect {
        Rect::from_xywh(
            self.left,
            self.top + 100. + self.row * i as f32,
            self.right - self.left,
            self.row,
        )
    }
}

impl StudioLayout {
    fn project_widgets(&self, m: &Studio) -> Vec<(MenuAction, String, Rect)> {
        use MenuAction::*;
        let Some(host) = &m.workspace else {
            return vec![];
        };
        let mut out = Vec::new();
        if let Some(b) = &host.lock().unwrap().browser {
            return self.library_widgets(b);
        }
        if !m.file_menu {
            #[cfg(not(any(target_os = "macos", windows)))]
            out.push((
                Menu,
                "File".into(),
                Rect::from_xywh(self.stage.left + 6., self.stage.bottom - 34., 48., 26.),
            ));
            if let Some(p) = self.media_panel() {
                if let Some(key) = m.media_detail.as_ref() {
                    let missing = m
                        .project_media
                        .entries(&m.arrangement)
                        .iter()
                        .any(|e| &e.key == key && e.missing);
                    #[cfg(any(target_os = "macos", windows))]
                    out.push((
                        SampleActions,
                        "…".into(),
                        Rect::from_xywh(p.right - 34., 46., 26., 24.),
                    ));
                    #[cfg(not(any(target_os = "macos", windows)))]
                    out.push((
                        Place,
                        "Place".into(),
                        Rect::from_xywh(p.right - 100., 46., 48., 24.),
                    ));
                    if missing || cfg!(not(any(target_os = "macos", windows))) {
                        out.push((
                            Relink,
                            "Relink…".into(),
                            Rect::from_xywh(
                                p.right
                                    - if cfg!(any(target_os = "macos", windows)) {
                                        93.
                                    } else {
                                        53.
                                    },
                                46.,
                                51.,
                                24.,
                            ),
                        ));
                    }
                } else {
                    out.push((
                        Import,
                        "+".into(),
                        Rect::from_xywh((p.right - 118.).min(112.), 8., 24., 24.),
                    ));
                }
            }
            if m.selected_section.is_none()
                && m.view_mode() != TimelineViewMode::PackedLanes
                && let Some(track) = m.active_arrangement_track()
                && let Some(p) = self.inspector()
            {
                let w = host.lock().unwrap();
                out.push((
                    TrackLibraries,
                    w.pool_label(Some(&track.id)),
                    Rect::from_xywh(
                        p.left + 8.,
                        if m.selection.is_empty() {
                            p.top + 48.
                        } else {
                            p.bottom - 25.
                        },
                        p.width() - 16.,
                        24.,
                    ),
                ));
            }
            #[cfg(not(any(target_os = "macos", windows)))]
            out.push((
                SongLibraries,
                "Libraries".into(),
                Rect::from_xywh(self.stage.left + 58., self.stage.bottom - 34., 70., 26.),
            ));
            return out;
        }
        let w = host.lock().unwrap();
        let g = Chooser::new(self.timeline.width(), self.timeline.bottom, w.recents.len());
        for (a, label, x, width) in [
            (New, "New Project…", g.left, 102.),
            (Open, "Open…", g.left + 110., 71.),
        ] {
            out.push((a, label.into(), Rect::from_xywh(x, g.top + 32., width, 28.)));
        }
        if w.current.is_some() {
            out.push((
                Dismiss,
                "Back to song".into(),
                Rect::from_xywh(g.right - 84., g.top + 32., 84., 28.),
            ));
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        if w.current.is_some() {
            out.push((
                SaveAs,
                "Save As…".into(),
                Rect::from_xywh(g.left + 186., g.top + 32., 74., 28.),
            ));
            out.push((
                AddTrack,
                "+ Track".into(),
                Rect::from_xywh(g.left + 264., g.top + 32., 64., 28.),
            ));
        }
        for (i, r) in w.recents.iter().enumerate() {
            let row = g.recent(i);
            out.push((
                Recent(i),
                r.title.clone(),
                Rect::from_ltrb(row.left, row.top, row.right - 62., row.bottom),
            ));
            out.push((
                Forget(i),
                "Remove".into(),
                Rect::from_ltrb(row.right - 62., row.top, row.right, row.bottom),
            ));
        }
        out
    }
    pub(super) fn project_hit(&self, p: Point, m: &Studio) -> Option<Control> {
        self.project_widgets(m)
            .into_iter()
            .rev()
            .find(|(_, _, r)| r.contains(p))
            .map(|(a, _, _)| Control::ProjectAction(a))
            .or_else(|| {
                (m.file_menu
                    || m.workspace
                        .as_ref()
                        .is_some_and(|w| w.lock().unwrap().browser.is_some()))
                .then_some(Control::Bar)
            })
    }
    pub(super) fn draw_project_menu(&self, ui: &Ink, m: &Studio) {
        let Some(host) = &m.workspace else { return };
        if let Some(b) = &host.lock().unwrap().browser {
            self.draw_libraries(ui, m, b);
            return;
        }
        let widgets = self.project_widgets(m);
        if m.file_menu {
            let w = host.lock().unwrap();
            let g = Chooser::new(self.timeline.width(), self.timeline.bottom, w.recents.len());
            ui.fill(
                Rect::from_ltrb(0., 0., self.timeline.right, self.timeline.bottom),
                SURFACE,
            );
            ui.text("Projects", g.left, g.top + 19., 23., TEXT, true);
            ui.text("Recent projects", g.left, g.top + 89., 13., QUIET, true);
            if w.recents.is_empty() {
                let r = g.recent(0);
                ui.round(r, CANVAS, 6.);
                ui.text(
                    "Recently opened songs will appear here.",
                    r.left + 14.,
                    r.center_y() + 4.,
                    12.,
                    QUIET,
                    false,
                );
            }
            for (i, recent) in w.recents.iter().enumerate() {
                let r = g.recent(i);
                ui.fill(Rect::from_xywh(r.left, r.top, r.width(), 1.), LINE);
                let dir = recent.path.parent().unwrap_or(&recent.path);
                let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                let path = home
                    .as_ref()
                    .and_then(|h| dir.strip_prefix(h).ok())
                    .map_or_else(
                        || dir.display().to_string(),
                        |p| format!("~/{}", p.display()),
                    );
                let missing = !recent.path.is_file();
                let title = if missing {
                    format!("{}   ·   Locate…", recent.title)
                } else {
                    recent.title.clone()
                };
                let b = Rect::from_ltrb(r.left + 9., r.top, r.right - 66., r.bottom);
                let two = r.height() >= 38.;
                ui.clipped_text(
                    &title,
                    b,
                    r.center_y() + if two { -2. } else { 4. },
                    14.,
                    TEXT,
                    true,
                );
                if two {
                    ui.clipped_text(&path, b, r.center_y() + 15., 11., QUIET, false);
                }
            }
        }
        for (a, label, r) in widgets {
            use MenuAction::*;
            if matches!(a, Recent(_)) {
                continue;
            }
            let quiet = matches!(a, Forget(_) | Dismiss);
            if !quiet {
                ui.round(r, if a == New { LINE } else { AUDIO }, 5.);
            }
            let mut f = ui.font.clone();
            let size = if a == Import || label == "…" {
                17.
            } else {
                12.
            };
            f.set_size(size);
            let width = f.measure_str(&label, None).0;
            let b = Rect::from_ltrb(
                (r.center_x() - width * 0.5).max(r.left),
                r.top,
                r.right,
                r.bottom,
            );
            ui.clipped_text(
                &label,
                b,
                r.center_y() + size * 0.34,
                size,
                if quiet { QUIET } else { TEXT },
                false,
            );
        }
    }
}
