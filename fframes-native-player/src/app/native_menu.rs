//! Platform menu lifetime follows the attached project window.
mod arrange;

use super::*;
use crate::controls::ArrangeGroup;
use crate::projects::MenuAction;
use crate::projects::library::{Assignment, Source};
use muda::{ContextMenu, Menu, MenuItem, PredefinedMenuItem as Standard, Submenu};
use std::collections::{BTreeMap, HashMap};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Default)]
struct TrackFolder {
    assignable: bool,
    children: BTreeMap<String, TrackFolder>,
}

impl TrackFolder {
    fn insert(&mut self, source: &Source) {
        let mut node = self.children.entry(source.library.clone()).or_default();
        for part in source.path.split('/').filter(|s| !s.is_empty()) {
            node = node.children.entry(part.into()).or_default();
        }
        node.assignable = true;
    }

    // Only fully included subtrees are safe to assign directly. Ancestors
    // created on the way to a matching folder are navigation only.
    fn choices(sources: Vec<Source>, song: &Assignment) -> (Self, Option<Self>) {
        let mut all = Self::default();
        let mut primary = Self::default();
        let filtered =
            !song.scopes.is_empty() && sources.iter().any(|s| song.folder_state(s) != "full");
        for source in sources {
            all.insert(&source);
            if filtered && song.folder_state(&source) == "full" {
                primary.insert(&source);
            }
        }
        if primary.children.is_empty() {
            (all, None)
        } else {
            (primary, Some(all))
        }
    }
}

#[derive(Default)]
pub(super) struct TrackFolderMenus {
    primary: Vec<Submenu>,
    all: Option<Submenu>,
}

