//! Platform menu lifetime follows the attached project window.
use super::*;
use crate::projects::MenuAction;
use muda::{ContextMenu, Menu, MenuItem, PredefinedMenuItem as Standard, Submenu};
use std::collections::HashMap;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(crate) struct NativeMenu {
    agent: AgentMenu,
    view_items: Vec<(Control, muda::CheckMenuItem, Option<(bool, bool)>)>,
    root: Menu,
    recent: Submenu,
    actions: HashMap<muda::MenuId, MenuAction>,
    folder_commands: HashMap<muda::MenuId, crate::session::SessionCommand>,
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
        add(&file, "Import Audio as WAV…", open, ImportWav);
        add(&track, "Add Audio Track", open, AddSingleAudioTrack);
        add(&track, "Add Audio Tracks…", open, PromptAudioTrackCount);
        add(&track, "Delete Selected Tracks", open, DeleteSelectedTracks);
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
        let timing = Submenu::new("Timing", open);
        for (key, label) in [
            ("default_anchor", "New Regions"),
            ("auto_match", "Match Loops"),
            ("end_anchor", "Song End"),
            ("section_anchor", "Selected Section"),
        ] {
            let values = if key == "auto_match" {
                [("on", "On"), ("off", "Off")]
            } else {
                [("beats", "Beats"), ("time", "Time")]
            };
            for (value, text) in values {
                add(
                    &timing,
                    &format!("{label} · {text}"),
                    open,
                    TimelineSetting(key, value),
                );
            }
        }
        arrange.append(&timing).unwrap();
        add(
            &arrange,
            "Create Arrangement Section at Playhead…",
            open,
            CreateArrangementSectionAtPlayhead,
        );
        for (key, label) in [
            ("song", "Analyze Mix…"),
            ("cycle", "Analyze Cycle…"),
            ("selected", "Analyze Selected Tracks…"),
            ("section", "Analyze Selected Section…"),
            ("range", "Analyze Selection Range…"),
            ("region", "Rhythm Grid…"),
            ("cancel", "Cancel Analysis"),
        ] {
            add(&arrange, label, open, Measure(key));
        }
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
        let harmony = muda::CheckMenuItem::new("Show Harmonic Analysis", open, false, None);
        view.append(&harmony).unwrap();
        view_items.push((Control::ToggleHarmony, harmony, None));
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
                &shortcut("edit-select-all", "Select All", Code::KeyA),
            ])
            .unwrap();
            root.append(&edit).unwrap();
        }
        root.append_items(&[&track, &arrange, &view, &libraries])
            .unwrap();
        let agent = AgentMenu::install(&root);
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
            agent,
            view_items,
            root,
            recent,
            actions,
            folder_commands: Default::default(),
            recent_ids: Vec::new(),
            popup_actions: HashMap::new(),
            #[cfg(windows)]
            hwnd,
        };
        menu.update_recent(w);
        Ok(menu)
    }
    pub(super) fn sync_agent(&self) {
        self.agent.sync();
    }
    pub(super) fn agent_command(
        &self,
        id: &muda::MenuId,
    ) -> Option<crate::session::SessionCommand> {
        let &(key, value) = self.agent.commands.get(id)?;
        let value = if value.is_empty() {
            (!crate::agent::settings::state()["configured"][key].as_bool()?).to_string()
        } else {
            value.to_owned()
        };
        Some(crate::session::SessionCommand::SetAgentSettings {
            key: key.into(),
            value,
        })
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
                "sample-rhythm" => Some(MenuAction::Measure("asset")),
                "sample-editor" => Some(MenuAction::ProjectEditor),
                "sample-place" => Some(MenuAction::Place),
                "sample-relink" => Some(MenuAction::Relink),
                id => id.split_once(':').and_then(|(action, index)| {
                    let i = index.parse().ok()?;
                    Some(match action {
                        "library-editor" => MenuAction::LibraryEditor(i),
                        "library-rhythm" => MenuAction::RhythmFile(i),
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
            ("library-rhythm", "Rhythm Grid…"),
            ("library-inspect", "Inspect Analysis"),
            ("library-matches", "Find Matches…"),
            ("library-import", "Import into Project Media"),
        ] {
            menu.append(&MenuItem::with_id(format!("{key}:{i}"), label, true, None))
                .unwrap();
        }
        Self::popup(window, &menu);
    }
    pub(super) fn take_folder_command(
        &mut self,
        id: &muda::MenuId,
    ) -> Option<crate::session::SessionCommand> {
        self.folder_commands.remove(id)
    }

    /// Build from indexed paths only, once on opening the menu. Don't hold the
    /// workspace lock while the platform tracks the popup.
    pub(super) fn track_folder_menus(
        &mut self,
        w: &crate::projects::Workspace,
        track: &str,
        unlocked: bool,
    ) -> HashMap<usize, Submenu> {
        use crate::projects::library::{Assignment, Source};
        use crate::session::SessionCommand;
        use std::collections::BTreeMap;

        #[derive(Default)]
        struct Folder(BTreeMap<String, Folder>);
        fn branch(
            menu: &mut NativeMenu,
            title: &str,
            source: Source,
            node: &Folder,
            track: &str,
            assignment: &Assignment,
            approved: bool,
            unlocked: bool,
        ) -> Submenu {
            let state = assignment.folder_state(&source);
            let mark = match state {
                "full" => "  ✓",
                "partial" => "  ◐",
                _ => "",
            };
            let sub = Submenu::new(format!("{title}{mark}"), true);
            let root = source.path.is_empty();
            let toggle = muda::CheckMenuItem::new(
                if root {
                    "Entire library"
                } else {
                    "Use this folder"
                },
                unlocked && approved,
                state == "full",
                None,
            );
            menu.folder_commands.insert(
                toggle.id().clone(),
                SessionCommand::SetPoolFolderIncluded {
                    track: Some(track.into()),
                    folder: source.spec(),
                    included: state != "full",
                },
            );
            sub.append(&toggle).unwrap();
            let only = MenuItem::new(
                if root {
                    "Use only this library"
                } else {
                    "Use only this folder"
                },
                unlocked,
                None,
            );
            menu.folder_commands.insert(
                only.id().clone(),
                SessionCommand::SetLibraryPool {
                    track: Some(track.into()),
                    scope: vec![source.spec()],
                    inherit: false,
                },
            );
            sub.append(&only).unwrap();
            if !node.0.is_empty() {
                sub.append(&Standard::separator()).unwrap();
            }
            for (name, child) in &node.0 {
                let path = if root {
                    name.clone()
                } else {
                    format!("{}/{name}", source.path)
                };
                let nested = branch(
                    menu,
                    name,
                    Source {
                        library: source.library.clone(),
                        path,
                    },
                    child,
                    track,
                    assignment,
                    approved,
                    unlocked,
                );
                sub.append(&nested).unwrap();
            }
            sub
        }
        self.folder_commands.clear();
        let Ok(song) = w.song() else {
            return Default::default();
        };
        let pools = &song.doc.pools;
        let assignment = pools.tracks.get(track).unwrap_or(&pools.song);
        let approved = w.resolved(Some(track), None).is_ok_and(|(_, _, ok)| ok);
        let mut roots = HashMap::<String, Folder>::new();
        for source in w.media_tree() {
            let mut node = roots.entry(source.library).or_default();
            for part in source.path.split('/').filter(|s| !s.is_empty()) {
                node = node.0.entry(part.into()).or_default();
            }
        }
        w.catalog
            .libraries
            .iter()
            .enumerate()
            .filter_map(|(i, lib)| {
                let root = roots.get(&lib.id)?;
                Some((
                    i,
                    branch(
                        self,
                        &lib.name,
                        Source {
                            library: lib.id.clone(),
                            path: String::new(),
                        },
                        root,
                        track,
                        assignment,
                        approved,
                        unlocked,
                    ),
                ))
            })
            .collect()
    }
    pub(super) fn library_popup(
        &mut self,
        window: &Window,
        items: Vec<(MenuAction, String)>,
        status: Vec<(MenuAction, String)>,
        x: f32,
        y: f32,
    ) {
        use MenuAction::*;
        let menu = muda::Menu::new();
        self.popup_actions.clear();
        let mut groups = [
            ("Library status", status),
            ("Manage library", vec![]),
            ("CLAP · sound search", vec![]),
            ("Auto tags", vec![]),
            ("Harmony · JIT", vec![]),
            ("Song and track pools", vec![]),
            ("Indexing · all libraries", vec![]),
            ("Manage models", vec![]),
        ];
        let mut direct = Vec::new();
        for (action, label) in items {
            let group = match action {
                LibraryPickMetadataSource(_)
                | CorpusOpen(_)
                | SemanticAction("query" | "inspect-harmony") => {
                    direct.push((action, label));
                    continue;
                }
                LibraryRefresh | LibraryLocate | LibraryRemove | LibraryMetadataSource => 1,
                SemanticAction(
                    "install" | "remove" | "harmonic-install" | "harmonic-remove" | "cancel",
                ) => 7,
                SemanticAction("harmonic-refresh" | "tags-refresh" | "retry")
                | IndexControl(..) => 6,
                SemanticAction(k) if k.starts_with("tags-") => 3,
                SemanticAction(k) if k.starts_with("harmonic-") => 4,
                SemanticAction(_) => 2,
                _ => 5,
            };
            groups[group].1.push((action, label));
        }
        for (name, rows) in groups {
            if rows.is_empty() {
                continue;
            }
            let sub = Submenu::new(name, true);
            for (action, label) in rows {
                let enabled = action != MatchLabel;
                let id = if matches!(
                    action,
                    SemanticAction(
                        "files"
                            | "hits"
                            | "tags-files"
                            | "tags-hits"
                            | "tags-experimental"
                            | "tags-acoustic"
                    ) | TrackRollSource(..)
                ) {
                    let item = muda::CheckMenuItem::new(
                        label.trim_start_matches("✓ "),
                        enabled,
                        label.starts_with("✓ "),
                        None,
                    );
                    sub.append(&item).unwrap();
                    item.id().clone()
                } else {
                    let item = MenuItem::new(label, enabled, None);
                    sub.append(&item).unwrap();
                    item.id().clone()
                };
                if enabled {
                    self.popup_actions.insert(id, action);
                }
            }
            menu.append(&sub).unwrap();
        }
        for (action, label) in direct {
            let item = MenuItem::new(label, true, None);
            menu.append(&item).unwrap();
            self.popup_actions.insert(item.id().clone(), action);
        }
        Self::popup_at(
            window,
            &menu,
            Some(muda::dpi::LogicalPosition::new(x, y).into()),
        );
    }
    pub(super) fn actions_popup(
        &mut self,
        window: &Window,
        items: Vec<(MenuAction, String, bool)>,
        mut folders: HashMap<usize, Submenu>,
        x: f32,
        y: f32,
    ) {
        let menu = Menu::new();
        self.popup_actions.clear();
        let indexing = Submenu::new("Indexing · all libraries", true);
        let mut added_indexing = false;
        let filters = Submenu::new("Filter by Similar", true);
        let selected = items
            .iter()
            .find_map(|(a, l, _)| {
                matches!(a, MenuAction::AutoTagChoice(..))
                    .then(|| l.strip_prefix("✓ "))
                    .flatten()
            })
            .unwrap_or("Custom");
        let auto = Submenu::new(
            if selected == "Off" {
                "Tags (Auto)".into()
            } else {
                format!("Tags (Auto) · {selected}")
            },
            true,
        );
        let mut groups = HashMap::new();
        let libraries = Submenu::new("Track libraries", true);
        for (action, label, enabled) in items {
            if let MenuAction::IndexControl(group, _) = action {
                if group == crate::projects::index_control::Group::All {
                    let item = MenuItem::new(label, enabled, None);
                    menu.append(&item).unwrap();
                    self.popup_actions.insert(item.id().clone(), action);
                } else {
                    if !added_indexing {
                        menu.append(&indexing).unwrap();
                        added_indexing = true;
                    }
                    let item = MenuItem::new(label, enabled, None);
                    indexing.append(&item).unwrap();
                    self.popup_actions.insert(item.id().clone(), action);
                }
                continue;
            }
            if let MenuAction::HeaderLibraryIncluded(_, index, _) = action
                && let Some(sub) = folders.remove(&index)
            {
                libraries.append(&sub).unwrap();
                continue;
            }
            if matches!(
                action,
                MenuAction::HeaderInheritPool(_) | MenuAction::HeaderLibraryIncluded(..)
            ) {
                if matches!(action, MenuAction::HeaderInheritPool(_)) {
                    menu.append(&libraries).unwrap();
                }
                let item = muda::CheckMenuItem::new(
                    label.trim_start_matches("✓ "),
                    enabled,
                    label.starts_with("✓ "),
                    None,
                );
                libraries.append(&item).unwrap();
                self.popup_actions.insert(item.id().clone(), action);
                continue;
            }
            if let MenuAction::AutoTagChoice(_, choice) = action {
                use crate::projects::derived_tags::Choice;
                let parent = match choice {
                    Choice::Off => {
                        filters.append(&auto).unwrap();
                        &auto
                    }
                    Choice::Same | Choice::Subtype => &auto,
                    Choice::Named(id) => {
                        let group = crate::projects::derived_tags::menu_group(id);
                        groups.entry(group).or_insert_with(|| {
                            let sub = Submenu::new(group, true);
                            auto.append(&sub).unwrap();
                            sub
                        })
                    }
                };
                let item = muda::CheckMenuItem::new(
                    label.trim_start_matches("✓ "),
                    enabled,
                    label.starts_with("✓ "),
                    None,
                );
                parent.append(&item).unwrap();
                self.popup_actions.insert(item.id().clone(), action);
                continue;
            }
            if let MenuAction::SemanticRollField(_, "tags") = action {
                let item = MenuItem::new("Advanced tag filters…", enabled, None);
                filters.append(&item).unwrap();
                self.popup_actions.insert(item.id().clone(), action);
                continue;
            }
            if let MenuAction::TrackRollFilter(_, filter, enable) = action {
                if filter == crate::projects::library::RollFilter::Character {
                    menu.append(&filters).unwrap();
                }
                let item = muda::CheckMenuItem::new(
                    if filter == crate::projects::library::RollFilter::Tags {
                        "Tags (Authored)"
                    } else {
                        filter.label()
                    },
                    enabled,
                    !enable,
                    None,
                );
                filters.append(&item).unwrap();
                self.popup_actions.insert(item.id().clone(), action);
                continue;
            }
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
        let rhythm = MenuItem::with_id("sample-rhythm", "Rhythm Grid…", available, None);
        menu.append_items(&[&editor, &rhythm, &a, &b]).unwrap();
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

#[derive(Default)]
struct AgentMenu {
    commands: HashMap<muda::MenuId, (&'static str, &'static str)>,
    checks: Vec<muda::CheckMenuItem>,
    workers: Option<Submenu>,
    presets: Option<Submenu>,
}
impl AgentMenu {
    fn install(root: &Menu) -> Self {
        let mut this = Self::default();
        let menu = Submenu::new("Agent", true);
        let presets = Submenu::new("Preset", true);
        for (label, value) in [
            ("Auto (Optimized)", "auto"),
            ("Iterative (Optimized)", "iterative"),
            ("Iterative (Legacy)", "legacy"),
        ] {
            this.check(&presets, label, "preset", value);
        }
        menu.append(&presets).unwrap();
        this.presets = Some(presets);
        let advanced = Submenu::new("Advanced Settings", true);
        for (label, key) in [
            ("Composition", ""),
            ("High-Level Composition", "composition"),
            ("Rhythmic Patterns", "patterns"),
            ("Pattern Variations", "variations"),
            ("Automatic Level Balancing", "balance"),
            ("Automatic Mix Check", "mix_check"),
            ("Batching", ""),
            ("Batch Tool Calls", "batching"),
            ("Mix Analysis Workers", "workers"),
            ("Metadata", ""),
            ("Enhanced Search Metadata", "search_metadata"),
            ("Detailed Project Assets", "project_details"),
            ("Automatic Rhythm Details", "rhythm"),
            ("Diagnostics", ""),
            ("Token Usage Logging", "token_logging"),
            ("Tool Timing Logging", "tool_timing"),
        ] {
            if key.is_empty() {
                if label != "Composition" {
                    advanced.append(&Standard::separator()).unwrap();
                }
                advanced.append(&MenuItem::new(label, false, None)).unwrap();
                continue;
            }
            if key == "workers" {
                let sub = Submenu::new(label, true);
                for value in ["automatic", "1", "2", "4", "8"] {
                    this.check(
                        &sub,
                        if value == "automatic" {
                            "Automatic"
                        } else {
                            value
                        },
                        key,
                        value,
                    );
                }
                advanced.append(&sub).unwrap();
                this.workers = Some(sub);
            } else {
                this.check(&advanced, label, key, "");
            }
        }
        menu.append(&advanced).unwrap();
        root.append(&menu).unwrap();
        this.sync();
        this
    }
    fn check(&mut self, menu: &Submenu, label: &str, key: &'static str, value: &'static str) {
        let item = muda::CheckMenuItem::new(label, true, false, None);
        menu.append(&item).unwrap();
        self.commands.insert(item.id().clone(), (key, value));
        self.checks.push(item);
    }
    fn sync(&self) {
        let state = crate::agent::settings::state();
        let enabled = |key: &str| {
            state["overrides"].get(key).is_none()
                && !state["disabled"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|k| k == key)
        };
        if let Some(sub) = &self.presets {
            sub.set_text(if state["preset"] == "custom" {
                "Preset (Custom)"
            } else {
                "Preset"
            });
        }
        if let Some(sub) = &self.workers {
            sub.set_enabled(enabled("workers"));
        }
        for item in &self.checks {
            let (key, val) = self.commands[item.id()];
            let current = if key == "preset" {
                &state["preset"]
            } else {
                &state["configured"][key]
            };
            item.set_checked(if val.is_empty() {
                current == true
            } else {
                current == val
            });
            item.set_enabled(enabled(key));
        }
    }
}
