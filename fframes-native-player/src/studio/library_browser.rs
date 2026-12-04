use super::*;
use crate::projects::{MenuAction, library::Browser};

impl StudioLayout {
    // Six folders and six results per page, as in the live library browser.
    const LIBRARY_HEIGHT: f32 = 411.;
    pub(crate) fn library_scroll_limit(&self) -> f32 {
        self.media_panel().map_or(0., |p| {
            (Self::LIBRARY_HEIGHT - (p.height() - 32. - 6.)).max(0.)
        })
    }
    pub(super) fn library_widgets(
        &self,
        m: &Studio,
        b: &Browser,
    ) -> Vec<(MenuAction, String, Rect)> {
        use MenuAction::*;
        let Some(panel) = self.media_panel() else {
            return vec![];
        };
        let width = panel.width();
        let top =
            Self::media_tab_height(m) + 15. - m.library_scroll.min(self.library_scroll_limit());
        let track_index = b
            .track
            .as_ref()
            .and_then(|id| m.arrangement.tracks.iter().position(|t| &t.id == id));
        let top = top + if track_index.is_some() { 48. } else { 0. };
        let mut items = Vec::new();
        let mut push = |a, label: String, x, y, w, h| {
            items.push((a, label, Rect::from_xywh(x, top + y, w, h)))
        };
        let half = (width - 20.) / 2.;
        if let Some(index) = track_index {
            for (i, source) in crate::projects::library::TrackRollSource::CHOICES
                .into_iter()
                .enumerate()
            {
                let active = b.page["track_roll_source"] == serde_json::json!(source);
                push(
                    TrackRollSource(index, source),
                    format!("{}{}", if active { "✓ " } else { "" }, source.label()),
                    8. + i as f32 * (half + 4.),
                    -2.,
                    half,
                    23.,
                );
            }
        }
        for (i, (a, label)) in [
            (LibraryRegister, "Register folder…"),
            (LibraryAddFolder, "Add folder to pool…"),
            (SongLibraries, "Song pool"),
            (TrackLibraries, "Selected track pool"),
            (FolderSong, "Use for Song"),
            (FolderTrack, "Use for Track"),
            (LibraryClear, "Empty pool"),
            (
                LibraryReset,
                if b.track.is_some() {
                    "Inherit song pool"
                } else {
                    "Reset song pool"
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if matches!(a, FolderSong | FolderTrack) && b.scopes.len() != 1 {
                continue;
            }
            let label = if a == FolderTrack {
                b.track
                    .as_ref()
                    .and_then(|id| m.arrangement.tracks.iter().find(|t| &t.id == id))
                    .or_else(|| m.active_arrangement_track())
                    .map(|t| format!("Use for {}", t.name))
                    .unwrap_or_else(|| label.into())
            } else {
                label.into()
            };
            push(
                a,
                label,
                8. + (i % 2) as f32 * (half + 4.),
                200. + (i / 2) as f32 * 26.,
                half,
                24.,
            );
        }
        push(
            LibrarySearch,
            format!(
                "Search   {}{}",
                b.query,
                if m.library_search_focused { "│" } else { "" }
            ),
            8.,
            25.,
            width - 16.,
            22.,
        );
        let split = (width * 0.38).round();
        for (i, (spec, label, expanded)) in b.tree.iter().enumerate().skip(b.tree_offset).take(6) {
            let y = 50. + (i - b.tree_offset) as f32 * 20.;
            push(
                TreeExpand(i),
                if *expanded { "−" } else { "+" }.into(),
                6.,
                y,
                18.,
                19.,
            );
            push(
                TreeSelect(i),
                format!(
                    "{}{}",
                    if b.scopes.contains(spec) { "› " } else { "" },
                    label
                ),
                25.,
                y,
                split - 27.,
                19.,
            );
        }
        for (i, s) in b.page["results"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let y = 50. + i as f32 * 20.;
            let w = (width * 0.16).clamp(34., 54.);
            push(
                LibraryListen(i),
                format!("▶ {}", s["path"].as_str().unwrap_or("")),
                split,
                y,
                width - split - w - 8.,
                19.,
            );
            push(LibraryImport(i), "Import".into(), width - w - 6., y, w, 19.);
        }
        let stop_width = 82.;
        let w = ((width - 16. - stop_width) / 4.).min(60.);
        for (i, (a, label, show)) in [
            (TreeBack, "‹ Folders", b.tree_offset > 0),
            (TreeMore, "Folders ›", b.tree_offset + 6 < b.tree.len()),
            (StopListen, "Stop preview", true),
            (LibraryPrev, "‹ Files", b.offset > 0),
            (
                LibraryNext,
                "Files ›",
                b.offset + 6 < b.page["total"].as_u64().unwrap_or(0) as usize,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if show {
                let x = 8. + i as f32 * w + if i > 2 { stop_width - w } else { 0. };
                push(
                    a,
                    label.into(),
                    x,
                    173.,
                    if i == 2 { stop_width } else { w } - 2.,
                    22.,
                );
            }
        }
        items
    }
    pub(super) fn draw_libraries(&self, ui: &Ink, m: &Studio, b: &Browser) {
        let Some(p) = self.media_panel() else { return };
        let body = Rect::from_ltrb(0., Self::media_tab_height(m), p.right, p.bottom);
        ui.canvas.save();
        ui.canvas.clip_rect(body, None, false);
        ui.fill(body, SURFACE);
        let top = body.top - m.library_scroll.min(self.library_scroll_limit());
        let name = b
            .track
            .as_ref()
            .and_then(|id| m.arrangement.tracks.iter().find(|t| &t.id == id))
            .map_or("Song", |t| t.name.as_str());
        Self::draw_media_title(ui, "Libraries", top, 80.);
        let line = |y: f32| Rect::from_xywh(8., top + y, p.width() - 16., 22.);
        ui.clipped_text(
            &format!("{} · {} samples", name, b.page["total"]),
            Rect::from_ltrb(82., top, p.right - 8., top + 40.),
            top + 24.,
            12.,
            QUIET,
            false,
        );
        for (a, label, r) in self.library_widgets(m, b) {
            ui.round(
                r,
                if a == MenuAction::LibrarySearch {
                    CANVAS
                } else {
                    AUDIO
                },
                4.,
            );
            ui.clipped_text(
                &label,
                Rect::from_ltrb(r.left + 3., r.top, r.right - 2., r.bottom),
                r.center_y() + 4.,
                12.,
                TEXT,
                false,
            );
        }
        let extra = if b.track.is_some() {
            ui.text("Roll source", 10., top + 53., 12., QUIET, true);
            48.
        } else {
            0.
        };
        let pool = &b.page["pool"];
        let scopes = pool["scopes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| {
                format!(
                    "{}{}{}",
                    s["name"].as_str().unwrap_or("Unregistered"),
                    if s["path"] == "" {
                        String::new()
                    } else {
                        format!("/{}", s["path"].as_str().unwrap_or(""))
                    },
                    if s["online"] == true {
                        ""
                    } else {
                        " (offline)"
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        ui.clipped_text(
            &format!(
                "{} pool · {}{}",
                pool["mode"].as_str().unwrap_or(""),
                if scopes.is_empty() { "None" } else { &scopes },
                if pool["approved"] == false {
                    " · approval required"
                } else {
                    ""
                }
            ),
            line(318. + extra),
            top + 333. + extra,
            12.,
            QUIET,
            false,
        );
        if let Some(v) = b.page["scans"].as_object().and_then(|s| {
            s.values()
                .find(|v| v["state"] == "scanning" || v["state"] == "failed")
        }) {
            ui.clipped_text(
                if v["state"] == "scanning" {
                    "Indexing…"
                } else {
                    "Scan failed · previous index retained"
                },
                line(339. + extra),
                top + 355. + extra,
                12.,
                QUIET,
                false,
            );
        }
        ui.canvas.restore();
    }
}
