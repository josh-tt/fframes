use super::*;
use crate::projects::MenuAction;
impl StudioLayout {
    fn file_button(&self) -> Rect {
        Rect::from_xywh(self.stage.left + 6., self.stage.bottom - 34., 48., 26.)
    }
    fn project_widgets(&self, m: &Studio) -> Vec<(MenuAction, String, Rect)> {
        use MenuAction::*;
        let Some(w) = &m.workspace else { return vec![] };
        let w = w.lock().unwrap();
        let mut out = vec![(Menu, "File".into(), self.file_button())];
        if !m.file_menu {
            if w.current.is_some()
                && let Some(p) = self.media_panel()
            {
                let mut actions = vec![(Import, "Import"), (AddTrack, "+ Track")];
                if m.media_detail.is_some() || m.media_highlight.is_some() {
                    actions.extend([(Place, "Place"), (Relink, "Relink")]);
                }
                let width = (p.width() - 8.) / actions.len() as f32;
                for (i, (a, s)) in actions.into_iter().enumerate() {
                    out.push((
                        a,
                        s.into(),
                        Rect::from_xywh(4. + i as f32 * width, p.bottom - 27., width - 2., 23.),
                    ));
                }
            }
            return out;
        }
        out.clear();
        let width = (self.timeline.width() - 20.).min(550.);
        let left = (self.timeline.width() - width) * 0.5;
        let mut y = 42.;
        let height = ((self.timeline.bottom - 48.) / (4 + w.recents.len()) as f32).clamp(15., 32.);
        for (action, label) in [
            (New, "New Project…"),
            (Open, "Open Project…"),
            (SaveAs, "Save As…"),
            (Dismiss, "Back to song"),
        ] {
            if w.current.is_none() && matches!(action, SaveAs | Dismiss) {
                continue;
            }
            out.push((
                action,
                label.into(),
                Rect::from_xywh(left, y, width, height - 1.),
            ));
            y += height;
        }
        y += 3.;
        for (i, r) in w.recents.iter().enumerate() {
            out.push((
                Recent(i),
                format!(
                    "{}{}   ·   {}",
                    if r.path.is_file() { "" } else { "Locate…  " },
                    r.title,
                    r.path.parent().unwrap_or(&r.path).display()
                ),
                Rect::from_xywh(left, y, width - 68., height - 1.),
            ));
            out.push((
                Forget(i),
                "Remove".into(),
                Rect::from_xywh(left + width - 66., y, 66., height - 1.),
            ));
            y += height;
        }
        out
    }
    pub(super) fn project_hit(&self, p: Point, m: &Studio) -> Option<Control> {
        if m.workspace.is_none() {
            return None;
        }
        self.project_widgets(m)
            .into_iter()
            .rev()
            .find(|(_, _, r)| r.contains(p))
            .map(|(a, _, _)| Control::ProjectAction(a))
            .or_else(|| m.file_menu.then_some(Control::Bar))
    }
    pub(super) fn draw_project_menu(&self, ui: &Ink, m: &Studio) {
        if m.workspace.is_none() {
            return;
        }
        if m.file_menu {
            ui.fill(
                Rect::from_ltrb(0., 0., self.timeline.right, self.timeline.bottom),
                SURFACE,
            );
            ui.text("Projects   /   Recent Projects", 12., 26., 16., TEXT, true);
        }
        for (a, label, r) in self.project_widgets(m) {
            if m.file_menu && a == MenuAction::Menu {
                continue;
            }
            ui.round(r, LINE, 4.);
            let b = Rect::from_ltrb(r.left + 4., r.top, r.right - 2., r.bottom);
            ui.clipped_text(&label, b, r.center_y() + 4., 12., TEXT, false);
        }
    }
}
