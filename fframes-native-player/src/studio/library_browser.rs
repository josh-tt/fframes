use super::*;
use crate::projects::{MenuAction, library::Browser};
impl StudioLayout {
    pub(super) fn library_widgets(&self, b: &Browser) -> Vec<(MenuAction, String, Rect)> {
        use MenuAction::*;
        let width = self.timeline.width();
        let x = (width - 760.).max(0.) * 0.5 + 12.;
        let right = width - x;
        let top = 12.;
        let mut items = vec![];
        let gap = 4.;
        let width = (right - x - gap * 3.) / 4.;
        for (i, (a, label)) in [
            (LibraryRegister, "Register folder…"),
            (LibraryBrowseFolder, "Browse folder…"),
            (LibraryAddFolder, "Add folder to pool…"),
            (LibraryClose, "Done"),
            (SongLibraries, "Song pool"),
            (TrackLibraries, "Selected track pool"),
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
            items.push((
                a,
                label.into(),
                Rect::from_xywh(
                    x + (i % 4) as f32 * (width + gap),
                    top + 36. + (i / 4) as f32 * 30.,
                    width,
                    26.,
                ),
            ))
        }
        let y = top + 165.;
        let row = ((self.timeline.bottom - y - 42.) / 6.).clamp(12., 34.);
        for (i, s) in b.page["results"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            items.push((
                LibraryImport(i),
                s["path"].as_str().unwrap_or("").into(),
                Rect::from_xywh(x, y + i as f32 * row, right - x, row - 1.),
            ))
        }
        let y = (y + 6. * row + 4.).min(self.timeline.bottom - 28.);
        if b.offset > 0 {
            items.push((
                LibraryPrev,
                "Previous".into(),
                Rect::from_xywh(x, y, 78., 24.),
            ))
        }
        if b.offset.saturating_add(6) < b.page["total"].as_u64().unwrap_or(0) as usize {
            items.push((
                LibraryNext,
                "Next".into(),
                Rect::from_xywh(right - 74., y, 74., 24.),
            ))
        }
        items
    }
    pub(super) fn draw_libraries(&self, ui: &Ink, m: &Studio, b: &Browser) {
        let x = (self.timeline.width() - 760.).max(0.) * 0.5 + 12.;
        let bound = Rect::from_ltrb(x, 0., self.timeline.width() - x, self.timeline.bottom);
        ui.fill(
            Rect::from_ltrb(0., 0., self.timeline.width(), self.timeline.bottom),
            SURFACE,
        );
        let name = b
            .track
            .as_ref()
            .and_then(|id| m.arrangement.tracks.iter().find(|t| &t.id == id))
            .map_or("Song", |t| t.name.as_str());
        ui.clipped_text(
            &format!("Sample libraries   /   {name}"),
            bound,
            32.,
            17.,
            TEXT,
            true,
        );
        let pool = &b.page["pool"];
        let sources = pool["scopes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| {
                format!(
                    "{}{}{}{}",
                    s["name"].as_str().unwrap_or("Unregistered"),
                    if s["path"] == "" { "" } else { "/" },
                    s["path"].as_str().unwrap_or(""),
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
                if sources.is_empty() { "None" } else { &sources },
                if pool["approved"] == false {
                    " · approval required"
                } else {
                    ""
                }
            ),
            bound,
            124.,
            12.,
            QUIET,
            false,
        );
        ui.clipped_text(
            &format!("Search   {}│", b.query),
            bound,
            145.,
            14.,
            TEXT,
            false,
        );
        ui.clipped_text(
            &format!("{} samples   ·   Click a result to import", b.page["total"]),
            bound,
            166.,
            12.,
            QUIET,
            false,
        );
        for (a, label, r) in self.library_widgets(b) {
            ui.round(r, AUDIO, 4.);
            ui.clipped_text(
                &label,
                Rect::from_ltrb(r.left + 6., r.top, r.right - 2., r.bottom),
                r.center_y() + 4.,
                12.,
                TEXT,
                matches!(a, MenuAction::LibraryClose),
            );
        }
    }
}
