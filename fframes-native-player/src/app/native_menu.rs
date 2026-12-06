//! Platform menu lifetime follows the attached project window.
use super::*;
use crate::projects::MenuAction;
use muda::{ContextMenu, Menu, MenuItem, PredefinedMenuItem as Standard, Submenu};
use std::collections::HashMap;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(crate) struct NativeMenu {
    view_items: Vec<(Control, muda::CheckMenuItem, Option<(bool, bool)>)>,
    root: Menu,
    recent: Submenu,
    actions: HashMap<muda::MenuId, MenuAction>,
    recent_ids: Vec<muda::MenuId>,
    popup_actions: HashMap<muda::MenuId, MenuAction>,
    #[cfg(windows)]
    hwnd: isize,
}

impl NativeMenu {
    pub(super) fn install(
        window: &Window,
        w: &crate::projects::Workspace,
    ) -> crate::PlayerResult<Self> {
        let root = muda::Menu::new();
        let file = Submenu::new("File", true);
        let recent = Submenu::new("Open Recent", true);
        let track = Submenu::new("Track", true);
        #[cfg(target_os = "macos")]
        {
            let app = Submenu::new("fframes Projects", true);
            app.append_items(&[
                &Standard::hide(None),
                &Standard::separator(),
                &MenuItem::with_id(
                    "project-quit",
                    "Quit fframes Projects",
                    true,
                    Some(muda::accelerator::Accelerator::new(
                        muda::accelerator::Modifiers::META,
                        muda::accelerator::Code::KeyQ,
                    )),
                ),
            ])
            .unwrap();
            root.append(&app).unwrap();
        }
        let mut actions = HashMap::new();
        let mut add = |sub: &Submenu, label: &str, on: bool, a| {
            let item = MenuItem::new(label, on, None);
            actions.insert(item.id().clone(), a);
            sub.append(&item).unwrap();
        };
        use MenuAction::*;
        let open = w.current.is_some();
        add(&file, "New Project…", true, New);
        add(&file, "Open Project…", true, Open);
        file.append(&recent).unwrap();
        add(&file, "Project Chooser…", true, Menu);
        file.append(&Standard::separator()).unwrap();
        add(&file, "Save As…", open, SaveAs);
        add(&file, "Import Audio…", open, Import);
        add(&track, "Add Audio Track", open, AddSingleAudioTrack);
        add(&track, "Add Audio Tracks…", open, PromptAudioTrackCount);
        let libraries = Submenu::new("Libraries", true);
        add(
            &libraries,
            "Register or Rescan Folder…",
            true,
            LibraryRegister,
        );
        add(&libraries, "Song Libraries…", open, SongLibraries);
        add(&track, "Sample Libraries…", open, TrackLibraries);
        add(
            &libraries,
            "Link Splice Download Folder…",
            true,
            SpliceFolder,
        );
        let arrange = Submenu::new("Arrange", true);
        add(
            &arrange,
            "Create Arrangement Section at Playhead…",
            open,
            CreateArrangementSectionAtPlayhead,
        );
        let view = Submenu::new("View", true);
        use crate::studio::TimelineViewMode::*;
        let mut view_items = Vec::new();
        for c in [
            Control::ProjectMedia,
            Control::ToggleInspector,
            Control::AgentPane,
            Control::LaneView(Regions),
            Control::LaneView(Tracks),
            Control::LaneView(PackedLanes),
            Control::LaneView(Stems),
            Control::Cycle,
            Control::Focus,
            Control::Fullscreen,
        ] {
            if matches!(c, Control::Cycle | Control::LaneView(Regions)) {
                view.append(&Standard::separator()).unwrap();
            }
            let item = muda::CheckMenuItem::new(
                crate::studio::transport_buttons::label(c).unwrap(),
                open,
                false,
                None,
            );
            view.append(&item).unwrap();
            view_items.push((c, item, None));
        }
        view.append(&Standard::separator()).unwrap();
        let visibility = muda::CheckMenuItem::new("Show Overview", open, true, None);
        view.append(&visibility).unwrap();
        view_items.push((Control::ToggleArrangeOverview, visibility, None));
        let styles = Submenu::new("Overview Style", open);
        let frames = muda::CheckMenuItem::new("Video Frames", open, true, None);
        styles.append(&frames).unwrap();
        let strings = muda::CheckMenuItem::new("Strings", open, false, None);
        styles.append(&strings).unwrap();
        view_items.push((
            Control::ArrangeOverviewStyle(crate::session::OverviewStyle::Strings),
            strings,
            None,
        ));
        view.append(&styles).unwrap();
        view_items.push((
            Control::ArrangeOverviewStyle(crate::session::OverviewStyle::VideoFrames),
            frames,
            None,
        ));
        root.append(&file).unwrap();
        #[cfg(target_os = "macos")]
        {
            // AppKit dispatches these selectors to the focused text responder.
            let edit = Submenu::new("Edit", true);
            use muda::accelerator::{Accelerator, Code, Modifiers};
            let shortcut = |id, label, key| {
                MenuItem::with_id(
                    id,
                    label,
                    true,
                    Some(Accelerator::new(Modifiers::META, key)),
                )
            };
            let copy = shortcut("edit-copy", "Copy", Code::KeyC);
            let paste = shortcut("edit-paste", "Paste", Code::KeyV);
            edit.append_items(&[
                &Standard::cut(None),
                &copy,
                &paste,
                &Standard::separator(),
                &Standard::select_all(None),
            ])
            .unwrap();
            root.append(&edit).unwrap();
        }
        root.append_items(&[&track, &arrange, &view, &libraries])
            .unwrap();
        #[cfg(windows)]
        let hwnd = {
            let RawWindowHandle::Win32(h) = window.window_handle()?.as_raw() else {
                return Err(PlayerError::Window("Expected Win32 window".into()));
            };
            let hwnd = h.hwnd.get();
            unsafe { root.init_for_hwnd(hwnd) }.map_err(|e| PlayerError::Window(e.to_string()))?;
            hwnd
        };
        #[cfg(target_os = "macos")]
        {
            let _ = window;
            root.init_for_nsapp();
        }
        let mut menu = Self {
            view_items,
            root,
            recent,
            actions,
            recent_ids: Vec::new(),
            popup_actions: HashMap::new(),
            #[cfg(windows)]
            hwnd,
        };
        menu.update_recent(w);
        Ok(menu)
    }
    pub(super) fn sync_view(&mut self, mut state: impl FnMut(Control) -> (bool, bool)) {
        for (c, item, previous) in &mut self.view_items {
            let next = state(*c);
            if *previous != Some(next) {
                item.set_checked(next.0);
                item.set_enabled(next.1);
                *previous = Some(next);
            }
        }
    }
    pub(super) fn view_action(&mut self, id: &muda::MenuId) -> Option<Control> {
        let (c, _, cache) = self
            .view_items
            .iter_mut()
            .find(|(_, item, _)| item.id() == id)?;
        *cache = None;
        Some(*c)
    }
    pub(super) fn update_recent(&mut self, w: &crate::projects::Workspace) {
        while self.recent.remove_at(0).is_some() {}
        for id in self.recent_ids.drain(..) {
            self.actions.remove(&id);
        }
        self.recent.set_enabled(!w.recents.is_empty());
        for (i, r) in w.recents.iter().enumerate() {
            let label = if r.path.is_file() {
                r.title.clone()
            } else {
                format!("Locate {}…", r.title)
            };
            let item = MenuItem::new(label, true, None);
            self.actions
                .insert(item.id().clone(), MenuAction::Recent(i));
            self.recent_ids.push(item.id().clone());
            self.recent.append(&item).unwrap();
        }
    }
    pub(super) fn action(&self, id: &muda::MenuId) -> Option<MenuAction> {
        self.actions
            .get(id)
            .or_else(|| self.popup_actions.get(id))
            .copied()
            .or(match id.0.as_str() {
                "sample-editor" => Some(MenuAction::ProjectEditor),
                "sample-place" => Some(MenuAction::Place),
                "sample-relink" => Some(MenuAction::Relink),
                id => id.split_once(':').and_then(|(action, index)| {
                    let i = index.parse().ok()?;
                    Some(match action {
                        "library-editor" => MenuAction::LibraryEditor(i),
                        "library-inspect" => MenuAction::InspectFile(i),
                        "library-matches" => MenuAction::MatchFile(i),
                        "library-import" => MenuAction::LibraryImport(i),
                        _ => return None,
                    })
                }),
            })
    }
    pub(super) fn library_sample(window: &Window, i: usize) {
        let menu = Menu::new();
        for (key, label) in [
            ("library-editor", "Open in Sample Editor"),
            ("library-inspect", "Inspect Analysis"),
            ("library-matches", "Find Matches…"),
            ("library-import", "Import into Project Media"),
        ] {
            menu.append(&MenuItem::with_id(format!("{key}:{i}"), label, true, None))
                .unwrap();
        }
        Self::popup(window, &menu);
    }
    pub(super) fn actions_popup(
        &mut self,
        window: &Window,
        items: Vec<(MenuAction, String, bool)>,
        x: f32,
        y: f32,
    ) {
        let menu = Menu::new();
        self.popup_actions.clear();
        for (action, label, enabled) in items {
            let id = if matches!(action, MenuAction::TrackRollSource(..)) {
                let checked = label.starts_with("✓ ");
                let item = muda::CheckMenuItem::new(
                    label.trim_start_matches("✓ "),
                    enabled,
                    checked,
                    None,
                );
                menu.append(&item).unwrap();
                item.id().clone()
            } else {
                let item = MenuItem::new(label, enabled, None);
                menu.append(&item).unwrap();
                item.id().clone()
            };
            self.popup_actions.insert(id, action);
        }
        Self::popup_at(
            window,
            &menu,
            Some(muda::dpi::LogicalPosition::new(x, y).into()),
        );
    }
    pub(super) fn sample(window: &Window, available: bool, place: bool) {
        let menu = Menu::new();
        let a = MenuItem::with_id(
            "sample-place",
            "Place on Selected Track at Playhead",
            place,
            None,
        );
        let b = MenuItem::with_id("sample-relink", "Relink File…", true, None);
        let editor = MenuItem::with_id("sample-editor", "Open in Sample Editor", available, None);
        menu.append_items(&[&editor, &a, &b]).unwrap();
        Self::popup(window, &menu);
    }
    fn popup(window: &Window, menu: &Menu) {
        Self::popup_at(window, menu, None);
    }
    fn popup_at(window: &Window, menu: &Menu, position: Option<muda::dpi::Position>) {
        let Ok(h) = window.window_handle() else {
            return;
        };
        match h.as_raw() {
            #[cfg(target_os = "macos")]
            RawWindowHandle::AppKit(h) => unsafe {
                // winit's NSView has a top-left origin (isFlipped = true).
                // muda 0.20 subtracts an explicit Y from the view height as if
                // the view were unflipped. Compensate in logical points.
                let position = position.map(|p| {
                    let scale = window.scale_factor();
                    let point = p.to_logical::<f64>(scale);
                    let height = window.inner_size().to_logical::<f64>(scale).height;
                    muda::dpi::LogicalPosition::new(point.x, height - point.y).into()
                });
                menu.show_context_menu_for_nsview(h.ns_view.as_ptr(), position);
            },
            #[cfg(windows)]
            RawWindowHandle::Win32(h) => unsafe {
                menu.show_context_menu_for_hwnd(h.hwnd.get(), position);
            },
            _ => {}
        }
    }
}
impl Drop for NativeMenu {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            let _ = self.root.remove_for_hwnd(self.hwnd);
        }
        #[cfg(target_os = "macos")]
        self.root.remove_for_nsapp();
    }
}