pub(crate) struct NativeMenu {
    agent: AgentMenu,
    view_items: Vec<(Control, muda::CheckMenuItem, Option<(bool, bool)>)>,
    root: Menu,
    recent: Submenu,
    actions: HashMap<muda::MenuId, MenuAction>,
    folder_commands: HashMap<muda::MenuId, crate::session::SessionCommand>,
    recent_ids: Vec<muda::MenuId>,
    popup_actions: HashMap<muda::MenuId, MenuAction>,
    arrange_items: arrange::Items,
    arrange_popup: arrange::Items,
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
        add(&file, "Clean Up Project…", open, CleanUp);
        add(&file, "Import Audio…", open, Import);
        add(&file, "Import Audio as WAV…", open, ImportWav);
        let libraries = Submenu::new("Libraries", true);
        add(
            &libraries,
            "Register or Rescan Folder…",
            true,
            LibraryRegister,
        );
        add(&libraries, "Refresh All Libraries", true, LibraryRefreshAll);
        add(&libraries, "Song Libraries…", open, SongLibraries);
        add(
            &libraries,
            "Link Splice Download Folder…",
            true,
            SpliceFolder,
        );
        let arrange = Submenu::new("Arrange", true);
        let region = Submenu::new("Region", true);
        let view = Submenu::new("View", true);
        let mut arrange_items = arrange::Items::new();
        let mut fill = |parent: &Submenu, entries| {
            arrange::append(entries, |item| parent.append(item), &mut arrange_items)
        };
        fill(&track, arrange::entries(ArrangeGroup::Track));
        fill(&region, arrange::entries(ArrangeGroup::Region));
        fill(&view, arrange::entries(ArrangeGroup::View));
        for (label, entries) in [
            ("Cycle", arrange::entries(ArrangeGroup::Cycle)),
            ("Sections", arrange::SECTIONS),
            ("Anchor Song End By", arrange::SONG_END),
            ("Analyze", arrange::entries(ArrangeGroup::Analyze)),
        ] {
            let submenu = Submenu::new(label, open);
            fill(&submenu, entries);
            arrange.append(&submenu).unwrap();
        }
        let mut view_items = Vec::new();
        view.append(&Standard::separator()).unwrap();
        for c in [Control::Focus, Control::Fullscreen] {
            let item = muda::CheckMenuItem::new(
                crate::studio::transport_buttons::label(c).unwrap(),
                open,
                false,
                None,
            );
            view.append(&item).unwrap();
            view_items.push((c, item, None));
        }
        root.append(&file).unwrap();
        let edit = Submenu::new("Edit", true);
        let edit_entries = arrange::entries(ArrangeGroup::Edit);
        #[cfg(target_os = "macos")]
        {
            // AppKit dispatches these selectors to the focused text responder.
            arrange::append(
                &edit_entries[..3],
                |item| edit.append(item),
                &mut arrange_items,
            );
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
        }
        #[cfg(windows)]
        arrange::append(edit_entries, |item| edit.append(item), &mut arrange_items);
        root.append_items(&[&edit, &track, &region, &arrange, &view, &libraries])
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
            arrange_items,
            arrange_popup: Vec::new(),
            #[cfg(windows)]
            hwnd,
        };
        menu.update_recent(w);
        Ok(menu)
    }
    pub(super) fn sync_arrange(
        &mut self,
        layout: Option<&crate::studio::StudioLayout>,
        model: &crate::studio::Studio,
        cycle: bool,
    ) {
        arrange::sync(&mut self.arrange_items, layout, model, cycle);
    }

    pub(super) fn arrange_action(&mut self, id: &muda::MenuId) -> Option<arrange::Action> {
        arrange::action(&mut self.arrange_items, id)
            .or_else(|| arrange::action(&mut self.arrange_popup, id))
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
        targets: &[String],
        unlocked: bool,
    ) -> TrackFolderMenus {
        use crate::projects::library::Pools;
        use crate::session::SessionCommand;

        fn branch(
            menu: &mut NativeMenu,
            title: &str,
            source: Source,
            node: &TrackFolder,
            targets: &[String],
            pools: &Pools,
            approved: bool,
            unlocked: bool,
        ) -> Submenu {
            let state = pools.shared_folder_state(targets, &source);
            let mark = match state {
                "full" => "  ✓",
                "partial" => "  ◐",
                _ => "",
            };
            let sub = Submenu::new(format!("{title}{mark}"), true);
            let root = source.path.is_empty();
            if node.assignable {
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
                        track: Some(targets[0].clone()),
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
                        track: Some(targets[0].clone()),
                        scope: vec![source.spec()],
                        inherit: false,
                    },
                );
                sub.append(&only).unwrap();
                if !node.children.is_empty() {
                    sub.append(&Standard::separator()).unwrap();
                }
            }
            for (name, child) in &node.children {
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
                    targets,
                    pools,
                    approved,
                    unlocked,
                );
                sub.append(&nested).unwrap();
            }
            sub
        }
        self.folder_commands.clear();
        if !unlocked {
            return Default::default();
        }
        let Ok(song) = w.song() else {
            return Default::default();
        };
        let pools = &song.doc.pools;
        let approved = targets
            .iter()
            .all(|id| w.resolved(Some(id), None).is_ok_and(|(_, _, ok)| ok));
        let (primary, all) = TrackFolder::choices(w.media_tree(), &pools.song);
        let mut build = |root: &TrackFolder| {
            w.catalog
                .libraries
                .iter()
                .filter_map(|lib| {
                    let node = root.children.get(&lib.id)?;
                    Some(branch(
                        self,
                        &lib.name,
                        Source {
                            library: lib.id.clone(),
                            path: String::new(),
                        },
                        node,
                        targets,
                        pools,
                        approved,
                        unlocked,
                    ))
                })
                .collect::<Vec<_>>()
        };
        TrackFolderMenus {
            primary: build(&primary),
            all: all.map(|root| {
                let sub = Submenu::new("Browse All", true);
                for item in build(&root) {
                    sub.append(&item).unwrap();
                }
                sub
            }),
        }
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
                SemanticAction("harmonic-refresh" | "tags-refresh" | "retry") => 6,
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
                    ) | LibraryRollSource(..)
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
        folders: TrackFolderMenus,
        count: usize,
        x: f32,
        y: f32,
    ) {
        let menu = Menu::new();
        self.popup_actions.clear();
        let group = |name: &str| {
            Submenu::new(
                if count > 1 {
                    format!("{name} · {count} tracks")
                } else {
                    name.to_owned()
                },
                true,
            )
        };
        let (active, mixed_tags) = items
            .iter()
            .find_map(|(a, _, _)| match a {
                MenuAction::ResetRollFilters(_, n, mixed) => Some((*n, *mixed)),
                _ => None,
            })
            .unwrap_or((Some(0), false));
        let filters = Submenu::new(
            match active {
                Some(0) => "Similarity Filters".into(),
                None => "Similarity Filters · Mixed".into(),
                Some(n) => format!("Similarity Filters · {n} active"),
            },
            true,
        );
        let sources = group("Roll Source");
        let libraries = group("Track Libraries");
        let selected = items
            .iter()
            .find_map(|(a, l, _)| {
                matches!(a, MenuAction::AutoTagChoice(..))
                    .then(|| l.strip_prefix("✓ "))
                    .flatten()
            })
            .unwrap_or("Custom");
        let auto = Submenu::new(
            if mixed_tags {
                "Tags (Auto) · Mixed".into()
            } else if selected == "Off" {
                "Tags (Auto)".into()
            } else {
                format!("Tags (Auto) · {selected}")
            },
            true,
        );
        let mut groups = HashMap::new();
        for (action, label, enabled) in items {
            // The native trees replace the flat root toggles used by the fallback menu.
            if matches!(action, MenuAction::HeaderLibraryIncluded(..)) {
                continue;
            }
            if matches!(action, MenuAction::HeaderInheritPool(_)) {
                menu.append(&Standard::separator()).unwrap();
                menu.append(&sources).unwrap();
                libraries.set_enabled(enabled);
                menu.append(&libraries).unwrap();
                menu.append(&filters).unwrap();
                let item = muda::CheckMenuItem::new(
                    label.trim_start_matches("✓ "),
                    enabled,
                    label.starts_with("✓ "),
                    None,
                );
                libraries.append(&item).unwrap();
                self.popup_actions.insert(item.id().clone(), action);
                if !folders.primary.is_empty() {
                    libraries.append(&Standard::separator()).unwrap();
                    let heading = if folders.all.is_some() {
                        "Song Pool"
                    } else {
                        "Installed Libraries"
                    };
                    libraries
                        .append(&MenuItem::new(heading, false, None))
                        .unwrap();
                    for root in &folders.primary {
                        libraries.append(root).unwrap();
                    }
                }
                if let Some(all) = &folders.all {
                    libraries.append(&Standard::separator()).unwrap();
                    libraries
                        .append(&MenuItem::new("Installed Libraries", false, None))
                        .unwrap();
                    libraries.append(all).unwrap();
                }
                continue;
            }
            if let MenuAction::ResetRollFilters(..) = action {
                let item = MenuItem::new(label, enabled, None);
                filters.append(&item).unwrap();
                filters.append(&Standard::separator()).unwrap();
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
                let item = MenuItem::new(
                    if count > 1 {
                        "Advanced tag filters · Select one track"
                    } else {
                        "Advanced tag filters…"
                    },
                    enabled,
                    None,
                );
                filters.append(&item).unwrap();
                self.popup_actions.insert(item.id().clone(), action);
                continue;
            }
            if let MenuAction::TrackRollFilter(_, filter, enable) = action {
                use crate::projects::library::RollFilter;
                if matches!(filter, RollFilter::TrackName | RollFilter::Tags) {
                    filters.append(&Standard::separator()).unwrap();
                }
                let title = if filter == RollFilter::Tags {
                    "Tags (Authored)"
                } else {
                    filter.label()
                };
                let item = muda::CheckMenuItem::new(
                    if label.starts_with("− ") {
                        format!("− {title}")
                    } else {
                        title.to_owned()
                    },
                    enabled,
                    !enable,
                    None,
                );
                filters.append(&item).unwrap();
                self.popup_actions.insert(item.id().clone(), action);
                continue;
            }
            if matches!(action, MenuAction::SemanticRollField(..)) {
                let item = MenuItem::new(label, enabled, None);
                filters.append(&item).unwrap();
                self.popup_actions.insert(item.id().clone(), action);
                continue;
            }
            let id = if let MenuAction::TrackRollSource(_, source) = action {
                let checked = label.starts_with("✓ ");
                let item = muda::CheckMenuItem::new(source.label(), enabled, checked, None);
                sources.append(&item).unwrap();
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
    pub(super) fn project_samples(
        &mut self,
        window: &Window,
        mut assets: Vec<(String, String)>,
        x: f64,
        y: f64,
    ) {
        let menu = Menu::new();
        self.folder_commands.clear();
        assets.sort_by_cached_key(|a| a.0.to_lowercase());
        if assets.is_empty() {
            menu.append(&MenuItem::new("No samples in Project Media", false, None))
                .unwrap();
        }
        let grouped = assets.len() > 24;
        let mut groups = std::collections::BTreeMap::new();
        for (name, id) in assets {
            let item = MenuItem::new(&name, true, None);
            self.folder_commands.insert(
                item.id().clone(),
                crate::session::SessionCommand::SetSampleEditorView {
                    enabled: true,
                    asset: Some(id),
                    editor: false,
                    expanded: None,
                    height: None,
                    stage: None,
                    parameter: None,
                },
            );
            if grouped {
                let initial = name.chars().next().unwrap_or('#').to_ascii_uppercase();
                groups
                    .entry(initial)
                    .or_insert_with(|| Submenu::new(initial.to_string(), true))
                    .append(&item)
                    .unwrap();
            } else {
                menu.append(&item).unwrap();
            }
        }
        for sub in groups.into_values() {
            menu.append(&sub).unwrap();
        }
        Self::popup_at(
            window,
            &menu,
            Some(muda::dpi::LogicalPosition::new(x, y).into()),
        );
    }

    pub(super) fn plugins(&mut self, window: &Window, candidates: &[String], x: f64, y: f64) {
        use std::collections::BTreeMap;
        let menu = Menu::new();
        self.popup_actions.clear();
        let search = MenuItem::new("Search Plug-ins…", !candidates.is_empty(), None);
        self.popup_actions.insert(
            search.id().clone(),
            MenuAction::ProcessAction("plugin_search", 0),
        );
        menu.append_items(&[&search, &Standard::separator()])
            .unwrap();

        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for (index, key) in candidates.iter().enumerate() {
            let file = key.rsplit('/').next().unwrap_or(key);
            let (format, name) = if let Some(name) = file.strip_suffix(".component") {
                ("Audio Units", name)
            } else if let Some(name) = file.strip_suffix(".vst3") {
                ("VST3", name)
            } else {
                ("Built-in", file)
            };
            groups.entry(format).or_default().push((name, key, index));
        }
        for (format, mut entries) in groups {
            entries.sort_by_cached_key(|(name, _, _)| name.to_lowercase());
            let group = Submenu::new(format, true);
            let mut letters = BTreeMap::<char, Vec<MenuItem>>::new();
            for &(name, key, index) in &entries {
                // The same format can be installed at more than one path.
                let duplicates = entries
                    .iter()
                    .filter(|(other, _, _)| *other == name)
                    .count()
                    > 1;
                let label = if duplicates {
                    format!("{name} · {key}")
                } else {
                    name.to_owned()
                };
                let item = MenuItem::new(label, true, None);
                self.popup_actions.insert(
                    item.id().clone(),
                    MenuAction::ProcessAction("plugin_pick", index),
                );
                if entries.len() > 24 {
                    let letter = name
                        .chars()
                        .next()
                        .filter(char::is_ascii_alphabetic)
                        .map_or('#', |c| c.to_ascii_uppercase());
                    letters.entry(letter).or_default().push(item);
                } else {
                    group.append(&item).unwrap();
                }
            }
            for (letter, items) in letters {
                let sub = Submenu::new(letter.to_string(), true);
                for item in items {
                    sub.append(&item).unwrap();
                }
                group.append(&sub).unwrap();
            }
            menu.append(&group).unwrap();
        }
        if candidates.is_empty() {
            menu.append(&MenuItem::new("No installed plug-ins found", false, None))
                .unwrap();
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

#[cfg(test)]
mod track_folder_tests {
    use super::*;

    fn source(library: &str, path: &str) -> Source {
        Source {
            library: library.into(),
            path: path.into(),
        }
    }

    #[test]
    fn partial_parents_only_navigate_and_excluded_branches_stay_in_all_libraries() {
        let song = Assignment {
            scopes: vec![source("a", "Kit"), source("a", "Kit/Hits/Kicks")],
            exclusions: vec![source("a", "Kit/Hits")],
            ..Default::default()
        };
        let mut tree = [
            "",
            "Kit",
            "Kit/Hits",
            "Kit/Hits/Kicks",
            "Kit/Hits/Snares",
            "Kit/Loops",
            "Other",
        ]
        .map(|path| source("a", path))
        .to_vec();
        tree.push(source("b", ""));
        let (primary, all) = TrackFolder::choices(tree, &song);
        assert_eq!(primary.children.len(), 1);
        let root = &primary.children["a"];
        let kit = &root.children["Kit"];
        let hits = &kit.children["Hits"];
        assert!(!root.assignable && !kit.assignable && !hits.assignable);
        assert!(kit.children["Loops"].assignable && hits.children["Kicks"].assignable);
        assert!(!hits.children.contains_key("Snares") && !root.children.contains_key("Other"));
        let all = all.unwrap();
        assert!(all.children["b"].assignable);
        assert!(all.children["a"].children["Kit"].children["Hits"].children["Snares"].assignable);
    }

    #[test]
    fn song_roots_come_first_without_redundant_or_empty_submenus() {
        let tree = vec![source("a", ""), source("a", "Loops"), source("b", "")];
        let mut song = Assignment::default();
        for scopes in [
            vec![],
            vec![source("missing", "")],
            vec![source("a", ""), source("b", "")],
        ] {
            song.scopes = scopes;
            let (primary, all) = TrackFolder::choices(tree.clone(), &song);
            assert!(all.is_none());
            assert_eq!(primary.children.len(), 2);
        }
        song.scopes = vec![source("a", "")];
        let (primary, all) = TrackFolder::choices(tree, &song);
        assert!(primary.children["a"].children["Loops"].assignable);
        assert!(!primary.children.contains_key("b"));
        assert!(all.unwrap().children["b"].assignable);
    }
}
