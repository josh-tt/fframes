//! Shared entries for the Arrange toolbar popups and the window's native menu bar.
use super::*;
use crate::{
    SectionLaunchQuantization,
    controls::{ArrangeGroup, TextButtonState, TrackButton},
    session::{OverviewStyle, TrackDirection, ViewportAction},
    studio::{Studio, StudioLayout, TimelineViewMode},
};

#[derive(Clone, Copy)]
pub(in crate::app) enum Action {
    Control(Control),
    RollTracks,
    RollSelection,
    Timeline(&'static str, &'static str),
    Launch(SectionLaunchQuantization),
    SnapDivision(fframes::SnapDivision),
}

pub(super) enum Entry {
    Command(&'static str, Action),
    Check(&'static str, Action),
    Submenu(&'static str, &'static [Entry]),
    Separator,
}

#[cfg(feature = "audio")]
use crate::projects::PreviewMode;
use Action::{Control as Cmd, Launch, Timeline};
use Control::*;
use Entry::{Check, Command, Separator};
use ViewportAction::*;

const EDIT: &[Entry] = &[
    Command("Undo", Cmd(History(Direction::Undo))),
    Command("Redo", Cmd(History(Direction::Redo))),
    Separator,
    Command("Copy Selected Regions", Cmd(CopySelectedRegions)),
    Command("Paste at Playhead", Cmd(PasteAtPlayhead)),
    Command("Select All Regions", Cmd(SelectAllRegions)),
];

const CYCLE: &[Entry] = &[
    Check("Cycle Playback", Cmd(Cycle)),
    Separator,
    Command("Set Cycle to Selection", Cmd(SetCycleToSelectedRegions)),
    Command("Select Regions in Cycle", Cmd(SelectRegionsInCycle)),
    Command("Copy Cycle Range", Cmd(CopyCycleRange)),
    Separator,
    Command("Go to Cycle Start", Cmd(GoToCycleStart)),
    Command("Play from Cycle Start", Cmd(PlayFromCycleStart)),
];

const TRACK: &[Entry] = &[
    Command(
        "Add Audio Track",
        Cmd(ProjectAction(MenuAction::AddSingleAudioTrack)),
    ),
    Command(
        "Add Audio Tracks…",
        Cmd(ProjectAction(MenuAction::PromptAudioTrackCount)),
    ),
    Separator,
    Command("Move Track to Position…", Cmd(MoveTrack)),
    Command(
        "Move Selected Tracks Up",
        Cmd(MoveSelectedTracks(TrackDirection::Up)),
    ),
    Command(
        "Move Selected Tracks Down",
        Cmd(MoveSelectedTracks(TrackDirection::Down)),
    ),
    Separator,
    Check(
        "Mute Selected Tracks",
        Cmd(SelectedTrackFlag(TrackButton::Mute)),
    ),
    Check(
        "Solo Selected Tracks",
        Cmd(SelectedTrackFlag(TrackButton::Solo)),
    ),
    Check(
        "Lock Selected Tracks",
        Cmd(SelectedTrackFlag(TrackButton::Lock)),
    ),
    Command("Delete Selected Tracks", Cmd(DeleteSelectedTracks)),
    Separator,
    Command("Roll Selected Tracks", Action::RollTracks),
    Command(
        "Track Sample Libraries…",
        Cmd(ProjectAction(MenuAction::TrackLibraries)),
    ),
];

const REGION: &[Entry] = &[
    Command("Trim Region Start…", Cmd(TrimEdge(true))),
    Command("Trim Region End…", Cmd(TrimEdge(false))),
    Command("Duplicate Selected Regions", Cmd(DuplicateSelectedRegions)),
    Command("Delete Selected Regions", Cmd(DeleteSelectedRegions)),
    Separator,
    Command("Roll Selected Regions", Action::RollSelection),
    Command(
        "Inspect Source…",
        Cmd(ProjectAction(MenuAction::InspectRegion)),
    ),
    Command(
        "Open in Sample Editor…",
        Cmd(ProjectAction(MenuAction::ProcessView("region"))),
    ),
    Entry::Submenu(
        "Find Similar",
        &[
            Command(
                "Entire Source File…",
                Cmd(ProjectAction(MenuAction::MatchRegion(false))),
            ),
            Command(
                "Hit at Region Start…",
                Cmd(ProjectAction(MenuAction::MatchRegion(true))),
            ),
        ],
    ),
    Separator,
    Entry::Submenu(
        "Anchor New Regions By",
        &[
            Check("Beats", Timeline("default_anchor", "beats")),
            Check("Time", Timeline("default_anchor", "time")),
        ],
    ),
    Check(
        "Match New Loops to Song Tempo",
        Cmd(TimingOption("auto_match")),
    ),
];

const NAVIGATION: &[Entry] = &[
    Command("Zoom In Horizontally", Cmd(Zoom(WiderRegions))),
    Command("Zoom Out Horizontally", Cmd(Zoom(NarrowerRegions))),
    Command("Increase Track Row Height", Cmd(Zoom(TallerRows))),
    Command("Decrease Track Row Height", Cmd(Zoom(ShorterRows))),
    Command("Scroll Earlier", Cmd(Zoom(PanEarlier))),
    Command("Scroll Later", Cmd(Zoom(PanLater))),
    Command("Reset Arrange View", Cmd(Zoom(Reset))),
    Separator,
    Check("Follow Playhead", Cmd(FollowPlayhead)),
    Check("Expand Selected Track", Cmd(ToggleSelectedTrackHeight)),
    Check(
        "Normalize Waveform Display",
        Cmd(ToggleTrackWaveformDisplayNormalization),
    ),
];

const VIEW: &[Entry] = &[
    Check("Show Bars & Beats", Cmd(Ruler)),
    Entry::Submenu("Snap", SNAP),
    Check("Show Libraries and Project Media", Cmd(ProjectMedia)),
    Check("Show Track Headers", Cmd(ToggleTrackHeaders)),
    Check("Show Inspector", Cmd(ToggleInspector)),
    Check("Show Agent", Cmd(AgentPane)),
    Entry::Submenu(
        "Arrange Layout",
        &[
            Check("Regions", Cmd(LaneView(TimelineViewMode::Regions))),
            Check("Tracks", Cmd(LaneView(TimelineViewMode::Tracks))),
            Check("Packed Lanes", Cmd(LaneView(TimelineViewMode::PackedLanes))),
            Check("Stems", Cmd(LaneView(TimelineViewMode::Stems))),
        ],
    ),
    Separator,
    #[cfg(feature = "audio")]
    Entry::Submenu(
        "Preview",
        &[
            Check(
                "Picture",
                Cmd(ProjectAction(MenuAction::Preview(PreviewMode::Picture))),
            ),
            Check(
                "Strings",
                Cmd(ProjectAction(MenuAction::Preview(PreviewMode::Strings))),
            ),
            Check(
                "Rings",
                Cmd(ProjectAction(MenuAction::Preview(PreviewMode::Rings))),
            ),
        ],
    ),
    Check("Show Overview", Cmd(ToggleArrangeOverview)),
    Entry::Submenu(
        "Overview Style",
        &[
            Check("Strings", Cmd(ArrangeOverviewStyle(OverviewStyle::Strings))),
            Check(
                "Video Frames",
                Cmd(ArrangeOverviewStyle(OverviewStyle::VideoFrames)),
            ),
        ],
    ),
    Check("Energy Map", Cmd(ToggleEnergy)),
    Check("Show Harmonic Analysis", Cmd(ToggleHarmony)),
    Entry::Submenu("Zoom and Scroll", NAVIGATION),
];

const SNAP: &[Entry] = {
    use fframes::SnapDivision::*;
    &[
        Check("Off", Action::SnapDivision(Off)),
        Check("Bar", Action::SnapDivision(Bar)),
        Check("Beat", Action::SnapDivision(Beat)),
        Check("1/8 Note", Action::SnapDivision(Eighth)),
        Check("1/16 Note", Action::SnapDivision(Sixteenth)),
        Check("1/32 Note", Action::SnapDivision(ThirtySecond)),
        Check("1/8 Triplet", Action::SnapDivision(EighthTriplet)),
        Check("Adaptive", Action::SnapDivision(Adaptive)),
        Separator,
        Check("Snap Playhead to Grid", Cmd(SnapPlayhead)),
    ]
};

const ANALYZE: &[Entry] = &[
    Command(
        "Analyze Mix…",
        Cmd(ProjectAction(MenuAction::Measure("song"))),
    ),
    Command(
        "Analyze Cycle…",
        Cmd(ProjectAction(MenuAction::Measure("cycle"))),
    ),
    Command(
        "Analyze Selected Tracks…",
        Cmd(ProjectAction(MenuAction::Measure("selected"))),
    ),
    Command(
        "Analyze Selected Section…",
        Cmd(ProjectAction(MenuAction::Measure("section"))),
    ),
    Command(
        "Analyze Selection Range…",
        Cmd(ProjectAction(MenuAction::Measure("range"))),
    ),
    Command(
        "Rhythm Grid for Selected Region…",
        Cmd(ProjectAction(MenuAction::Measure("region"))),
    ),
    Separator,
    Command(
        "Cancel Analysis",
        Cmd(ProjectAction(MenuAction::Measure("cancel"))),
    ),
];

pub(super) const SECTIONS: &[Entry] = &[
    Command(
        "Create Section at Playhead…",
        Cmd(ProjectAction(
            MenuAction::CreateArrangementSectionAtPlayhead,
        )),
    ),
    Entry::Submenu(
        "Anchor Selected Section By",
        &[
            Check("Beats", Timeline("section_anchor", "beats")),
            Check("Time", Timeline("section_anchor", "time")),
        ],
    ),
    Entry::Submenu(
        "Launch Sections On",
        &[
            Check("Immediately", Launch(SectionLaunchQuantization::Immediate)),
            Check("Next Beat", Launch(SectionLaunchQuantization::Beat)),
            Check("Next Bar", Launch(SectionLaunchQuantization::Bar)),
        ],
    ),
];

pub(super) const SONG_END: &[Entry] = &[
    Check("Beats", Timeline("end_anchor", "beats")),
    Check("Time", Timeline("end_anchor", "time")),
];

pub(super) fn entries(group: ArrangeGroup) -> &'static [Entry] {
    match group {
        ArrangeGroup::Edit => EDIT,
        ArrangeGroup::Cycle => CYCLE,
        ArrangeGroup::Track => TRACK,
        ArrangeGroup::Region => REGION,
        ArrangeGroup::View => VIEW,
        ArrangeGroup::Analyze => ANALYZE,
        ArrangeGroup::Snap => SNAP,
    }
}

// RollRegions accepts one owner. Never roll a subset of a cross-track selection.
fn roll_selection(model: &Studio) -> Option<usize> {
    if model.selection.is_empty() {
        return None;
    }
    model.arrangement.tracks.iter().position(|track| {
        !track.state.locked
            && track.regions.len() >= model.selection.len()
            && track
                .regions
                .iter()
                .filter(|r| model.selection.contains(&r.id))
                .count()
                == model.selection.len()
    })
}

fn roll_tracks(model: &Studio) -> Option<usize> {
    let mut first = None;
    for (i, t) in model.arrangement.tracks.iter().enumerate() {
        if model.header_selected(&t.id) && !t.regions.is_empty() {
            if !t.state.locked {
                first.get_or_insert(i);
            }
        }
    }
    first
}

impl Action {
    fn status(self, layout: &StudioLayout, model: &Studio, cycle_enabled: bool) -> (bool, bool) {
        if let Self::SnapDivision(division) = self {
            return (
                model.snap == division,
                division == fframes::SnapDivision::Off || model.arrangement.music.is_some(),
            );
        }
        let (control, checked) = match self {
            Self::SnapDivision(_) => unreachable!(),
            Self::RollTracks => return (false, roll_tracks(model).is_some()),
            Self::RollSelection => return (false, roll_selection(model).is_some()),
            Self::Timeline(key, value) => (
                TimingOption(key),
                Some(model.timeline_setting(key).1 != value),
            ),
            Self::Launch(value) => (SectionLaunch, Some(model.launch_quantization == value)),
            Self::Control(Cycle) => (Cycle, Some(cycle_enabled)),
            Self::Control(Ruler) => (Ruler, Some(model.beat_ruler)),
            Self::Control(TimingOption("auto_match")) => (
                TimingOption("auto_match"),
                Some(model.arrangement.timing.auto_match),
            ),
            Self::Control(c) => (c, None),
        };
        let state = layout.text_button_state(control, model);
        let enabled = match control {
            LaneView(view) => model.has_custom_lanes() && model.supports_view(view),
            ProjectAction(MenuAction::Measure("cycle")) => model.cycle_range.is_some(),
            ProjectAction(MenuAction::Measure("section")) => model.selected_section.is_some(),
            ProjectAction(MenuAction::Measure("cancel")) => model.report.show,
            ProjectAction(
                MenuAction::InspectRegion
                | MenuAction::ProcessView("region")
                | MenuAction::MatchRegion(_),
            ) => model.selection.len() == 1,
            ProjectAction(MenuAction::TrackLibraries) => model.active_arrangement_track().is_some(),
            ProjectMedia | ToggleTrackHeaders | AgentPane => !layout.portrait,
            _ => state != TextButtonState::Disabled,
        };
        (checked.unwrap_or(state == TextButtonState::Active), enabled)
    }
}

pub(super) enum Item {
    Plain(MenuItem),
    Check(muda::CheckMenuItem),
}

impl Item {
    fn id(&self) -> &muda::MenuId {
        match self {
            Self::Plain(item) => item.id(),
            Self::Check(item) => item.id(),
        }
    }

