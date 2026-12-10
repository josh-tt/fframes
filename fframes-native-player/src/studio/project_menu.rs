use super::*;
use crate::projects::MenuAction;

// Fit the visible label without changing the underlying pool description.
pub(super) fn fit_pool_label(
    label: &str,
    width: f32,
    measure: impl Fn(&str) -> f32,
) -> std::borrow::Cow<'_, str> {
    if measure(label) <= width {
        return label.into();
    }
    let room = width - measure("…");
    if room < 0. {
        return "".into();
    }
    let mut end = 0;
    for (i, c) in label.char_indices() {
        let next = i + c.len_utf8();
        if measure(&label[..next]) > room {
            break;
        }
        end = next;
    }
    format!("{}…", label[..end].trim_end()).into()
}

#[cfg(test)]
#[test]
fn pool_caption_fits_without_cutting_a_character() {
    let width = |s: &str| s.chars().count() as f32;
    assert_eq!(fit_pool_label("Track pool", 10., width), "Track pool");
    assert_eq!(fit_pool_label("踢鼓和鈸", 3., width), "踢鼓…");
    assert_eq!(fit_pool_label("Track pool", 0., width), "");
}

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

impl Studio {
    pub(crate) fn roll_targets(&self, track: &str) -> Vec<String> {
        if self.header_selected(track) {
            self.selected_track_ids().into_iter().collect()
        } else {
            vec![track.to_owned()]
        }
    }
    pub(crate) fn track_header_actions(
        &self,
        i: usize,
        source: crate::projects::library::TrackRollSource,
    ) -> Vec<(MenuAction, String, bool)> {
        use MenuAction::*;
        let Some(t) = self.arrangement.tracks.get(i) else {
            return vec![];
        };
        let selected = t
            .regions
            .iter()
            .filter(|r| self.selection.contains(&r.id))
            .count();
        let one = selected == 1 && self.selection.len() == 1;
        let targets = self.roll_targets(&t.id);
        let unlocked = !self
            .arrangement
            .tracks
            .iter()
            .any(|v| v.state.locked && targets.contains(&v.id));
        let mut same_source = true;
        let mut items = vec![
            (
                RollSelected(i),
                "Roll Selected Regions".into(),
                !t.state.locked && selected > 0,
            ),
            (
                RollAll(i),
                "Roll Entire Track".into(),
                !t.state.locked && !t.regions.is_empty(),
            ),
            (HeaderLibraries(i), "Sample Libraries…".into(), true),
            (InspectRegion, "Inspect source…".into(), one),
            (
                ProcessView("region"),
                "Process selected region…".into(),
                one,
            ),
            (
                MatchRegion(false),
                "Match region’s source file…".into(),
                one,
            ),
            (
                MatchRegion(true),
                "Match source hit at region start…".into(),
                one,
            ),
        ];
        if targets.len() > 1 {
            items.insert(
                0,
                (
                    HeaderDice(i),
                    format!("Roll {} selected tracks", targets.len()),
                    crate::projects::populated_roll_tracks(&self.arrangement, targets.clone())
                        .is_ok(),
                ),
            );
        }
        if let Some(host) = &self.workspace {
            let w = host.lock().unwrap();
            if let Ok(song) = w.song() {
                let pools = &song.doc.pools;
                same_source = targets.iter().all(|id| {
                    pools
                        .track_roll_sources
                        .get(id)
                        .copied()
                        .unwrap_or_default()
                        == source
                });
                let filters = targets
                    .iter()
                    .map(|id| pools.roll_filters(id))
                    .collect::<Vec<_>>();
                for filter in crate::projects::library::RollFilter::ALL {
                    let key = filter.label().to_ascii_lowercase().replace(' ', "-");
                    let checked = filters.iter().all(|f| f[&key] == true);
                    items.push((
                        TrackRollFilter(i, filter, !checked),
                        format!(
                            "{}Filter by Similar › {}",
                            if checked { "✓ " } else { "" },
                            filter.label()
                        ),
                        unlocked,
                    ));
                }
                let tag_settings = song
                    .doc
                    .pools
                    .semantic_roll
                    .get(&t.id)
                    .cloned()
                    .unwrap_or_default();
                #[cfg(any(target_os = "macos", windows))]
                {
                    use crate::projects::derived_tags::{Choice, menu_terms};
                    let current = Choice::current(&tag_settings);
                    let [broad, specific] = crate::projects::derived_tags::track_types(&w, &t.id);
                    let broad = format!("Same type · {broad}");
                    let specific = format!("Same subtype · {specific}");
                    let options = [
                        (Choice::Off, "Off"),
                        (Choice::Same, broad.as_str()),
                        (Choice::Subtype, specific.as_str()),
                    ]
                    .into_iter()
                    .chain(
                        menu_terms()
                            .iter()
                            .map(|t| (Choice::Named(t.id.as_str()), t.display.as_str())),
                    );
                    for (choice, name) in options {
                        let mark = if current == Some(choice) { "✓ " } else { "" };
                        items.push((
                            AutoTagChoice(i, choice),
                            format!("{mark}{name}"),
                            !t.state.locked,
                        ));
                    }
                }
                #[cfg(not(any(target_os = "macos", windows)))]
                items.push((
                    SemanticRollField(i, "same_type"),
                    format!(
                        "{}Tags (Auto) · Same type",
                        if tag_settings.same_type { "✓ " } else { "" }
                    ),
                    !t.state.locked,
                ));
                #[cfg(not(any(target_os = "macos", windows)))]
                items.push((
                    AutoTagChoice(
                        i,
                        if tag_settings.same_subtype {
                            crate::projects::derived_tags::Choice::Off
                        } else {
                            crate::projects::derived_tags::Choice::Subtype
                        },
                    ),
                    format!(
                        "{}Tags (Auto) · Same subtype",
                        if tag_settings.same_subtype {
                            "✓ "
                        } else {
                            ""
                        }
                    ),
                    !t.state.locked,
                ));
                items.push((
                    SemanticRollField(i, "tags"),
                    if tag_settings.required_tags.is_empty() {
                        "Advanced tag filters…".into()
                    } else {
                        format!("Advanced tag filters · {}…", tag_settings.required_tags)
                    },
                    !t.state.locked,
                ));
                if let Some(s) = song
                    .doc
                    .pools
                    .semantic_roll
                    .get(&t.id)
                    .filter(|s| s.enabled)
                {
                    items.push((
                        SemanticRollField(i, "strength"),
                        format!("Semantic strength · {}%…", s.amount()),
                        !t.state.locked,
                    ));
                    items.push((
                        SemanticRollField(i, "description"),
                        format!("Semantic description · {}…", s.description),
                        !t.state.locked,
                    ));
                }
                let inherited = targets.iter().all(|id| !pools.tracks.contains_key(id));
                items.push((
                    HeaderInheritPool(i),
                    format!("{}Use song pool", if inherited { "✓ " } else { "" }),
                    unlocked,
                ));
                for (index, lib) in w.catalog.libraries.iter().enumerate() {
                    let folder = crate::projects::library::Source {
                        library: lib.id.clone(),
                        path: String::new(),
                    };
                    let state = pools.shared_folder_state(&targets, &folder);
                    let mark = match state {
                        "full" => "✓ ",
                        "partial" => "◐ ",
                        _ => "",
                    };
                    items.push((
                        HeaderLibraryIncluded(i, index, state != "full"),
                        format!("{mark}{}", lib.name),
                        unlocked,
                    ));
                }
            }
        }
        for v in crate::projects::library::TrackRollSource::CHOICES {
            items.push((
                TrackRollSource(i, v),
                format!(
                    "{}Roll source · {}{}",
                    if same_source && v == source {
                        "✓ "
                    } else {
                        ""
                    },
                    v.label(),
                    if targets.len() > 1 {
                        format!(" · {} tracks", targets.len())
                    } else {
                        String::new()
                    }
                ),
                unlocked,
            ));
        }
        items.push((
            DeleteSelectedTracks,
            "Delete Selected Tracks".into(),
            !t.state.locked,
        ));
        items
    }
}
impl StudioLayout {
    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn track_header_menu_anchor(&self, m: &Studio, i: usize) -> Option<(f32, f32)> {
        let id = &m.arrangement.tracks.get(i)?.id;
        let row = m.row_for_track(id)?;
        let (_, top, height) = self
            .visible_rows(m, m.state.scroll.audio)
            .find(|(r, _, _)| *r == row)?;
        let (menu, _) = self.roll_buttons(top, height);
        Some((menu.left, menu.bottom))
    }
    fn project_widgets(&self, m: &Studio) -> Vec<(MenuAction, String, Rect)> {
        use MenuAction::*;
        let Some(host) = &m.workspace else {
            return vec![];
        };
        let mut out = Vec::new();
        let library = host.lock().unwrap().browser.is_some();
        if !m.file_menu {
            if self.harmonic_height > 0. || self.sample_editor_expanded {
                let [harmony, sample] = self.lower_editor_tabs();
                let strip = self.lower_editor_strip();
                out.extend([
                    (HarmonyStage, "Harmony".into(), harmony),
                    (SampleStage, "Sample Editor".into(), sample),
                ]);
                if m.sample_stage.open && self.sample_editor_toolbar().is_none() {
                    if strip.width() >= 330.
                        && (!self.sample_editor_expanded || m.sample_stage.expanded)
                    {
                        out.push((
                            ExpandSampleStage,
                            if self.sample_editor_expanded {
                                "Split View"
                            } else {
                                "Expand"
                            }
                            .into(),
                            Rect::from_xywh(strip.right - 122., sample.top, 82., sample.height()),
                        ));
                    }
                    out.push((
                        CloseSampleStage,
                        "×".into(),
                        Rect::from_xywh(strip.right - 34., sample.top, 26., sample.height()),
                    ));
                }
            }
            if !self.sample_editor_expanded && cfg!(feature = "audio") && self.stage.width() > 210.
            {
                out.push((
                    MixVisualizer,
                    if m.state.mix_visualizer {
                        "Show Picture"
                    } else {
                        "Mix Visualizer"
                    }
                    .into(),
                    Rect::from_xywh(self.stage.right - 110., self.stage.top + 4., 104., 26.),
                ));
                if m.state.mix_visualizer {
                    out.push((
                        VisualizerStyle,
                        if m.state.string_style {
                            "Rings"
                        } else {
                            "Strings"
                        }
                        .into(),
                        Rect::from_xywh(self.stage.right - 181., self.stage.top + 4., 67., 26.),
                    ));
                }
            }
            #[cfg(not(any(target_os = "macos", windows)))]
            out.push((
                Menu,
                "File".into(),
                Rect::from_xywh(self.stage.left + 6., self.stage.bottom - 34., 48., 26.),
            ));
            if self.media_panel().is_some() {
                let tabs = [
                    (LibrariesTab, "Libraries", 8., 70.),
                    (ProjectTab, "Project", 80., 60.),
                    (
                        EditorTab,
                        if self.media_panel().unwrap().width() >= 235. {
                            "Sample Editor"
                        } else {
                            "Editor"
                        },
                        142.,
                        (self.media_panel().unwrap().width() - 146.).clamp(34., 92.),
                    ),
                ];
                for (action, label, x, w) in tabs {
                    out.push((action, label.into(), Rect::from_xywh(x, 3., w, 26.)));
                }
            }
            if let Some(p) = self.media_panel().filter(|_| !library) {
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
                        Rect::from_xywh(p.right - 34., 46. + Self::media_tab_height(m), 26., 24.),
                    ));
                    #[cfg(not(any(target_os = "macos", windows)))]
                    out.push((
                        Place,
                        "Place".into(),
                        Rect::from_xywh(p.right - 100., 46. + Self::media_tab_height(m), 48., 24.),
                    ));
                    #[cfg(not(any(target_os = "macos", windows)))]
                    out.push((
                        ProjectEditor,
                        "Editor".into(),
                        Rect::from_xywh(p.right - 153., 46. + Self::media_tab_height(m), 48., 24.),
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
                                46. + Self::media_tab_height(m),
                                51.,
                                24.,
                            ),
                        ));
                    }
                } else {
                    out.push((
                        Import,
                        "+".into(),
                        Rect::from_xywh(
                            (p.right - 118.).min(112.),
                            8. + Self::media_tab_height(m),
                            24.,
                            24.,
                        ),
                    ));
                }
            }
            if m.selected_section.is_none()
                && m.view_mode() != TimelineViewMode::PackedLanes
                && let Some(track) = m.active_arrangement_track()
                && let Some(p) = self.inspector().and_then(|p| Self::track_header(m, p))
            {
                let w = host.lock().unwrap();
                out.push((
                    TrackLibraries,
                    w.pool_label(Some(&track.id)),
                    Rect::from_xywh(p.left + MARGIN, p.top + 24., p.width() - 2. * MARGIN, 24.),
                ));
            }
            #[cfg(not(any(target_os = "macos", windows)))]
            out.push((
                SongLibraries,
                "Libraries".into(),
                Rect::from_xywh(self.stage.left + 58., self.stage.bottom - 34., 70., 26.),
            ));
            if !self.portrait
                && matches!(
                    m.view_mode(),
                    TimelineViewMode::Tracks | TimelineViewMode::Regions
                )
            {
                let mut popup = vec![];
                for (row, top, height) in self.visible_rows(m, m.state.scroll.audio) {
                    let Some(id) = &m.lanes()[row].track_id else {
                        continue;
                    };
                    let Some(i) = m.arrangement.tracks.iter().position(|t| t.id == id.0) else {
                        continue;
                    };
                    let (menu, dice) = self.roll_buttons(top, height);
                    out.push((HeaderRollMenu(i), "…".into(), menu));
                    out.push((HeaderDice(i), String::new(), dice));
                    if !cfg!(any(target_os = "macos", windows)) && m.roll_menu == Some(i) {
                        let y = (menu.bottom + 1.).min(self.timeline.bottom - 208.).max(0.);
                        let source = host
                            .lock()
                            .unwrap()
                            .track_roll_source(&id.0)
                            .unwrap_or_default();
                        for (j, (a, label, _enabled)) in
                            m.track_header_actions(i, source).into_iter().enumerate()
                        {
                            popup.push((
                                a,
                                label.into(),
                                Rect::from_xywh(menu.left.max(0.), y + j as f32 * 26., 213., 25.),
                            ));
                        }
                    }
                }
                out.extend(popup);
            }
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
                PromptAudioTrackCount,
                "+ Tracks…".into(),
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
    pub(super) fn roll_buttons(&self, top: f32, height: f32) -> (Rect, Rect) {
        let first = self.header_buttons(top, height)[0].1;
        let step = first.width() + 2.;
        let button = |offset: f32| {
            Rect::from_xywh(
                first.left - offset * step,
                first.top,
                first.width(),
                first.height(),
            )
        };
        (button(2.), button(1.))
    }
    pub(super) fn project_hit(&self, p: Point, m: &Studio) -> Option<Control> {
        if !m.file_menu
            && let Some(panel) = self.media_panel()
            && panel.contains(p)
            && p.y >= Self::media_tab_height(m)
            && p.y < panel.bottom - 6.
            && let Some(host) = &m.workspace
            && let Some(browser) = &host.lock().unwrap().browser
        {
            return Some(
                self.library_widgets(m, browser)
                    .into_iter()
                    .rev()
                    .filter(|(a, _, _)| {
                        p.y >= Self::LIBRARY_ROWS_TOP
                            || matches!(
                                a,
                                MenuAction::MatchBack
                                    | MenuAction::InspectBack
                                    | MenuAction::InspectPlay(_)
                                    | MenuAction::InspectHit(_)
                                    | MenuAction::InspectStep(_)
                                    | MenuAction::InspectMatch
                                    | MenuAction::MatchPreset(_)
                                    | MenuAction::ProcessView("back")
                                    | MenuAction::CorpusOpen(false)
                                    | MenuAction::MatchLabel
                                    | MenuAction::MatchPlay(_)
                                    | MenuAction::LibraryRegister
                                    | MenuAction::LibraryLayout(_)
                                    | MenuAction::LibrarySearch
                                    | MenuAction::StopListen
                                    | MenuAction::SongLibraries
                                    | MenuAction::LibraryTrackTarget
                                    | MenuAction::LibraryPoolMenu
                                    | MenuAction::LibraryBack
                                    | MenuAction::LibraryBreadcrumb(_)
                            )
                    })
                    .find(|(_, _, r)| r.contains(p))
                    .map_or(Control::Bar, |(a, _, _)| Control::ProjectAction(a)),
            );
        }
        self.project_widgets(m)
            .into_iter()
            .rev()
            .find(|(action, _, r)| {
                r.contains(p)
                    && (!self.sample_editor_expanded
                        || !self.lower_editor_panel().contains(p)
                        || matches!(
                            action,
                            MenuAction::HarmonyStage
                                | MenuAction::SampleStage
                                | MenuAction::ExpandSampleStage
                                | MenuAction::CloseSampleStage
                        ))
            })
            .map(|(a, _, _)| Control::ProjectAction(a))
            .or_else(|| {
                (m.file_menu
                    || (p.y < Self::media_tab_height(m)
                        && self.media_panel().is_some_and(|panel| panel.contains(p))))
                .then_some(Control::Bar)
            })
    }
    pub(super) fn draw_project_menu(&self, ui: &Ink, m: &Studio, hovered: Option<Control>) {
        let Some(host) = &m.workspace else { return };
        let tab = host.lock().unwrap().media_tab();
        if !m.file_menu
            && let Some(panel) = self.media_panel()
        {
            ui.fill(
                Rect::from_xywh(0., 0., panel.width(), Self::media_tab_height(m)),
                SURFACE,
            );
            let workspace = host.lock().unwrap();
            if !m.library_web_visible
                && let Some(b) = &workspace.browser
            {
                self.draw_libraries(ui, m, b, workspace.auditioning.is_some(), hovered);
            }
        }
        if !m.file_menu {
            let strip = self.stage_tab_strip();
            ui.fill(strip, SURFACE);
            ui.fill(
                Rect::from_xywh(strip.left, strip.bottom - 1., strip.width(), 1.),
                LINE,
            );
        }
        if !m.file_menu && (self.harmonic_height > 0. || self.sample_editor_expanded) {
            let strip = self.lower_editor_strip();
            ui.fill(strip, SURFACE);
            ui.fill(
                Rect::from_xywh(strip.left, strip.top, strip.width(), 1.),
                LINE,
            );
        }
        if !m.file_menu && self.harmonic_height > 0. && !self.sample_editor_expanded {
            let strip = self.lower_editor_strip();
            ui.round(
                Rect::from_xywh(strip.center_x() - 20., strip.top - 2., 40., 3.),
                if hovered == Some(Control::HarmonyDivider) {
                    TEXT
                } else {
                    QUIET
                },
                2.,
            );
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
        let mut tip = None;
        let mut selected = 0;
        let mut populated = 0;
        let mut locked = false;
        for t in m
            .arrangement
            .tracks
            .iter()
            .filter(|t| m.header_selected(&t.id))
        {
            selected += 1;
            if !t.regions.is_empty() {
                populated += 1;
                locked |= t.state.locked;
            }
        }
        for (a, label, r) in widgets {
            use MenuAction::*;
            if matches!(a, Recent(_)) {
                continue;
            }
            if let HeaderDice(i) = a
                && label.is_empty()
            {
                let track = &m.arrangement.tracks[i];
                ui.round(r, AUDIO, 4.);
                let busy = m.roll_in_progress.as_ref();
                let active = busy.filter(|(ids, _)| ids.contains(&track.id));
                let group = selected > 1 && m.header_selected(&track.id);
                let unavailable = if group {
                    locked || populated == 0
                } else {
                    track.state.locked || track.regions.is_empty()
                };
                let color = if busy.is_some() && active.is_none() || unavailable {
                    LINE
                } else {
                    QUIET
                };
                let size = (r.width().min(r.height()) - 4.).clamp(4., 14.);
                let x = r.center_x();
                let y = r.center_y();
                if let Some((_, start)) =
                    active.filter(|(_, start)| start.elapsed() >= ROLL_SPINNER_DELAY)
                {
                    let mut pen = Paint::default();
                    pen.set_anti_alias(true)
                        .set_color(TEXT)
                        .set_style(fframes_skia_renderer::skia_safe::paint::Style::Stroke)
                        .set_stroke_width(1.5);
                    ui.canvas.draw_arc(
                        Rect::from_xywh(x - size / 2., y - size / 2., size, size),
                        (start.elapsed().as_secs_f32() * 300.) % 360.,
                        255.,
                        false,
                        &pen,
                    );
                } else {
                    ui.round(
                        Rect::from_xywh(x - size / 2., y - size / 2., size, size),
                        color,
                        2.,
                    );
                    for (dx, dy) in [
                        (-0.25, -0.25),
                        (0.25, -0.25),
                        (0., 0.),
                        (-0.25, 0.25),
                        (0.25, 0.25),
                    ] {
                        let k = (size * 0.18).max(1.);
                        ui.round(
                            Rect::from_xywh(x + size * dx - k / 2., y + size * dy - k / 2., k, k),
                            CANVAS,
                            1.,
                        );
                    }
                }
                if m.dice_hover == Some(i) && m.roll_menu.is_none() {
                    let n = track
                        .regions
                        .iter()
                        .filter(|r| m.selection.contains(&r.id))
                        .count();
                    let msg = if active.is_some() {
                        format!("Rolling {}…", track.name)
                    } else if busy.is_some() {
                        "Another track is rolling…".into()
                    } else if group && locked {
                        "Unlock selected tracks before rolling".into()
                    } else if group && populated == 0 {
                        "Selected tracks have no regions".into()
                    } else if group {
                        format!("Roll all regions on {selected} selected tracks")
                    } else if track.state.locked {
                        "Track is locked".into()
                    } else if track.regions.is_empty() {
                        "Track has no regions".into()
                    } else if n > 0 {
                        format!("Roll {n} selected regions on {}", track.name)
                    } else {
                        format!("Roll all {} regions on {}", track.regions.len(), track.name)
                    };
                    tip = Some((r, msg));
                }
                continue;
            }
            if self.sample_editor_expanded
                && self.lower_editor_panel().intersects(r)
                && !matches!(
                    a,
                    HarmonyStage | SampleStage | ExpandSampleStage | CloseSampleStage
                )
            {
                continue;
            }
            if matches!(a, HarmonyStage | SampleStage) {
                let active = (a == SampleStage) == m.sample_stage.open;
                if a == HarmonyStage
                    && let Some(bounds) = self.lower_editor_tab_bounds()
                {
                    ui.round(
                        Rect::from_xywh(bounds.left, bounds.top, 192., 32.),
                        AUDIO,
                        8.,
                    );
                }
                if active {
                    ui.round(r, LINE, 7.);
                }
                ui.clipped_text(
                    &label,
                    Rect::from_ltrb(r.left + 8., r.top, r.right - 5., r.bottom),
                    r.center_y() + 4.,
                    12.,
                    if active { TEXT } else { QUIET },
                    active,
                );
                continue;
            }
            let quiet = matches!(a, Forget(_) | Dismiss);
            if !quiet {
                ui.round(
                    r,
                    if a == New
                        || (a == LibrariesTab && tab == "libraries")
                        || (a == EditorTab && tab == "editor")
                        || (a == ProjectTab && tab == "project")
                    {
                        LINE
                    } else {
                        AUDIO
                    },
                    5.,
                );
            }
            let mut f = ui.font.clone();
            let size = if a == Import || label == "…" {
                17.
            } else {
                12.
            };
            f.set_size(size);
            if a == TrackLibraries {
                let inner = Rect::from_ltrb(r.left + 8., r.top, r.right - 8., r.bottom);
                let text = fit_pool_label(&label, inner.width(), |s| f.measure_str(s, None).0);
                ui.clipped_text(&text, inner, r.center_y() + size * 0.34, size, TEXT, false);
                continue;
            }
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
        if let Some((r, msg)) = tip {
            let f = ui.font.with_size(12.).unwrap();
            let width = f.measure_str(&msg, None).0 + 16.;
            let rect = Rect::from_xywh(
                r.right,
                (r.bottom + 1.).min(self.timeline.bottom - 25.),
                width,
                24.,
            );
            ui.round(rect, LINE, 4.);
            ui.text(&msg, rect.left + 8., rect.center_y() + 4., 12., TEXT, false);
        }
    }
}
