use super::*;
use crate::projects::{
    MenuAction,
    library::{Browser, LibraryLayout, TrackRollSource as RollSource},
};

impl Studio {
    pub(crate) fn library_track_target_label(&self, b: &Browser) -> String {
        let target = b
            .track
            .as_deref()
            .or_else(|| self.active_arrangement_track().map(|t| t.id.as_str()));
        target.and_then(|id| self.numbered_track(id)).map_or_else(
            || "Track pool".into(),
            |(index, t)| format!("Track {}: {}", audio_track_number(index), t.name),
        )
    }
}
impl StudioLayout {
    // Fixed header shared by both layouts. Only the entries / pool menu scroll.
    pub(super) const LIBRARY_ROWS_TOP: f32 = 150.;
    fn library_geometry(&self, b: &Browser) -> (usize, f32, f32) {
        let width = self.media_panel().map_or(176., |p| p.width());
        let grid = b.layout == LibraryLayout::Grid;
        let cols = if grid {
            ((width - 12.) / 135.).floor().max(1.) as usize
        } else {
            1
        };
        (
            cols,
            (width - 16.) / cols as f32,
            if grid { 94. } else { 42. },
        )
    }
    pub(crate) fn library_scroll_limit(&self, b: &Browser) -> f32 {
        let (cols, _, h) = self.library_geometry(b);
        let height = if b.pool_menu {
            (1 + usize::from(b.location.is_some()) * 3 + usize::from(b.track.is_some()) * 3) as f32
                * 27.
        } else {
            b.entries.len().div_ceil(cols) as f32 * h
        };
        (Self::LIBRARY_ROWS_TOP + height + 6. - self.media_panel().map_or(0., |r| r.bottom)).max(0.)
    }
    pub(super) fn library_widgets(
        &self,
        m: &Studio,
        b: &Browser,
    ) -> Vec<(MenuAction, String, Rect)> {
        use MenuAction::*;
        let Some(p) = self.media_panel() else {
            return vec![];
        };
        let w = p.width();
        let top = Self::media_tab_height(m);
        let mut out = vec![];
        let mut add = |a, t: String, x, y, width, height| {
            let r = Rect::from_xywh(x, y, width, height);
            if r.bottom > top && r.top < p.bottom - 6. {
                out.push((a, t, r))
            }
        };
        let speaker = Self::media_speaker_rect(p, false);
        let register_x = (speaker.left - 28.).min(80.);
        add(
            LibraryRegister,
            "+".into(),
            register_x,
            top + speaker.top,
            24.,
            24.,
        );
        add(
            StopListen,
            "Stop preview".into(),
            speaker.left,
            top + speaker.top,
            speaker.width(),
            speaker.height(),
        );
        for (grid, r) in Self::media_layout_buttons(p) {
            add(
                LibraryLayout(grid),
                String::new(),
                r.left,
                top + r.top,
                r.width(),
                r.height(),
            );
        }
        add(
            LibrarySearch,
            format!(
                "Search   {}{}",
                b.query,
                if m.library_search_focused { "│" } else { "" }
            ),
            8.,
            top + 37.,
            w - 16.,
            22.,
        );
        let track = b
            .track
            .as_ref()
            .and_then(|id| m.arrangement.tracks.iter().find(|t| &t.id == id));
        let target = m.library_track_target_label(b);
        let inherited = track.is_some() && b.pool["mode"] == "song";
        add(SongLibraries, "Song pool".into(), 8., top + 62., 64., 23.);
        add(
            LibraryTrackTarget,
            format!(
                "{target}{}",
                if inherited {
                    " · Inherited from Song"
                } else {
                    ""
                }
            ),
            76.,
            top + 62.,
            w - 114.,
            23.,
        );
        add(LibraryPoolMenu, "…".into(), w - 34., top + 62., 26., 23.);
        if b.location.is_some() {
            add(LibraryBack, "‹".into(), 8., top + 88., 22., 23.);
        }
        let mut x = if b.location.is_some() { 34. } else { 8. };
        let n = b.breadcrumbs.len().max(1);
        let share = (w - x - 6.) / n as f32;
        for (i, (_, name)) in b.breadcrumbs.iter().enumerate() {
            let span = (name.chars().count() as f32 * 7. + 12.).min(share);
            add(LibraryBreadcrumb(i), name.clone(), x, top + 88., span, 23.);
            x += span;
        }
        let scroll = b.scroll.min(self.library_scroll_limit(b));
        let mut y = Self::LIBRARY_ROWS_TOP - scroll;
        if b.pool_menu {
            let mut actions = vec![];
            if b.location.is_some() {
                actions.push((LibraryRefresh, "Refresh library".into()));
                actions.push((ReplaceSongPool, "Replace song pool".into()));
                if track.is_some() || m.active_arrangement_track().is_some() {
                    actions.push((ReplaceTrackPool, "Replace track pool".into()));
                }
            }
            actions.push((ClearLibraryPool, "Clear pool".into()));
            if let Some(id) = &b.track
                && let Some(i) = m.arrangement.tracks.iter().position(|t| &t.id == id)
            {
                actions.push((InheritSongPool, "Inherit song pool".into()));
                for source in RollSource::CHOICES {
                    actions.push((
                        TrackRollSource(i, source),
                        format!(
                            "{}Roll source · {}",
                            if Some(source) == b.track_roll_source {
                                "✓ "
                            } else {
                                ""
                            },
                            source.label()
                        ),
                    ));
                }
            }
            for (a, t) in actions {
                if y + 25. > Self::LIBRARY_ROWS_TOP {
                    add(a, t, 8., y, w - 16., 25.);
                }
                y += 27.;
            }
        } else {
            let (cols, col, h) = self.library_geometry(b);
            let first = (scroll / h).floor() as usize * cols;
            for (i, v) in b.entries.iter().enumerate().skip(first) {
                let x = 8. + (i % cols) as f32 * col;
                let y = y + (i / cols) as f32 * h;
                if y >= p.bottom - 6. {
                    break;
                }
                let folder = v.membership.is_some();
                let row = if folder {
                    OpenLibraryFolder(i)
                } else {
                    LibraryListen(i)
                };
                add(row, v.name.clone(), x, y, col - 4., h - 3.);
                if let Some(state) = v.membership {
                    add(
                        SetFolderIncluded(i),
                        match state {
                            "full" => "✓",
                            "partial" => "−",
                            _ => "",
                        }
                        .into(),
                        x + col - 29.,
                        y + 5.,
                        20.,
                        20.,
                    );
                } else {
                    add(
                        LibraryImport(i),
                        "Import".into(),
                        x + col - 50.,
                        y + 5.,
                        43.,
                        21.,
                    );
                }
            }
        }
        out
    }
    pub(super) fn draw_libraries(&self, ui: &Ink, m: &Studio, b: &Browser, auditioning: bool) {
        use MenuAction::*;
        let Some(p) = self.media_panel() else { return };
        let top = Self::media_tab_height(m);
        ui.canvas.save();
        ui.canvas.clip_rect(
            Rect::from_ltrb(0., top, p.right, p.bottom - 6.),
            None,
            false,
        );
        ui.fill(p, SURFACE);
        Self::draw_media_title(
            ui,
            "Libraries",
            top,
            (Self::media_speaker_rect(p, false).left - 28.).min(80.),
        );
        let grid = b.layout == crate::projects::library::LibraryLayout::Grid;
        for (a, label, r) in self.library_widgets(m, b) {
            let header = matches!(
                a,
                LibraryRegister
                    | LibraryLayout(_)
                    | LibrarySearch
                    | StopListen
                    | SongLibraries
                    | LibraryTrackTarget
                    | LibraryPoolMenu
                    | LibraryBack
                    | LibraryBreadcrumb(_)
            );
            ui.canvas.save();
            if !header {
                ui.canvas.clip_rect(
                    Rect::from_ltrb(0., Self::LIBRARY_ROWS_TOP, p.right, p.bottom),
                    None,
                    false,
                );
            }
            match a {
                StopListen => Self::draw_speaker_button(ui, r, auditioning),
                LibraryLayout(g) => Self::draw_media_layout_button(ui, r, g, grid),
                OpenLibraryFolder(i) | LibraryListen(i) => {
                    let active = b.selected.as_ref() == Some(&b.entries[i].source);
                    if active {
                        ui.round(r, LINE, 4.);
                    }
                    let icon = Rect::from_xywh(
                        r.left + 3.,
                        r.top + 2.,
                        if grid { r.width() - 6. } else { 36. },
                        if grid { 51. } else { 35. },
                    );
                    ui.round(icon, AUDIO, 6.);
                    if matches!(a, OpenLibraryFolder(_)) {
                        let c = icon.center();
                        ui.round(Rect::from_xywh(c.x - 9., c.y - 6., 8., 5.), QUIET, 1.);
                        ui.round(Rect::from_xywh(c.x - 9., c.y - 3., 18., 11.), QUIET, 2.);
                    } else {
                        Self::draw_audio_glyph(ui, icon, grid);
                    }
                    let x = if grid { r.left + 4. } else { icon.right + 6. };
                    ui.clipped_text(
                        &label,
                        Rect::from_ltrb(
                            x,
                            r.top,
                            r.right
                                - if grid {
                                    3.
                                } else if matches!(a, OpenLibraryFolder(_)) {
                                    27.
                                } else {
                                    52.
                                },
                            r.bottom,
                        ),
                        r.top + if grid { 72. } else { 22. },
                        12.,
                        TEXT,
                        false,
                    );
                    ui.clipped_text(
                        &b.entries[i].metadata_summary,
                        Rect::from_ltrb(x, r.top, r.right - 3., r.bottom),
                        r.bottom - 3.,
                        10.,
                        QUIET,
                        false,
                    );
                }
                SetFolderIncluded(_) => {
                    ui.round(r, QUIET, 3.);
                    ui.round(
                        Rect::from_ltrb(r.left + 1., r.top + 1., r.right - 1., r.bottom - 1.),
                        if label.is_empty() { CANVAS } else { LINE },
                        2.,
                    );
                    ui.clipped_text(
                        &label,
                        Rect::from_ltrb(r.left + 4., r.top, r.right, r.bottom),
                        r.center_y() + 4.,
                        13.,
                        TEXT,
                        true,
                    );
                }
                _ => {
                    let active = match a {
                        SongLibraries => b.track.is_none(),
                        LibraryTrackTarget => b.track.is_some(),
                        LibraryPoolMenu => b.pool_menu,
                        _ => false,
                    };
                    ui.round(
                        r,
                        if active {
                            LINE
                        } else if matches!(a, LibrarySearch) {
                            CANVAS
                        } else {
                            AUDIO
                        },
                        4.,
                    );
                    ui.clipped_text(
                        &label,
                        Rect::from_ltrb(r.left + 4., r.top, r.right - 2., r.bottom),
                        r.center_y() + 4.,
                        12.,
                        TEXT,
                        false,
                    );
                }
            }
            ui.canvas.restore();
        }
        if !b.pool_menu && b.entries.is_empty() {
            ui.text(
                if !b.query.is_empty() {
                    "No matches"
                } else if b.location.is_none() {
                    "Register a library with +"
                } else {
                    "Folder is empty"
                },
                10.,
                Self::LIBRARY_ROWS_TOP + 19.,
                12.,
                QUIET,
                false,
            );
        }
        ui.canvas.restore();
    }
}