    fn sync(&self, checked: bool, enabled: bool) {
        match self {
            Self::Plain(item) => item.set_enabled(enabled),
            Self::Check(item) => {
                item.set_checked(checked);
                item.set_enabled(enabled);
            }
        }
    }
}

pub(super) type Items = Vec<(Action, Item, Option<(bool, bool)>)>;

pub(super) fn append(
    entries: &[Entry],
    mut add: impl FnMut(&dyn muda::IsMenuItem) -> Result<(), muda::Error>,
    items: &mut Items,
) {
    for entry in entries {
        let (action, item) = match *entry {
            Command(label, action) => {
                let item = MenuItem::new(label, true, None);
                add(&item).unwrap();
                (action, Item::Plain(item))
            }
            Check(label, action) => {
                let item = muda::CheckMenuItem::new(label, true, false, None);
                add(&item).unwrap();
                (action, Item::Check(item))
            }
            Entry::Submenu(label, entries) => {
                let submenu = Submenu::new(label, true);
                append_into_submenu(entries, &submenu, items);
                add(&submenu).unwrap();
                continue;
            }
            Separator => {
                add(&Standard::separator()).unwrap();
                continue;
            }
        };
        items.push((action, item, None));
    }
}

// Keep the recursion at one concrete closure type.
fn append_into_submenu(entries: &[Entry], submenu: &Submenu, items: &mut Items) {
    append(entries, |item| submenu.append(item), items);
}

pub(super) fn sync(items: &mut Items, layout: Option<&StudioLayout>, model: &Studio, cycle: bool) {
    for (action, item, previous) in items {
        let status = layout.map_or((false, false), |layout| action.status(layout, model, cycle));
        if *previous != Some(status) {
            item.sync(status.0, status.1);
            *previous = Some(status);
        }
    }
}

pub(super) fn action(items: &mut Items, id: &muda::MenuId) -> Option<Action> {
    let (action, _, previous) = items.iter_mut().find(|(_, item, _)| item.id() == id)?;
    // Native check items toggle even when reselecting the active preview.
    *previous = None;
    Some(*action)
}

impl App<'_, '_> {
    pub(in crate::app) fn show_arrange_menu(&mut self, group: ArrangeGroup) {
        let Some(layout) = self.studio_layout() else {
            return;
        };
        let Some((_, _, bounds)) = layout.toolbar().find(|(c, _, _)| *c == ArrangeMenu(group))
        else {
            return;
        };
        self.show_arrange_popup(group, bounds.left, bounds.bottom);
    }

    pub(in crate::app) fn show_arrange_popup(&mut self, group: ArrangeGroup, x: f32, y: f32) {
        let Some(layout) = self.studio_layout() else {
            return;
        };
        let menu = Menu::new();
        let mut items = Items::new();
        append(entries(group), |item| menu.append(item), &mut items);
        sync(
            &mut items,
            Some(layout),
            &self.config.studio,
            self.cycle_enabled,
        );
        if let (Some(window), Some(native)) = (&self.window, &mut self.native_menu) {
            native.arrange_popup = items;
            NativeMenu::popup_at(
                window,
                &menu,
                Some(muda::dpi::LogicalPosition::new(x, y).into()),
            );
        }
    }

    pub(in crate::app) fn activate_native_arrange_action(&mut self, action: Action) {
        let Some(layout) = self.studio_layout().filter(|_| self.studio_open) else {
            return;
        };
        if !action
            .status(layout, &self.config.studio, self.cycle_enabled)
            .1
        {
            return;
        }
        match action {
            Action::RollSelection => {
                if let Some(i) = roll_selection(&self.config.studio) {
                    self.project_menu_action(MenuAction::RollSelected(i));
                }
            }
            Action::RollTracks => {
                let model = &self.config.studio;
                if let Some(i) = roll_tracks(model) {
                    self.project_menu_action(if model.selected_track_ids().len() > 1 {
                        MenuAction::HeaderDice(i)
                    } else {
                        MenuAction::RollAll(i)
                    });
                }
            }
            Action::SnapDivision(division) => {
                self.region_save_error = self
                    .session_command(crate::session::SessionCommand::SetSnap {
                        division: division.label().into(),
                    })
                    .err();
            }
            Action::Timeline(key, value) => {
                self.project_menu_action(MenuAction::TimelineSetting(key, value))
            }
            Action::Launch(value) => {
                let _ = self.set_launch_quantization(value);
            }
            Action::Control(TimingOption(key)) => {
                let model = &self.config.studio;
                let (_, next) = model.timeline_setting(key);
                self.project_menu_action(MenuAction::TimelineSetting(key, next));
            }
            Action::Control(Ruler) => {
                self.config.studio.beat_ruler = !self.config.studio.beat_ruler;
                self.config.studio.timeline_revision += 1;
            }
            Action::Control(ProjectAction(action)) => self.project_menu_action(action),
            Action::Control(c) => {
                if !self.activate_arrange_control(c) {
                    self.toolbar_action(c);
                }
            }
        }
        self.needs_redraw = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_menu_has_every_grid_division_and_a_separate_playhead_toggle() {
        let entries = entries(ArrangeGroup::Snap);
        let divisions = entries.iter().filter_map(|entry| match entry {
            Check(_, Action::SnapDivision(division)) => Some(*division),
            _ => None,
        });
        assert!(divisions.eq(fframes::SnapDivision::ALL));
        assert!(matches!(
            entries.last(),
            Some(Check("Snap Playhead to Grid", Cmd(SnapPlayhead)))
        ));
    }
}
