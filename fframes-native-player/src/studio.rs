//! Scene navigation and the clip timeline for the native preview. All layout and pointer
//! coordinates here are logical pixels, regardless of the window's backing scale.

use std::ops::Range;
use std::time::{Duration, Instant};

use fframes::{
    AudioData, AudioTimelineSamples, AudioTimelineUnit, MediaProvider, ResolvedRenderingTimeline,
    TimeBase, TimelineIndex, media::PreloadedAudioData,
};
use fframes_skia_renderer::skia_safe::{
    Canvas, Color, Contains, FilterMode, Font, IRect, Image, ImageInfo, Paint, Path, PathBuilder,
    Point, RRect, Rect, RoundOut, SamplingOptions, surfaces,
};

use crate::controls::{
    Control, Controls, ControlsState, TextButtonState, draw_tabular, fade, format_time,
    tabular_width,
};
use crate::musical_controls::{GridEdit, GridField};
pub(crate) use crate::session::ViewportAction;
mod energy;
mod harmony;
mod library_browser;
mod region_display;
mod sample_stage;
pub(crate) use sample_stage::LaneDrag;
pub(crate) use sample_stage::curve as automation_curve;
mod strings_overview;
use region_display::{RegionDisplay, RegionPalette};
mod project_media;
mod project_menu;
pub(crate) mod transport_buttons;
pub(crate) use project_media::ProjectMedia;
mod session_view;
use crate::edit_history::{Direction, EditHistory};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CycleDragMode {
    Create,
    Move,
    In,
    Out,
}

pub(crate) struct CycleDrag {
    pub mode: CycleDragMode,
    pub anchor_seconds: f64,
    pub active: bool,
    pub pending: Option<Range<f64>>,
}

pub(crate) struct RegionMarquee {
    pub origin: Point,
    pub end: Point,
    pub active: bool,
    pub additive: bool,
    pub pressed_region: Option<(usize, usize)>,
}

pub(super) const ROLL_SPINNER_DELAY: Duration = Duration::from_millis(150);

pub(crate) struct Studio {
    pub workspace: Option<crate::projects::Shared>,
    pub file_menu: bool,
    pub roll_menu: Option<usize>,
    pub harmony: harmony::View,
    pub energy: energy::Energy,
    pub report: crate::projects::measurements::Job,
    pub roll_notice: Option<(String, Instant)>,
    pub roll_success: std::collections::BTreeMap<String, Instant>,
    pub roll_in_progress: Option<(Vec<String>, Instant)>,
    pub dice_hover: Option<usize>,
    pub history: EditHistory,
    pub arrangement: fframes::SampleArrangement,
    pub selection: std::collections::BTreeSet<String>,
    pub property_input: Option<(usize, String)>,
    pub choosing_source: bool,
    pub project_media: ProjectMedia,
    pub media_grid: bool,
    pub sample_stage: sample_stage::SampleStage,
    pub media_detail: Option<String>,
    pub media_selection_anchor: Option<String>,
    pub media_highlight: Option<String>,
    pub media_list_scroll: f32,
    pub media_expanded: std::collections::BTreeSet<String>,
    pub media_auto_preview: bool,
    pub media_locate_region: bool,
    pub media_playing_region: Option<String>,
    pub media_playing: Option<String>,
    pub library_web_visible: bool,
    pub inspector_web_geometry: Option<serde_json::Value>,
    pub library_search_focused: bool,
    pub media_scroll: f32,
    available_sources: Vec<String>,
    pub inspector_scroll: f32,
    pub(crate) headers_focused: bool,
    pub(crate) header_sweep: Option<HeaderSweep>,
    pub(crate) mixer_drag: Option<MixerDrag>,
    pub string_owners: std::cell::OnceCell<std::collections::HashMap<String, usize>>,
    packed_lane_tracks: std::cell::OnceCell<Vec<usize>>,
    inspector_rows: std::cell::OnceCell<Vec<crate::region_inspector::Row>>,
    pub gain_input: Option<String>,
    pub marquee: Option<RegionMarquee>,
    pub trim_left: Option<bool>,
    pub duplicate_drag: bool,
    pub drag_seconds: f64,
    pub drag_tracks: isize,
    pub(crate) editable_arrangement: bool,
    pub beat_ruler: bool,
    pub launch_quantization: crate::SectionLaunchQuantization,
    pub pending_launch: Option<PendingSectionLaunch>,
    pub snap: fframes::SnapDivision,
    pub grid_edit: Option<GridEdit>,
    pub cycle_drag: Option<CycleDrag>,
    pub cycle_beats: bool,
    pub cycle_range: Option<Range<f64>>,
    pub index: TimelineIndex,
    pub show_video_scenes: bool,
    pub video_scenes: Vec<fframes::TimelineScene>,
    pub selected_section: Option<String>,
    pub metadata_input: Option<(String, String, String)>,
    pub video_aspect: f32,
    views: Vec<LaneView>,
    pub state: TimelineViewState,
    pub(crate) thumbnails: Vec<Option<Image>>,
    /// When each thumbnail arrived, so it can fade in instead of popping.
    thumbnail_arrivals: Vec<Option<Instant>>,
    pub(crate) timeline_revision: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingSectionLaunch {
    pub section_id: String,
    pub destination: f64,
    /// Monotonic transport clock position in seconds, independent of Cycle wrapping.
    pub deadline: f64,
}

#[derive(Clone)]
pub(crate) struct TimelineViewState {
    selected_packed_lane: Option<usize>,
    pub(crate) selected_track_id: Option<fframes::PreviewTrackId>,
    selected_headers: std::collections::BTreeSet<String>,
    header_anchor: Option<String>,
    pub energy_visible: bool,
    pub energy_height: u16,
    pub energy_selected: bool,
    pub energy_mode: String,
    pub harmonic_visible: bool,
    pub harmonic_height: u16,
    // When the two requested heights conflict, honor the last divider moved.
    preview_resize_priority: bool,
    pub overview_visible: bool,
    pub overview_style: crate::session::OverviewStyle,
    pub mix_visualizer: bool,
    pub mix_levels: [f32; 3],
    pub string_style: bool,
    pub string_levels: Vec<f32>,
    pub follow_playhead: bool,
    /// Track view setting: scale each drawn waveform to its own peak.
    pub track_waveform_display_normalized: bool,
    pub selected_track_height_expanded: bool,
    active_view: usize,
    pub viewport: TimelineViewport,
    pub scroll: StudioScroll,
    pub media_open: bool,
    pub agent_open: bool,
    pub native_arrange_menus: bool,
    pub snap_playhead: bool,
    pub track_headers_open: bool,
    pub inspector_open: bool,
    pub inspector_width: f32,
    pub library_width: Option<f32>,
    pub track_header_width: f32,
    pub preview_height_fraction: Option<f32>,
}

impl TimelineViewState {
    pub(crate) fn resize_preview(&mut self, fraction: f32) {
        self.preview_height_fraction = Some(fraction.clamp(0., 1.));
        self.preview_resize_priority = true;
    }

    pub(crate) fn resize_lower_editor(&mut self, height: u16) {
        self.harmonic_height = height.clamp(96, 640);
        self.preview_resize_priority = false;
    }
}

impl Default for TimelineViewState {
    fn default() -> Self {
        Self {
            selected_packed_lane: None,
            selected_track_id: None,
            selected_headers: Default::default(),
            header_anchor: None,
            media_open: false,
            agent_open: false,
            native_arrange_menus: false,
            snap_playhead: false,
            track_headers_open: true,
            inspector_open: false,
            inspector_width: 232.,
            energy_visible: false,
            energy_height: 106,
            energy_selected: false,
            energy_mode: "loudness".into(),
            harmonic_visible: false,
            harmonic_height: 172,
            preview_resize_priority: false,
            overview_visible: true,
            overview_style: Default::default(),
            mix_visualizer: false,
            mix_levels: [0.; 3],
            string_style: false,
            string_levels: vec![],
            follow_playhead: false,
            track_waveform_display_normalized: false,
            selected_track_height_expanded: false,
            active_view: 0,
            viewport: Default::default(),
            scroll: Default::default(),
            library_width: None,
            track_header_width: 138.,
            preview_height_fraction: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimelineViewMode {
    Regions,
    Tracks,
    Stems,
    PackedLanes,
}

impl TimelineViewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Regions => "regions",
            Self::Tracks => "tracks",
            Self::Stems => "stems",
            Self::PackedLanes => "lanes",
        }
    }
}

struct LaneView {
    kind: TimelineViewMode,
    lanes: Vec<TimelineLane>,
}

struct TimelineLane {
    track_id: Option<fframes::PreviewTrackId>,
    label: String,
    clips: Vec<Clip>,
}

impl TimelineLane {
    fn packed(clips: Vec<Clip>) -> Self {
        Self {
            track_id: None,
            label: String::new(),
            clips,
        }
    }
}

#[derive(Clone)]
struct ClipRegion {
    mix: RegionDisplay,
    faded_shape: Option<Path>,
    id: String,
    seconds: Range<f64>,
}

#[derive(Clone)]
struct Clip {
    region: Option<ClipRegion>,
    name: String,
    frames: Range<usize>,
    waveform: Option<Waveform>,
}

#[derive(serde::Serialize)]
pub(crate) struct StringInfo<'a> {
    pub track_id: &'a str,
    pub track_number: usize,
    pub track_name: &'a str,
    pub region_id: Option<&'a str>,
    pub sample_name: Option<&'a str>,
    pub region_count: usize,
    pub display_sample_name: Option<&'a str>,
}
impl Studio {
    pub(crate) fn string_info(&self, i: usize, seconds: f64) -> Option<StringInfo<'_>> {
        let t = self.arrangement.tracks.get(i)?;
        let mut region_count = 0;
        let mut active: Option<&fframes::SampleRegion> = None;
        let mut previous: Option<&fframes::SampleRegion> = None;
        for r in t.regions.iter().filter(|r| r.start <= seconds) {
            let end = r.start + r.duration;
            let newer = |p: &fframes::SampleRegion| (r.start, &r.id) > (p.start, &p.id);
            if seconds < end {
                region_count += 1;
                if active.is_none_or(newer) {
                    active = Some(r);
                }
            } else if previous.is_none_or(|p| {
                end > p.start + p.duration || (end == p.start + p.duration && newer(p))
            }) {
                previous = Some(r);
            }
        }
        let region = active;
        Some(StringInfo {
            track_id: &t.id,
            track_number: i + 1,
            track_name: &t.name,
            region_id: region.map(|r| r.id.as_str()),
            sample_name: region.map(|r| r.sample.as_str()),
            region_count,
            display_sample_name: active.or(previous).map(|r| r.sample.as_str()),
        })
    }
    pub fn new<'m>(
        time: TimeBase,
        timeline: &ResolvedRenderingTimeline<'_, AudioTimelineSamples>,
        media: Option<&'m dyn MediaProvider<'m>>,
        thumbnail_count: usize,
        video_aspect: f32,
    ) -> Self {
        let index = TimelineIndex::new(
            time.fps,
            timeline.duration_in_frames,
            timeline.scenes.as_ref(),
        );
        let mut clips = Vec::new();
        if let Some(audio) = &timeline.audio_map {
            for track in audio.tracks() {
                clips.push(Clip {
                    region: track.region_id.as_ref().map(|id| ClipRegion {
                        mix: Default::default(),
                        faded_shape: None,
                        id: id.clone(),
                        seconds: track.range.start.to_seconds(&time)
                            ..track.range.end.to_seconds(&time),
                    }),
                    name: track.file.clone(),
                    waveform: match media.and_then(|m| m.resolve_audio(&track.file)) {
                        Some(AudioData::Preloaded(data)) => {
                            let seconds = track.range.end.to_seconds(&time)
                                - track.range.start.to_seconds(&time);
                            Some(waveform(
                                data,
                                f64::from(track.mix.offset),
                                seconds * f64::from(track.mix.rate),
                                track.mix.reverse,
                            ))
                        }
                        _ => None,
                    },
                    frames: track.range.start.to_frames(&time)..track.range.end.to_frames(&time),
                });
            }
        }
        let project_media = ProjectMedia::from_provider(media);
        let available_sources = project_media.keys().cloned().collect();
        Self {
            show_video_scenes: false,
            video_scenes: index.scenes.clone(),
            index,
            video_aspect,
            views: vec![LaneView {
                kind: TimelineViewMode::PackedLanes,

                lanes: pack_clips(clips)
                    .into_iter()
                    .map(TimelineLane::packed)
                    .collect(),
            }],
            editable_arrangement: false,
            beat_ruler: false,
            launch_quantization: Default::default(),
            pending_launch: None,
            snap: Default::default(),
            grid_edit: None,
            selected_section: None,
            metadata_input: None,
            cycle_beats: false,
            cycle_range: None,
            cycle_drag: None,
            state: TimelineViewState::default(),
            thumbnails: vec![None; thumbnail_count],
            thumbnail_arrivals: vec![None; thumbnail_count],
            history: Default::default(),
            arrangement: Default::default(),
            selection: Default::default(),
            property_input: None,
            choosing_source: false,
            workspace: None,
            file_menu: false,
            roll_menu: None,
            harmony: Default::default(),
            energy: Default::default(),
            report: Default::default(),
            roll_notice: None,
            roll_success: Default::default(),
            roll_in_progress: None,
            dice_hover: None,
            project_media,
            media_grid: false,
            sample_stage: Default::default(),
            media_detail: None,
            media_selection_anchor: None,
            media_highlight: None,
            media_list_scroll: 0.,
            media_expanded: Default::default(),
            media_auto_preview: false,
            media_locate_region: false,
            media_playing_region: None,
            media_playing: None,
            library_web_visible: false,
            inspector_web_geometry: None,
            library_search_focused: false,
            media_scroll: 0.,
            available_sources,
            headers_focused: false,
            header_sweep: None,
            mixer_drag: None,
            inspector_scroll: 0.,
            packed_lane_tracks: Default::default(),
            string_owners: Default::default(),
            inspector_rows: Default::default(),
            gain_input: None,
            marquee: None,
            trim_left: None,
            duplicate_drag: false,
            drag_seconds: 0.,
            drag_tracks: 0,
            timeline_revision: 0,
        }
    }

    pub fn with_preview_lanes<'m>(
        mut self,
        stems: Vec<fframes::PreviewStemLane<'_>>,
        lanes: Vec<fframes::PreviewRegionLane<'_>>,
        media: Option<&'m dyn MediaProvider<'m>>,
    ) -> crate::PlayerResult<Self> {
        for (mode, ids) in [
            (
                "Stems",
                stems.iter().map(|lane| &lane.track_id).collect::<Vec<_>>(),
            ),
            ("Regions", lanes.iter().map(|lane| &lane.track_id).collect()),
        ] {
            let mut seen = std::collections::HashSet::new();
            for id in ids {
                if !seen.insert(id) {
                    return Err(crate::PlayerError::PreviewLanes(format!(
                        "duplicate track ID {:?} in {mode}",
                        id.0
                    )));
                }
            }
        }

        let fps = self.index.fps as f64;
        let duration = self.index.duration_in_frames as f64 / fps;
        if !stems.is_empty() {
            let packed = self.lanes();
            let stem_view = LaneView {
                kind: TimelineViewMode::Stems,
                lanes: stems
                    .iter()
                    .map(|s| {
                        let mut clips: Vec<_> = packed
                            .iter()
                            .flat_map(|lane| &lane.clips)
                            .filter(|clip| clip.name == s.file)
                            .cloned()
                            .collect();
                        clips.sort_by_key(|clip| clip.frames.start);
                        TimelineLane {
                            track_id: Some(s.track_id.clone()),
                            label: s.name.to_owned(),
                            clips,
                        }
                    })
                    .collect(),
            };
            self.views.insert(0, stem_view);
        }
        let mut regions = LaneView {
            kind: TimelineViewMode::Regions,
            lanes: Vec::new(),
        };
        for lane in lanes {
            let audio = lane.stem.and_then(|file| media?.resolve_audio(file));
            let clips = lane
                .regions
                .into_iter()
                .filter_map(|range| {
                    if !range.start.is_finite() || !range.end.is_finite() {
                        return None;
                    }
                    let start = range.start.max(0.);
                    let end = range.end.min(duration);
                    if start >= end {
                        return None;
                    }
                    Some(Clip {
                        region: None,
                        name: lane.name.to_owned(),
                        frames: (start * fps).floor() as usize..(end * fps).ceil() as usize,
                        waveform: match audio {
                            Some(AudioData::Preloaded(data)) => {
                                Some(waveform_bins(data, start, end - start, 32, false))
                            }
                            _ => None,
                        },
                    })
                })
                .collect();
            regions.lanes.push(TimelineLane {
                track_id: Some(lane.track_id),
                label: lane.name.to_owned(),
                clips,
            });
        }
        if !regions.lanes.is_empty() {
            self.views.insert(0, regions);
        }
        self.state.preview_height_fraction = self.has_custom_lanes().then_some(0.35);
        Ok(self)
    }

    pub fn with_arrangement(
        mut self,
        arrangement: Option<&fframes::SampleArrangement>,
    ) -> crate::PlayerResult<Self> {
        let Some(arrangement) = arrangement else {
            return Ok(self);
        };
        arrangement
            .validate()
            .map_err(crate::PlayerError::PreviewLanes)?;
        let packed = self
            .views
            .iter()
            .find(|v| v.kind == TimelineViewMode::PackedLanes)
            .unwrap();
        let by_id: std::collections::HashMap<_, _> = packed
            .lanes
            .iter()
            .flat_map(|lane| &lane.clips)
            .filter_map(|clip| Some((clip.region.as_ref()?.id.as_str(), clip)))
            .collect();
        let mut lanes = Vec::new();
        for lane in &arrangement.tracks {
            let mut clips = Vec::new();
            for region in &lane.regions {
                let clip = by_id.get(region.id.as_str()).ok_or_else(|| {
                    crate::PlayerError::PreviewLanes(format!(
                        "region {} lies outside the audio timeline",
                        region.id
                    ))
                })?;
                let mut clip = (*clip).clone();
                clip.frames = self.region_frames(region.start, region.duration);
                if let Some(placement) = &mut clip.region {
                    placement.mix = RegionDisplay::new(&region.mix, region.duration);
                    placement.faded_shape = placement.mix.shaped(clip.waveform.as_ref());
                    placement.seconds = region.start..region.start + region.duration;
                }
                clips.push(clip);
            }
            lanes.push(TimelineLane {
                track_id: Some(lane.id.as_str().into()),
                label: lane.name.clone(),
                clips,
            });
        }
        if let Some(view) = self
            .views
            .iter_mut()
            .find(|v| v.kind == TimelineViewMode::Regions)
        {
            for lane in lanes {
                if let Some(old) = view.lanes.iter_mut().find(|l| l.track_id == lane.track_id) {
                    *old = lane;
                } else {
                    view.lanes.push(lane);
                }
            }
        } else {
            self.views.insert(
                0,
                LaneView {
                    kind: TimelineViewMode::Regions,
                    lanes,
                },
            );
        }
        if !arrangement.tracks.is_empty() {
            // Tracks and Regions share placements and cached waveform paths.
            self.views.insert(
                1,
                LaneView {
                    kind: TimelineViewMode::Tracks,
                    lanes: Vec::new(),
                },
            );
        }
        self.state.preview_height_fraction.get_or_insert(0.35);
        self.state.selected_track_id = arrangement.tracks.first().map(|t| t.id.as_str().into());
        self.state.inspector_open = !arrangement.tracks.is_empty();
        if self.state.inspector_open {
            self.state.track_header_width = 218.;
        }
        self.editable_arrangement = true;
        self.state.media_open = true;
        self.beat_ruler = arrangement.music.is_some();
        if arrangement
            .sections
            .last()
            .is_some_and(|s| s.start >= self.duration_seconds())
        {
            return Err(crate::PlayerError::PreviewLanes(
                "Section outside song".into(),
            ));
        }
        self.string_owners.take();
        self.harmony.reset();
        self.arrangement = arrangement.clone();
        self.refresh_metadata();
        Ok(self)
    }

    pub fn refresh_metadata(&mut self) {
        self.project_media.invalidate();
        let sections = &self.arrangement.sections;
        if self.show_video_scenes || sections.is_empty() {
            self.index.scenes.clone_from(&self.video_scenes);
        } else {
            let fps = self.index.fps as f64;
            self.index.scenes = sections
                .iter()
                .enumerate()
                .map(|(i, s)| fframes::TimelineScene {
                    index: i,
                    name: s.name.clone(),
                    full_name: s.id.clone(),
                    frames: (s.start * fps).floor() as usize
                        ..sections
                            .get(i + 1)
                            .map_or(self.index.duration_in_frames, |next| {
                                (next.start * fps).ceil() as usize
                            }),
                })
                .collect();
        }
        for lane in self.views.iter_mut().flat_map(|view| &mut view.lanes) {
            if let Some(id) = &lane.track_id
                && let Some(track) = self.arrangement.tracks.iter().find(|t| t.id == id.0)
            {
                lane.label.clone_from(&track.name);
            }
        }
    }

    pub(crate) fn with_musical_preferences(
        mut self,
        value: crate::SectionLaunchQuantization,
        snap: fframes::SnapDivision,
    ) -> Self {
        if self.arrangement.music.is_some() {
            self.launch_quantization = value;
            self.snap = snap;
        }
        self
    }

    pub fn section_bounds(&self, i: usize) -> Range<f64> {
        self.arrangement.sections[i].start
            ..self
                .arrangement
                .sections
                .get(i + 1)
                .map_or(self.duration_seconds(), |s| s.start)
    }

    pub fn selected_region_cycle(&self) -> Option<Range<f64>> {
        let duration = self.duration_seconds();
        self.arrangement
            .tracks
            .iter()
            .flat_map(|track| &track.regions)
            .filter(|region| self.selection.contains(&region.id))
            .map(|region| region.start..region.start + region.duration)
            .map(|range| range.start..range.end.min(duration))
            .filter(|range| !range.is_empty())
            .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
    }

    pub fn duration_seconds(&self) -> f64 {
        self.index.duration_in_frames as f64 / self.index.fps as f64
    }

    pub fn snap_time(&self, seconds: f64, division: fframes::SnapDivision) -> f64 {
        self.arrangement
            .music
            .map_or(seconds, |grid| grid.snap(seconds, division))
    }

    pub fn edge_time(&self, row: usize, col: usize, left: bool) -> Option<f64> {
        let times = &self
            .lanes()
            .get(row)?
            .clips
            .get(col)?
            .region
            .as_ref()?
            .seconds;
        Some(if left { times.start } else { times.end })
    }
    pub fn drag_delta(
        &self,
        row: usize,
        col: usize,
        delta: f64,
        division: fframes::SnapDivision,
    ) -> f64 {
        if delta == 0. || self.snap == fframes::SnapDivision::Off {
            return delta;
        }
        let Some(anchor) = self.lanes()[row].clips[col].region.as_ref() else {
            return delta;
        };
        self.snap_time(anchor.seconds.start + delta, division) - anchor.seconds.start
    }

    pub fn edited_cycle(
        &self,
        mode: CycleDragMode,
        anchor: f64,
        target: f64,
        division: fframes::SnapDivision,
    ) -> Option<Range<f64>> {
        let duration = self.duration_seconds();
        let snap = |t: f64| {
            self.snap_time(t.clamp(0., duration), division)
                .clamp(0., duration)
        };
        let target = snap(target);
        let range = match mode {
            CycleDragMode::Create => {
                let start = snap(anchor);
                start.min(target)..start.max(target)
            }
            CycleDragMode::Move => {
                let old = self.cycle_range.as_ref()?;
                let length = old.end - old.start;
                let start = target.min((duration - length).max(0.));
                start..start + length
            }
            CycleDragMode::In => target..self.cycle_range.as_ref()?.end,
            CycleDragMode::Out => self.cycle_range.as_ref()?.start..target,
        };
        (range.start < range.end).then_some(range)
    }

    fn region_frames(&self, start: f64, duration: f64) -> Range<usize> {
        let fps = self.index.fps as f64;
        (start * fps).floor() as usize..((start + duration) * fps).ceil() as usize
    }

    pub fn set_choosing_source(&mut self, open: bool) {
        self.choosing_source = open;
        self.inspector_rows.take();
        self.timeline_revision += 1;
    }

    pub fn timeline_setting(&self, k: &str) -> (&'static str, &'static str) {
        let t = &self.arrangement.timing;
        match k {
            "auto_match" => {
                if t.auto_match {
                    ("Match loops: On", "off")
                } else {
                    ("Match loops: Off", "on")
                }
            }
            "end_anchor" => {
                if t.end_beats {
                    ("End: Beats", "time")
                } else {
                    ("End: Time", "beats")
                }
            }
            "section_anchor" => {
                if self
                    .selected_section
                    .as_ref()
                    .and_then(|id| t.section_beats.get(id))
                    .copied()
                    .unwrap_or(t.beats)
                {
                    ("Section: Beats", "time")
                } else {
                    ("Section: Time", "beats")
                }
            }
            _ => {
                if t.beats {
                    ("New: Beats", "time")
                } else {
                    ("New: Time", "beats")
                }
            }
        }
    }
    pub fn property_rows(&self) -> &[crate::region_inspector::Row] {
        self.inspector_rows.get_or_init(|| {
            let selected = self
                .arrangement
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .filter(|r| self.selection.contains(&r.id))
                .collect::<Vec<_>>();
            crate::region_inspector::rows_grid(
                &selected,
                &self.available_sources,
                self.choosing_source,
                self.arrangement.music,
            )
        })
    }

    pub fn select_region(&mut self, row: usize, col: usize, toggle: bool) {
        self.headers_focused = false;
        let Some(id) = self.lanes()[row].clips[col]
            .region
            .as_ref()
            .map(|r| r.id.clone())
        else {
            return;
        };
        if self.sample_stage.open {
            self.sample_stage.show(None);
        }
        self.media_selection_anchor = None;
        if toggle {
            if !self.selection.remove(&id) {
                self.selection.insert(id);
            }
        } else if !self.selection.contains(&id) {
            self.selection.clear();
            self.selection.insert(id);
        }
        self.inspector_rows.take();
        self.inspector_scroll = 0.;
        self.select_track(row);
        self.harmony.reset();
        self.timeline_revision += 1;
    }

    pub fn set_region_selection(&mut self, ids: std::collections::BTreeSet<String>) {
        self.headers_focused = false;
        self.media_selection_anchor = None;
        if self.sample_stage.open {
            self.sample_stage.show(None);
        }
        if self.selection != ids {
            self.inspector_rows.take();
            self.inspector_scroll = 0.;
            self.selection = ids;
            self.harmony.reset();
            self.timeline_revision += 1;
        }
    }

    pub fn preview_move(&mut self, delta: f64) {
        self.drag_seconds = delta;
        self.drag_tracks = 0;
        self.timeline_revision += 1;
    }

    pub fn install_edit<'m>(
        &mut self,
        project: fframes::SampleArrangement,
        media: Option<&'m dyn MediaProvider<'m>>,
    ) {
        let old: std::collections::HashMap<_, _> = self
            .arrangement
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .map(|r| (&r.id, r))
            .collect();
        let frames: std::collections::HashMap<_, _> = project
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .map(|r| {
                (
                    &r.id,
                    (
                        r,
                        old.get(&r.id).is_some_and(|prev| {
                            prev.duration != r.duration
                                || prev.sample != r.sample
                                || prev.mix.reverse != r.mix.reverse
                                || prev.mix.rate != r.mix.rate
                                || prev.mix.offset != r.mix.offset
                        }),
                        self.region_frames(r.start, r.duration),
                        r.start..r.start + r.duration,
                    ),
                )
            })
            .collect();
        let mut waveforms = std::collections::HashMap::new();
        for view in &mut self.views {
            for clip in view.lanes.iter_mut().flat_map(|l| &mut l.clips) {
                if let Some(region) = &mut clip.region
                    && let Some((r, source_changed, range, seconds)) = frames.get(&region.id)
                {
                    if *source_changed {
                        clip.name = r.sample.clone();
                        let key = (
                            &r.sample,
                            r.mix.offset.to_bits(),
                            r.duration.to_bits(),
                            r.mix.rate.to_bits(),
                            r.mix.reverse,
                        );
                        clip.waveform = waveforms
                            .entry(key)
                            .or_insert_with(|| {
                                match media.and_then(|m| m.resolve_audio(&r.sample)) {
                                    Some(AudioData::Preloaded(data)) => Some(waveform(
                                        data,
                                        r.mix.offset.into(),
                                        r.duration * f64::from(r.mix.rate),
                                        r.mix.reverse,
                                    )),
                                    _ => None,
                                }
                            })
                            .clone();
                    }
                    clip.frames = range.clone();
                    let mix = RegionDisplay::new(&r.mix, r.duration);
                    if *source_changed || region.mix != mix {
                        region.faded_shape = mix.shaped(clip.waveform.as_ref());
                        region.mix = mix;
                    }
                    region.seconds = seconds.clone();
                }
            }
            if view.kind == TimelineViewMode::Regions {
                // Reuse prepared waveform paths while moving clips between instrument lanes.
                let mut by_id = std::collections::HashMap::new();
                for lane in &mut view.lanes {
                    if project
                        .tracks
                        .iter()
                        .any(|t| lane.track_id.as_ref().is_some_and(|id| id.0 == t.id))
                    {
                        for clip in lane.clips.drain(..) {
                            if let Some(region) = &clip.region {
                                by_id.insert(region.id.clone(), clip);
                            }
                        }
                    }
                }
                for lane in &mut view.lanes {
                    if let Some(track) = project
                        .tracks
                        .iter()
                        .find(|t| lane.track_id.as_ref().is_some_and(|id| id.0 == t.id))
                    {
                        lane.clips
                            .extend(track.regions.iter().filter_map(|r| by_id.remove(&r.id)));
                    }
                }
            }
            if view.kind == TimelineViewMode::PackedLanes {
                let clips = view.lanes.drain(..).flat_map(|l| l.clips).collect();
                view.lanes = pack_clips(clips)
                    .into_iter()
                    .map(TimelineLane::packed)
                    .collect();
                self.state.selected_packed_lane = self
                    .state
                    .selected_packed_lane
                    .filter(|&row| row < view.lanes.len());
            }
        }
        self.inspector_rows.take();
        self.packed_lane_tracks.take();
        self.project_media.invalidate();
        self.string_owners.take();
        self.harmony.reset();
        self.invalidate_energy();
        self.arrangement = project;
        self.preview_move(0.);
    }

    fn view(&self) -> &LaneView {
        &self.views[self.state.active_view]
    }

    fn lanes(&self) -> &[TimelineLane] {
        if self.view().kind == TimelineViewMode::Tracks {
            return &self
                .views
                .iter()
                .find(|v| v.kind == TimelineViewMode::Regions)
                .expect("tracks share region lanes")
                .lanes;
        }
        &self.view().lanes
    }

    fn numbered_track(&self, id: &str) -> Option<(usize, &fframes::SampleLane)> {
        self.arrangement
            .tracks
            .iter()
            .enumerate()
            .find(|(_, t)| t.id == id)
    }
    pub(crate) fn active_track_index(&self) -> Option<usize> {
        let id = self.state.selected_track_id.as_ref()?;
        self.arrangement.tracks.iter().position(|t| t.id == id.0)
    }
    pub(crate) fn displayed_string_index(&self, hover: Option<usize>) -> Option<usize> {
        if !self.state.mix_visualizer || !self.state.string_style || self.file_menu {
            return None;
        }
        hover
            .filter(|i| *i < self.arrangement.tracks.len())
            .or_else(|| self.active_track_index())
    }
    pub(crate) fn active_arrangement_track(&self) -> Option<&fframes::SampleLane> {
        let id = self.state.selected_track_id.as_ref()?;
        self.arrangement.tracks.iter().find(|t| t.id == id.0)
    }

    fn selected_packed_lane(&self) -> Option<(usize, &TimelineLane)> {
        if self.view().kind != TimelineViewMode::PackedLanes {
            return None;
        }
        let row = self.state.selected_packed_lane?;
        Some((row, self.lanes().get(row)?))
    }

    /// Arrangement-order indices of tracks that own a region on the selected packed lane.
    fn packed_lane_tracks(&self) -> &[usize] {
        self.packed_lane_tracks.get_or_init(|| {
            let Some((_, lane)) = self.selected_packed_lane() else {
                return Vec::new();
            };
            let regions: std::collections::HashSet<_> = lane
                .clips
                .iter()
                .filter_map(|clip| clip.region.as_ref().map(|region| region.id.as_str()))
                .collect();
            self.arrangement
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, track)| {
                    track
                        .regions
                        .iter()
                        .any(|region| regions.contains(region.id.as_str()))
                })
                .map(|(index, _)| index)
                .collect()
        })
    }

    pub fn row_for_track(&self, id: &str) -> Option<usize> {
        self.lanes()
            .iter()
            .position(|l| l.track_id.as_ref().is_some_and(|t| t.0 == id))
    }

    pub fn history_available(&self, d: Direction) -> bool {
        self.workspace.as_ref().map_or_else(
            || self.history.available(d),
            |w| {
                let h = w.lock().unwrap().history();
                if matches!(d, Direction::Redo) {
                    h.1
                } else {
                    h.0
                }
            },
        )
    }
    pub fn selected_row(&self) -> Option<usize> {
        if self.view().kind == TimelineViewMode::PackedLanes {
            return self.selected_packed_lane().map(|(row, _)| row);
        }
        let id = self.state.selected_track_id.as_ref()?;
        self.lanes()
            .iter()
            .position(|lane| lane.track_id.as_ref() == Some(id))
    }

    pub(crate) fn select_header_regions(&mut self, row: usize, cycle_enabled: bool) -> bool {
        if self.view_mode() == crate::studio::TimelineViewMode::PackedLanes {
            return false;
        }
        let Some(track) = self
            .lanes()
            .get(row)
            .and_then(|lane| lane.track_id.as_ref())
            .and_then(|id| self.arrangement.tracks.iter().find(|t| t.id == id.0))
        else {
            return false;
        };
        let cycle = self.cycle_range.as_ref().filter(|_| cycle_enabled);
        let ids = track
            .regions
            .iter()
            .filter(|r| {
                cycle.is_none_or(|range| r.start < range.end && r.start + r.duration > range.start)
            })
            .map(|r| r.id.clone())
            .collect();
        self.selected_section = None;
        self.set_region_selection(ids);
        true
    }
    pub fn select_track(&mut self, row: usize) {
        self.headers_focused = false;
        if self.view().kind == TimelineViewMode::PackedLanes {
            if row < self.lanes().len() && self.state.selected_packed_lane != Some(row) {
                self.packed_lane_tracks.take();
                self.inspector_scroll = 0.;
                self.state.selected_packed_lane = Some(row);
            }
            return;
        }
        if let Some(id) = self
            .lanes()
            .get(row)
            .and_then(|lane| lane.track_id.as_ref())
        {
            self.state.selected_track_id = Some(id.clone());
            if !self.state.selected_headers.is_empty() {
                self.state.selected_headers.clear();
                self.timeline_revision += 1;
            }
            self.state.header_anchor = None;
        }
    }

    pub(crate) fn header_selected(&self, id: &str) -> bool {
        self.state
            .selected_track_id
            .as_ref()
            .is_some_and(|t| t.0 == id)
            || self.state.selected_headers.contains(id)
    }
    pub(crate) fn selected_track_ids(&self) -> std::collections::BTreeSet<String> {
        self.arrangement
            .tracks
            .iter()
            .filter(|t| self.header_selected(&t.id))
            .map(|t| t.id.clone())
            .collect()
    }
    pub(crate) fn set_headers(&mut self, ids: &[String]) -> Result<(), String> {
        let group = ids.iter().cloned().collect();
        crate::edit_history::ArrangementEdit::validate_tracks(&self.arrangement, &group)?;
        self.state.selected_track_id = Some(fframes::PreviewTrackId(ids[0].clone()));
        self.headers_focused = true;
        self.state.header_anchor = Some(ids[0].clone());
        self.state.selected_headers = group;
        self.selected_section = None;
        self.timeline_revision += 1;
        Ok(())
    }
    pub(crate) fn extend_headers(&mut self, row: usize, range: bool, add: bool) {
        let Some(id) = self
            .lanes()
            .get(row)
            .and_then(|l| l.track_id.as_ref())
            .map(|t| t.0.clone())
        else {
            return;
        };
        let mut ids = self.selected_track_ids();
        let anchor = self
            .state
            .header_anchor
            .clone()
            .or_else(|| self.state.selected_track_id.as_ref().map(|t| t.0.clone()))
            .unwrap_or_else(|| id.clone());
        let mut active = id.clone();
        if range {
            let start = self.row_for_track(&anchor).unwrap_or(row);
            if !add {
                ids.clear();
            }
            ids.extend(
                self.lanes()[start.min(row)..=start.max(row)]
                    .iter()
                    .filter_map(|l| l.track_id.as_ref().map(|t| t.0.clone())),
            );
            self.state.header_anchor = Some(anchor);
        } else {
            if !ids.insert(id.clone()) {
                ids.remove(&id);
                if let Some(t) = self
                    .active_arrangement_track()
                    .filter(|t| ids.contains(&t.id))
                    .or_else(|| self.arrangement.tracks.iter().find(|t| ids.contains(&t.id)))
                {
                    active = t.id.clone();
                }
            }
            self.state.header_anchor = Some(active.clone());
        }
        self.state.selected_track_id = (!ids.is_empty()).then_some(fframes::PreviewTrackId(active));
        self.headers_focused = true;
        self.state.selected_headers = ids;
        self.timeline_revision += 1;
    }
    pub(crate) fn all_flagged(&self, button: crate::controls::TrackButton) -> bool {
        self.arrangement
            .tracks
            .iter()
            .filter(|t| self.header_selected(&t.id))
            .all(|t| button.enabled(t.state))
    }

    pub fn selected_lane_summary(&self) -> Option<serde_json::Value> {
        let (row, lane) = self.selected_packed_lane()?;
        Some(
            serde_json::json!({"row":row+1,"clip_count":lane.clips.len(),
            "track_ids":self.packed_lane_tracks().iter().map(|&i|&self.arrangement.tracks[i].id).collect::<Vec<_>>() }),
        )
    }

    pub fn view_mode(&self) -> TimelineViewMode {
        self.view().kind
    }

    pub fn select_lane_view(&mut self, kind: TimelineViewMode) {
        self.headers_focused = false;
        if let Some(index) = self.views.iter().position(|view| view.kind == kind) {
            self.inspector_scroll = 0.;
            self.state.active_view = index;
        }
    }

    pub fn cycle_lane_view(&mut self) {
        self.headers_focused = false;
        self.inspector_scroll = 0.;
        self.state.active_view = (self.state.active_view + 1) % self.views.len();
    }

    pub fn overview_frame_sizes(&self) -> Vec<Option<(i32, i32)>> {
        self.thumbnails
            .iter()
            .map(|i| i.as_ref().map(|i| (i.width(), i.height())))
            .collect()
    }

    pub fn set_thumbnail(&mut self, slot: usize, image: Image, now: Instant) {
        if self.thumbnails[slot].replace(image).is_none() {
            self.thumbnail_arrivals[slot] = Some(now);
        }
        self.timeline_revision += 1;
    }

    /// Whether a thumbnail that arrived less than `fade` ago is still fading in.
    pub fn is_fading_in(&self, now: Instant, fade: Duration) -> bool {
        !fade.is_zero()
            && self
                .thumbnail_arrivals
                .iter()
                .flatten()
                .any(|arrival| now.saturating_duration_since(*arrival) < fade)
    }

    /// How far each thumbnail has faded in at `now`, `1.0` once it is fully there.
    fn thumbnail_presence(&self, state: &ControlsState) -> impl Iterator<Item = (usize, f32)> {
        let motion = &state.motion;
        self.thumbnail_arrivals
            .iter()
            .enumerate()
            .filter_map(move |(slot, arrival)| {
                let arrival = (*arrival)?;
                let elapsed = motion.now.saturating_duration_since(arrival);
                if motion.thumbnail_fade.is_zero() || elapsed >= motion.thumbnail_fade {
                    return None;
                }
                Some((
                    slot,
                    elapsed.as_secs_f32() / motion.thumbnail_fade.as_secs_f32(),
                ))
            })
    }

    pub fn adjacent_scene(&self, seconds: f64, next: bool) -> Option<f64> {
        let starts = self
            .video_scenes
            .iter()
            .filter(|s| s.frames.start < self.index.duration_in_frames)
            .map(|s| s.frames.start as f64 / self.index.fps as f64);
        if next {
            starts.filter(|&t| t > seconds).min_by(f64::total_cmp)
        } else {
            starts.filter(|&t| t < seconds).max_by(f64::total_cmp)
        }
    }

    pub(crate) fn supports_view(&self, v: TimelineViewMode) -> bool {
        self.views.iter().any(|e| e.kind == v)
    }
    pub fn has_custom_lanes(&self) -> bool {
        self.views.len() > 1
    }

    pub fn audio_rows(&self) -> usize {
        self.lanes().len()
    }
}

/// Rasterize only the small overview image on the frame worker that owns the decoder.
pub(crate) fn thumbnail(
    tree: &fframes::usvgr::Tree,
    bg: fframes::Color,
    tier: u8,
) -> Option<Image> {
    let video = tree.size();
    let scale = ((96. / video.width()).min(54. / video.height()) * f32::from(tier)).min(1.);
    let size = (
        (video.width() * scale).ceil() as i32,
        (video.height() * scale).ceil() as i32,
    );
    let mut surface = surfaces::raster_n32_premul(size)?;
    let canvas = surface.canvas();
    canvas.clear(Color::from_argb(bg.a, bg.r, bg.g, bg.b));
    canvas.scale((scale, scale));
    fframes_skia_renderer::render::render_tree(
        tree,
        canvas,
        &mut fframes_skia_renderer::render::RenderCache::new(),
    );
    Some(surface.image_snapshot())
}

#[derive(Clone)]
struct Waveform {
    relative_peaks: std::sync::Arc<[f32]>,
    // Peak-relative envelope above a zero baseline, shared by both display modes.
    shape: Path,
    peak: f32,
}

impl Waveform {
    fn draw(&self, canvas: &Canvas, track_waveform_display_normalized: bool) {
        if self.peak == 0. {
            return;
        }
        canvas.translate((0., 1.));
        if !track_waveform_display_normalized {
            canvas.scale((1., self.peak));
        }
        canvas.draw_path(&self.shape, &Ink::paint(Color::from_rgb(86, 86, 86)));
    }
}

// A source envelope in unit coordinates, computed once per clip. Include both channels
// and keep silence past EOF when a cue extends beyond the source.
fn waveform(data: &PreloadedAudioData<'_>, offset: f64, seconds: f64, reverse: bool) -> Waveform {
    waveform_bins(data, offset, seconds, 512, reverse)
}

fn waveform_bins(
    data: &PreloadedAudioData<'_>,
    offset: f64,
    seconds: f64,
    bins: usize,
    reverse: bool,
) -> Waveform {
    let rate = f64::from(data.sample_rate);
    let (left, right) = data.channels();
    let mut peaks = Vec::with_capacity(bins);
    let mut maximum = 0_f32;
    let sample = |i: usize| ((offset + seconds * i as f64 / bins as f64) * rate) as usize;
    for i in 0..bins {
        let start = sample(i).min(left.len());
        let end = sample(i + 1).min(left.len());
        // Bound startup work even for a multi-hour file.
        let step = end.saturating_sub(start).div_ceil(64).max(1);
        let peak = (start..end)
            .step_by(step)
            .map(|j| left[j].abs().max(right.get(j).copied().unwrap_or(0.).abs()))
            .fold(0., f32::max)
            .min(1.);
        peaks.push(peak);
        maximum = maximum.max(peak);
    }
    if reverse {
        peaks.reverse();
    }
    let mut path = PathBuilder::new();
    path.move_to((0., 0.));
    if maximum > 0. {
        for (i, peak) in peaks.iter_mut().enumerate() {
            *peak /= maximum;
            path.line_to(((i as f32 + 0.5) / bins as f32, -*peak));
        }
    }
    path.line_to((1., 0.)).close();
    Waveform {
        relative_peaks: peaks.into(),
        shape: path.detach(),
        peak: maximum,
    }
}

// Put simultaneous sounds on separate rows while letting disjoint clips share a row.
fn pack_clips(mut clips: Vec<Clip>) -> Vec<Vec<Clip>> {
    clips.sort_by_key(|clip| clip.frames.start);
    let mut lanes: Vec<Vec<Clip>> = Vec::new();
    for clip in clips {
        if let Some(lane) = lanes.iter_mut().find(|lane| {
            lane.last()
                .is_some_and(|last| last.frames.end <= clip.frames.start)
        }) {
            lane.push(clip);
        } else {
            lanes.push(vec![clip]);
        }
    }
    lanes
}

const SURFACE: Color = Color::from_rgb(23, 23, 23);
const CANVAS: Color = Color::from_rgb(14, 14, 14);
const LINE: Color = Color::from_rgb(58, 58, 58);
const TEXT: Color = Color::from_rgb(249, 249, 249);
const QUIET: Color = Color::from_rgb(174, 174, 174);
const ORANGE: Color = Color::from_rgb(251, 106, 34);
// Theme.scenes in the legacy web studio. Orange remains reserved for the playhead.
const SCENE_COLORS: [Color; 6] = [
    Color::from_rgb(2, 133, 255),
    Color::from_rgb(4, 184, 76),
    Color::from_rgb(146, 79, 247),
    Color::from_rgb(255, 102, 173),
    Color::from_rgb(255, 195, 0),
    Color::from_rgb(250, 66, 62),
];
const AUDIO: Color = Color::from_rgb(45, 45, 45);
type ToolbarItem = (Control, &'static str, f32);

const ARRANGE_TOOLBAR_PADDING: f32 = 8.;
const NATIVE_TOOLBAR: &[ToolbarItem] = &[
    (
        Control::ArrangeMenu(crate::controls::ArrangeGroup::Edit),
        "Edit ▾",
        53.,
    ),
    (
        Control::ArrangeMenu(crate::controls::ArrangeGroup::Cycle),
        "Cycle ▾",
        60.,
    ),
    (
        Control::ArrangeMenu(crate::controls::ArrangeGroup::Track),
        "Track ▾",
        60.,
    ),
    (
        Control::ArrangeMenu(crate::controls::ArrangeGroup::Region),
        "Region ▾",
        70.,
    ),
    (
        Control::ArrangeMenu(crate::controls::ArrangeGroup::View),
        "View ▾",
        57.,
    ),
    (
        Control::ArrangeMenu(crate::controls::ArrangeGroup::Analyze),
        "Analyze ▾",
        76.,
    ),
    (Control::Ruler, "Ruler", 132.),
    (
        Control::ArrangeMenu(crate::controls::ArrangeGroup::Snap),
        "Snap ▾",
        145.,
    ),
];

fn toolbar_buttons(
    width: f32,
    top: f32,
    native: bool,
) -> impl Iterator<Item = (Control, &'static str, Rect)> {
    #[cfg(all(feature = "audio", not(any(target_os = "macos", windows))))]
    use crate::projects::{MenuAction::Preview, PreviewMode};
    use ViewportAction::*;
    const INLINE: &[ToolbarItem] = &[
        (Control::History(Direction::Undo), "Undo", 50.),
        (Control::History(Direction::Redo), "Redo", 50.),
        (Control::CopyCycleRange, "Copy Cycle Range", 112.),
        (Control::PasteAtPlayhead, "Paste at Playhead", 118.),
        (
            Control::SelectRegionsInCycle,
            "Select Regions in Cycle",
            156.,
        ),
        (Control::SelectAllRegions, "Select All Regions", 127.),
        (Control::CopySelectedRegions, "Copy Selected Regions", 150.),
        (
            Control::DuplicateSelectedRegions,
            "Duplicate Selected Regions",
            176.,
        ),
        (
            Control::DeleteSelectedRegions,
            "Delete Selected Regions",
            164.,
        ),
        (Control::Zoom(NarrowerRegions), "Time −", 60.),
        (Control::Zoom(WiderRegions), "Time +", 60.),
        (Control::Zoom(ShorterRows), "Rows −", 60.),
        (Control::Zoom(TallerRows), "Rows +", 60.),
        (Control::Zoom(PanEarlier), "Pan ‹", 54.),
        (Control::Zoom(PanLater), "Pan ›", 54.),
        (Control::Zoom(Reset), "Reset", 54.),
        #[cfg(all(feature = "audio", not(any(target_os = "macos", windows))))]
        (
            Control::ProjectAction(Preview(PreviewMode::Picture)),
            "Picture",
            65.,
        ),
        #[cfg(all(feature = "audio", not(any(target_os = "macos", windows))))]
        (
            Control::ProjectAction(Preview(PreviewMode::Strings)),
            "Strings",
            65.,
        ),
        #[cfg(all(feature = "audio", not(any(target_os = "macos", windows))))]
        (
            Control::ProjectAction(Preview(PreviewMode::Rings)),
            "Rings",
            55.,
        ),
        #[cfg(not(any(target_os = "macos", windows)))]
        (Control::ToggleArrangeOverview, "Show Overview", 108.),
        #[cfg(not(any(target_os = "macos", windows)))]
        (Control::ToggleEnergy, "Energy Map", 110.),
        #[cfg(not(any(target_os = "macos", windows)))]
        (Control::ToggleHarmony, "Show Harmonic Analysis", 168.),
        #[cfg(not(any(target_os = "macos", windows)))]
        (
            Control::ArrangeOverviewStyle(crate::session::OverviewStyle::VideoFrames),
            "Overview Style: Video Frames",
            185.,
        ),
        #[cfg(not(any(target_os = "macos", windows)))]
        (
            Control::ArrangeOverviewStyle(crate::session::OverviewStyle::Strings),
            "Overview Style: Strings",
            150.,
        ),
        (Control::FollowPlayhead, "Follow", 56.),
        (Control::ToggleSelectedTrackHeight, "Expand", 60.),
        (
            Control::ToggleTrackWaveformDisplayNormalization,
            "Normalize",
            78.,
        ),
        (
            Control::SetCycleToSelectedRegions,
            "Set Cycle to Selection",
            142.,
        ),
        (Control::GoToCycleStart, "Go to Cycle Start", 116.),
        (Control::PlayFromCycleStart, "Play from Cycle Start", 142.),
        (Control::Ruler, "Ruler", 128.),
        (Control::Snap, "Snap", 112.),
        (Control::SnapPlayhead, "Snap Playhead to Grid", 143.),
        (Control::TimingOption("default_anchor"), "New", 90.),
        (Control::TimingOption("auto_match"), "Match loops", 116.),
        (Control::TimingOption("end_anchor"), "End", 84.),
        (Control::TimingOption("section_anchor"), "Section", 106.),
        (Control::SectionLaunch, "Section Launch", 164.),
        (Control::TrimEdge(true), "Trim Start…", 88.),
        (Control::TrimEdge(false), "Trim End…", 82.),
        (Control::MoveTrack, "Move Track…", 95.),
        (
            Control::ProjectAction(crate::projects::MenuAction::Measure("song")),
            "Analyze Mix…",
            98.,
        ),
        (
            Control::ProjectAction(crate::projects::MenuAction::Measure("region")),
            "Rhythm Grid…",
            104.,
        ),
        (
            Control::SelectedTrackFlag(crate::controls::TrackButton::Mute),
            "Mute Selected Tracks",
            145.,
        ),
        (
            Control::SelectedTrackFlag(crate::controls::TrackButton::Solo),
            "Solo Selected Tracks",
            145.,
        ),
        (
            Control::SelectedTrackFlag(crate::controls::TrackButton::Lock),
            "Lock Selected Tracks",
            145.,
        ),
        (
            Control::DeleteSelectedTracks,
            "Delete Selected Tracks",
            161.,
        ),
        (
            Control::MoveSelectedTracks(crate::session::TrackDirection::Up),
            "Move Selected Tracks Up",
            169.,
        ),
        (
            Control::MoveSelectedTracks(crate::session::TrackDirection::Down),
            "Move Selected Tracks Down",
            190.,
        ),
    ];
    let items = if native { NATIVE_TOOLBAR } else { INLINE };
    let row_height = if width < 600. { 24. } else { 28. };
    // Leave room for the two Arrange pane toggles and up to four lane views on the right.
    let shared_row = native
        && width
            >= 4.
                + NATIVE_TOOLBAR.iter().map(|i| i.2).sum::<f32>()
                + 8.
                + 2. * 36.
                + 4. * transport_buttons::VIEW_TAB_WIDTH
                + 6.
                + MARGIN;
    let (mut x, mut y) = (
        4.,
        top + if shared_row {
            ARRANGE_TOOLBAR_PADDING + 1.
        } else if native {
            ARRANGE_TOOLBAR_PADDING + 28. + ARRANGE_TOOLBAR_PADDING
        } else if width < 1100. {
            33.
        } else {
            1.
        },
    );
    items
        .iter()
        .copied()
        .filter(move |(control, _, _)| {
            width >= 1200. || !matches!(control, Control::TimingOption(_))
        })
        .map(move |(control, label, w)| {
            if x > 4. && x + w > width - 4. {
                x = 4.;
                y += row_height;
            }
            let button_width = w - 1.;
            let rect = Rect::from_xywh(x, y, button_width, row_height - 2.);
            x += w;
            (control, label, rect)
        })
}
fn toolbar_height(width: f32, native: bool) -> f32 {
    let bottom = toolbar_buttons(width, 0., native).last().unwrap().2.bottom;
    if native {
        bottom.max(ARRANGE_TOOLBAR_PADDING + 28.) + ARRANGE_TOOLBAR_PADDING + 1.
    } else {
        bottom + 1.
    }
}
const TRANSPORT: f32 = 50.;
const RULER: f32 = 22.;
const SCENE_HEIGHT: f32 = 24.;
const LANE: f32 = 31.;
fn audio_track_number(index: usize) -> String {
    format!("A{}", index + 1)
}
fn audio_header_label(index: usize, name: &str, name_width: f32) -> String {
    let number = audio_track_number(index);
    if name_width >= 75. && !name.is_empty() {
        format!("{number} {name}")
    } else {
        number
    }
}
const HEADER_LABEL_LEFT: f32 = 8.;
const MARGIN: f32 = 16.;
pub(crate) const PORTRAIT_SIDEBAR_WIDTH: f32 = 360.;

#[derive(Clone, Copy, Default)]
pub(crate) struct StudioScroll {
    pub audio: usize,
    partial_rows: f32,
}

impl StudioScroll {
    pub fn set_first(&mut self, row: usize) {
        self.audio = row;
        self.partial_rows = 0.;
    }

    fn advance_rows(&mut self, delta: f32, max: usize) {
        let distance = self.partial_rows + delta;
        let steps = distance.trunc() as isize;
        self.audio = self.audio.saturating_add_signed(steps).min(max);
        self.partial_rows =
            if (self.audio == 0 && distance < 0.) || (self.audio == max && distance > 0.) {
                0.
            } else {
                distance.fract()
            };
    }
}

/// Normalized visible time interval and lane height of a landscape timeline.
#[derive(Clone, Copy, PartialEq, serde::Serialize)]
pub(crate) struct TimelineViewport {
    start: f32,
    span: f32,
    lane: f32,
}

impl Default for TimelineViewport {
    fn default() -> Self {
        Self {
            start: 0.,
            span: 1.,
            lane: LANE,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) enum ZoomInput {
    #[default]
    Step,
    Scroll {
        anchor: f32,
        magnitude: f32,
    },
}

impl ZoomInput {
    fn scale(self, step: f32) -> f32 {
        match self {
            Self::Step => step,
            Self::Scroll { magnitude, .. } if step < 1. => 1. / magnitude,
            Self::Scroll { magnitude, .. } => magnitude,
        }
    }
}

impl TimelineViewport {
    fn can_adjust(self, action: ViewportAction, duration: usize) -> bool {
        let mut next = self;
        next.adjust(action, 0, duration, ZoomInput::Step);
        next != self
    }

    pub fn page_to(&mut self, frame: usize, duration: usize) -> bool {
        let at = frame as f32 / duration.max(1) as f32;
        if at >= self.start && at < self.start + self.span {
            return false;
        }
        let pages = ((at - self.start) / self.span).floor();
        let start = (self.start + pages * self.span).clamp(0., 1. - self.span);
        let changed = start != self.start;
        self.start = start;
        changed
    }

    /// Scale time around a horizontal fraction of the visible timeline.
    fn zoom_at(&mut self, relative: f32, factor: f32, duration: usize) -> bool {
        let span = (self.span / factor).clamp(1. / duration.clamp(1, 128) as f32, 1.);
        if span == self.span {
            return false;
        }
        self.start = (self.start + relative * (self.span - span)).clamp(0., 1. - span);
        self.span = span;
        true
    }

    fn scale_rows(&mut self, factor: f32) -> bool {
        let next = (self.lane * factor).clamp(18., 128.);
        let changed = self.lane != next;
        self.lane = next;
        changed
    }

    pub fn adjust(
        &mut self,
        action: ViewportAction,
        frame: usize,
        duration: usize,
        input: ZoomInput,
    ) {
        match action {
            ViewportAction::WiderRegions | ViewportAction::NarrowerRegions => {
                let factor = if action == ViewportAction::WiderRegions {
                    2.
                } else {
                    0.5
                };
                let playhead = frame as f32 / duration.max(1) as f32;
                let anchor = if (self.start..=self.start + self.span).contains(&playhead) {
                    playhead
                } else {
                    self.start + self.span * 0.5
                };
                let relative = (anchor - self.start) / self.span;
                let relative = match input {
                    ZoomInput::Scroll { anchor, .. } => anchor,
                    ZoomInput::Step => relative,
                };
                self.zoom_at(relative, input.scale(factor), duration);
            }
            ViewportAction::TallerRows => {
                self.scale_rows(input.scale(1.25));
            }
            ViewportAction::ShorterRows => {
                self.scale_rows(input.scale(0.8));
            }
            ViewportAction::PanEarlier | ViewportAction::PanLater => {
                let amount = if action == ViewportAction::PanEarlier {
                    -0.5
                } else {
                    0.5
                };
                self.start = (self.start + amount * self.span).clamp(0., 1. - self.span)
            }
            ViewportAction::Reset => *self = Self::default(),
        }
    }
}

pub(crate) struct StudioLayout {
    pub stage: Rect,
    window_width: f32,
    native_arrange_menus: bool,
    timeline: Rect,
    /// The pill of the focus view that brings the studio back.
    restore: Rect,
    transport: Rect,
    pub portrait: bool,
    audio_slots: usize,
    overview_visible: bool,
    energy_height: f32,
    harmonic_height: f32,
    pub(crate) sample_editor_mode: Option<bool>,
    pub(crate) sample_editor_expanded: bool,
    film_height: f32,
    agent_left: f32,
    track_header_width: f32,
    pub zoom: TimelineViewport,
    timeline_cache: Option<TimelineCache>,
    live_overview_tile: Option<Rect>,
    live_overview_hits: crate::presenter::StringHits,
    overview_strings: std::cell::RefCell<Vec<(Rect, crate::presenter::StringHits)>>,
}

struct TimelineCache {
    cycle_highlight: bool,
    image: Image,
    bounds: IRect,
    /// Where the canvas was: the panel moves while the views change, and the cache is
    /// made again at each position (a few frames, the studio draws in about a millisecond).
    translation: (f32, f32),
    frames: Range<usize>,
    timeline_revision: u64,
    track_waveform_display_normalized: bool,
    audio_scroll: usize,
    selected_row: Option<usize>,
    selected_track_height_expanded: bool,
    active_view: usize,
    scale: (f32, f32),
}

impl StudioLayout {
    pub fn new(width: f32, height: f32, audio_rows: usize, video_aspect: f32) -> Option<Self> {
        if width < 320. || height < 240. {
            return None;
        }
        let restore = Rect::from_xywh(width - 112., 10., 96., 30.);
        if video_aspect < 1. {
            let panel = (width - height * video_aspect)
                .clamp((width * 0.38).min(320.), (width * 0.60).min(416.));
            let narrow = panel < 320.;
            let bottom = if narrow { height - TRANSPORT } else { height };
            let transport = if narrow {
                Rect::from_xywh(0., bottom, width, TRANSPORT)
            } else {
                Rect::from_xywh(0., 0., panel, TRANSPORT)
            };
            return Some(Self {
                stage: Rect::from_ltrb(panel, 0., width, bottom),
                window_width: width,
                native_arrange_menus: false,
                timeline: Rect::from_ltrb(0., 0., panel, bottom),
                transport,
                restore,
                portrait: true,
                audio_slots: audio_rows.min(if panel >= 260. { 3 } else { 1 }),
                overview_visible: true,
                energy_height: 0.,
                harmonic_height: 0.,
                sample_editor_mode: None,
                sample_editor_expanded: false,
                film_height: 0.,
                timeline_cache: None,
                overview_strings: Default::default(),
                live_overview_tile: None,
                live_overview_hits: Default::default(),
                agent_left: width,
                track_header_width: 138.,
                zoom: TimelineViewport::default(),
            });
        }
        let audio_slots = Self::default_audio_slots(height, audio_rows);
        let film_height = Self::overview_height(height);
        let timeline_y = Self::default_stage_height(width, height, audio_slots, false).max(40.);
        Some(Self {
            stage: Rect::from_ltrb(0., 0., width, timeline_y),
            window_width: width,
            native_arrange_menus: false,
            timeline: Rect::from_ltrb(0., timeline_y, width, height),
            restore,
            transport: Rect::from_xywh(0., timeline_y, width, TRANSPORT),
            portrait: false,
            audio_slots,
            overview_visible: true,
            energy_height: 0.,
            harmonic_height: 0.,
            sample_editor_mode: None,
            sample_editor_expanded: false,
            film_height,
            timeline_cache: None,
            overview_strings: Default::default(),
            live_overview_tile: None,
            live_overview_hits: Default::default(),
            agent_left: width,
            track_header_width: 138.,
            zoom: TimelineViewport::default(),
        })
    }

    fn default_audio_slots(height: f32, rows: usize) -> usize {
        rows.min(if height >= 600. {
            3
        } else {
            usize::from(height >= 340.)
        })
    }

    fn default_stage_height(width: f32, height: f32, slots: usize, native: bool) -> f32 {
        height
            - TRANSPORT
            - toolbar_height(width, native)
            - RULER
            - SCENE_HEIGHT
            - Self::overview_height(height)
            - 16.
            - LANE * slots as f32
    }

    fn overview_height(height: f32) -> f32 {
        if height >= 480. {
            58.
        } else if height >= 340. {
            36.
        } else {
            0.
        }
    }
    pub fn apply_view_state(&mut self, state: &TimelineViewState, height: f32, rows: usize) {
        self.overview_strings.get_mut().clear();
        self.live_overview_tile = None;
        self.harmonic_height = if !self.portrait && state.harmonic_visible {
            (state.harmonic_height as f32).min(height * 0.45)
        } else {
            0.
        };
        self.energy_height = if state.energy_visible && !self.portrait {
            (state.energy_height as f32).min((height * 0.35).max(80.))
        } else {
            0.
        };
        self.overview_visible = state.overview_visible;
        self.timeline_cache = None;
        if !self.portrait {
            self.film_height = if self.overview_visible {
                Self::overview_height(height)
            } else {
                0.
            };
        }
        if self.portrait {
            return;
        }
        self.native_arrange_menus = state.native_arrange_menus;
        // Reserve the side columns before laying out the picture, transport and editors.
        let width = self.window_width;
        let columns = u8::from(state.media_open) + u8::from(state.agent_open);
        let reserve = if state.inspector_open && width >= 480. + 176. * f32::from(columns) {
            480.
        } else {
            220.
        };
        let sidebar = (width * 0.34).clamp(176., 420.).min(width * 0.4);
        let sidebar = sidebar.min((width - reserve).max(0.) / f32::from(columns.max(1)));
        self.agent_left = width - if state.agent_open { sidebar } else { 0. };
        self.stage.left = if state.media_open {
            state
                .library_width
                .unwrap_or(sidebar)
                .min((self.agent_left - reserve).max(0.))
        } else {
            0.
        };
        self.timeline.left = self.stage.left;
        self.timeline.right = self.agent_left;
        if state.inspector_open && self.inspector_space() >= 480. {
            self.timeline.right -= self.clamp_inspector_width(state.inspector_width);
        }
        self.stage.right = self.timeline.right;
        self.set_track_header_width(state.track_header_width);
        if !state.track_headers_open {
            self.track_header_width = 0.;
        }
        self.zoom = state.viewport;
        let default_height = if self.native_arrange_menus {
            Self::default_stage_height(
                self.timeline.width(),
                height,
                Self::default_audio_slots(height, rows),
                true,
            )
        } else {
            self.stage.bottom
        };
        let stage_height = state
            .preview_height_fraction
            .map_or(default_height, |fraction| height * fraction);
        self.set_stage_height(stage_height, rows);
    }

    pub(crate) fn apply_sample_editor_layout(&mut self, model: &Studio) {
        self.sample_editor_mode = model
            .sample_stage
            .open
            .then_some(model.sample_stage.expanded);
        if self.sample_editor_mode.is_none() && !model.state.harmonic_visible {
            return;
        }
        let height = self.timeline.bottom;
        let chrome = TRANSPORT
            + toolbar_height(self.timeline.width(), self.native_arrange_menus)
            + RULER
            + SCENE_HEIGHT
            + self.film_height
            + self.energy_height
            + 16.
            + self.zoom.lane * 2.;
        let available = height - chrome - 72.;
        const MIN_EDITOR_HEIGHT: f32 = 208.;
        let fits_split = !self.portrait && available >= MIN_EDITOR_HEIGHT;
        self.sample_editor_expanded =
            model.sample_stage.open && (model.sample_stage.expanded || !fits_split);
        if fits_split && !self.sample_editor_expanded {
            // Leave room for the toolbar and two lanes. The other panel can
            // yield space down to its minimum without losing its preferred size.
            let budget = height - chrome;
            let preview = model
                .state
                .preview_height_fraction
                .map_or(120., |fraction| height * fraction)
                .clamp(40., budget - MIN_EDITOR_HEIGHT);
            let editor_max = if model.state.preview_resize_priority {
                budget - preview
            } else {
                budget - 40.
            };
            self.harmonic_height = (model.state.harmonic_height as f32)
                .clamp(MIN_EDITOR_HEIGHT, editor_max.max(MIN_EDITOR_HEIGHT));
            self.set_stage_height(
                preview.min(budget - self.harmonic_height),
                model.audio_rows(),
            );
        }
    }

    /// Move the landscape divider in logical pixels and fit whole lanes below it.
    pub fn set_stage_height(&mut self, requested: f32, rows: usize) {
        if self.portrait {
            return;
        }
        let height = self.timeline.bottom;
        let chrome = TRANSPORT
            + toolbar_height(self.timeline.width(), self.native_arrange_menus)
            + RULER
            + SCENE_HEIGHT
            + self.film_height
            + self.energy_height
            + self.harmonic_height
            + 16.;
        let max_top = height - chrome - if rows > 0 { self.zoom.lane } else { 0. };
        let top = requested.clamp(40., max_top.max(40.));
        self.stage.bottom = top;
        self.timeline.top = top;
        self.transport = Rect::from_xywh(self.timeline.left, top, self.timeline.width(), TRANSPORT);
        self.audio_slots = rows.min(((height - top - chrome) / self.zoom.lane).floor() as usize);
        self.timeline_cache = None;
    }

    pub fn set_track_header_width(&mut self, width: f32) -> f32 {
        if self.portrait {
            return width;
        }
        self.track_header_width = self.clamp_header_width(width);
        self.timeline_cache = None;
        self.track_header_width
    }

    pub(crate) fn track_headers_visible(&self) -> bool {
        !self.portrait && self.track_header_width > 0.
    }

    fn tracks(&self) -> Rect {
        if self.portrait {
            let top = if self.transport.top == 0. {
                self.transport.bottom
            } else {
                0.
            };
            return Rect::from_ltrb(
                6.,
                top + 18.,
                self.timeline.right - 6.,
                self.timeline.bottom - 10.,
            );
        }
        Rect::from_ltrb(
            self.timeline.left + self.track_header_width,
            self.timeline.top
                + TRANSPORT
                + toolbar_height(self.timeline.width(), self.native_arrange_menus)
                + 2.,
            self.timeline.right - MARGIN,
            self.harmony_top() - 5.,
        )
    }

    // Time runs down the panel. The same columns define the pixels and the hit targets.
    fn portrait_columns(&self) -> (Rect, Rect, Rect) {
        let track = self.tracks();
        let film_x = (track.width() * 0.14).clamp(30., 46.) + track.left;
        let film = Rect::from_xywh(
            film_x,
            track.top,
            if self.overview_visible {
                (track.width() * 0.16).clamp(22., 52.)
            } else {
                0.
            },
            track.height(),
        );
        let audio_x = track.right - 18. * self.audio_slots as f32;
        let scenes = Rect::from_ltrb(film.right + 6., track.top, audio_x - 3., track.bottom);
        let audio = Rect::from_ltrb(audio_x, track.top, track.right, track.bottom);
        (film, scenes, audio)
    }

    fn draw_portrait_tracks(
        &self,
        ui: &Ink<'_>,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
    ) {
        let track = self.tracks();
        let (film, scenes, mut audio) = self.portrait_columns();
        if model.index.scenes.is_empty() {
            audio.left = scenes.left;
        }
        let lane_width = audio.width() / self.audio_slots.max(1) as f32;
        let duration = state.duration_in_frames;
        let at = |f| self.frame_position(f, duration);
        let canvas = ui.canvas;
        ui.fill(
            Rect::from_xywh(self.timeline.right - 1., 0., 1., self.timeline.bottom),
            LINE,
        );
        if let Some(grid) = model.arrangement.music.filter(|_| model.beat_ruler) {
            for (y, label, accent) in self.musical_ticks(model, grid) {
                ui.clipped_text(
                    &label,
                    Rect::from_ltrb(track.left, y - 8., film.left - 3., y + 10.),
                    y + 4.,
                    11.,
                    QUIET,
                    false,
                );
                ui.fill(
                    Rect::from_xywh(film.left - 4., y, 4., 1.),
                    if accent { QUIET } else { LINE },
                );
            }
        } else {
            for frame in (0..=duration).step_by(tick_step(duration, state.fps, track.height(), 64.))
            {
                let y = at(frame);
                let label = if duration < state.fps {
                    format!("{frame}f")
                } else {
                    format_time(frame, state.fps)
                };
                ui.clipped_text(
                    &label,
                    Rect::from_ltrb(track.left, y - 8., film.left - 3., y + 10.),
                    y + 4.,
                    11.,
                    QUIET,
                    false,
                );
                ui.fill(Rect::from_xywh(film.left - 4., y, 4., 1.), LINE);
            }
        }
        if let Some(range) = &model.cycle_range {
            let top = self.seconds_position(range.start, model).max(track.top);
            let bottom = self.seconds_position(range.end, model).min(track.bottom);
            if bottom > top {
                ui.fill(
                    Rect::from_ltrb(film.left - 3., top, film.left, bottom),
                    ORANGE,
                );
            }
        }
        if self.overview_visible
            && model.state.overview_style == crate::session::OverviewStyle::Strings
        {
            self.draw_strings_overview(ui, model, film);
        } else if self.overview_visible && !model.thumbnails.is_empty() {
            let h = film.height() / model.thumbnails.len() as f32;
            canvas.save();
            canvas.clip_rrect(RRect::new_rect_xy(film, 4., 4.), None, true);
            ui.fill(film, CANVAS);
            for (i, image) in model.thumbnails.iter().enumerate() {
                if let Some(image) = image {
                    ui.thumbnail(
                        image,
                        Rect::from_xywh(film.left, film.top + i as f32 * h, film.width(), h),
                    );
                }
            }
            canvas.restore();
        }
        for scene in &model.index.scenes {
            let top = at(scene.frames.start);
            let bottom = at(scene.frames.end);
            if bottom <= top {
                continue;
            }
            let active = scene.frames.contains(&state.frame);
            let color = SCENE_COLORS[scene.index % SCENE_COLORS.len()];
            let band = Rect::from_ltrb(scenes.left, top, scenes.right, (bottom - 1.).max(top));
            let queued = !model.show_video_scenes
                && model
                    .arrangement
                    .sections
                    .get(scene.index)
                    .is_some_and(|s| {
                        model
                            .pending_launch
                            .as_ref()
                            .is_some_and(|p| p.section_id == s.id)
                    });
            ui.fill(
                band,
                color.with_a(if queued {
                    120
                } else if active {
                    34
                } else {
                    15
                }),
            );
            ui.fill(
                Rect::from_ltrb(band.left, top, band.left + 3., band.bottom),
                color,
            );
            if band.height() >= 13. {
                let label = Rect::from_ltrb(band.left + 8., top, band.right - 2., band.bottom);
                ui.clipped_text(
                    &scene.name,
                    label,
                    top + 12.,
                    11.,
                    if active { TEXT } else { QUIET },
                    active,
                );
            }
        }
        let first = scroll
            .audio
            .min(model.audio_rows().saturating_sub(self.audio_slots));
        for (i, lane) in model
            .lanes()
            .iter()
            .skip(first)
            .take(self.audio_slots)
            .enumerate()
        {
            let x = audio.left + lane_width * i as f32;
            ui.text(
                &format!("A{}", first + i + 1),
                x,
                track.top - 4.,
                10.,
                QUIET,
                false,
            );
            let view = model.view().kind;
            if view == TimelineViewMode::Tracks {
                region_display::draw_track(
                    ui,
                    Rect::from_ltrb(x, track.top, x + lane_width - 3., track.bottom),
                    true,
                    &lane.clips,
                    |clip| at(clip.frames.start)..at(clip.frames.end),
                    model.state.track_waveform_display_normalized,
                );
                continue;
            }
            for clip in &lane.clips {
                let r = Rect::from_ltrb(
                    x,
                    at(clip.frames.start),
                    x + lane_width - 3.,
                    at(clip.frames.end),
                );
                let selected = view == TimelineViewMode::Regions
                    && clip
                        .region
                        .as_ref()
                        .is_some_and(|r| model.selection.contains(&r.id));
                let palette = RegionPalette::for_view(view, selected);
                ui.round(r, palette.map_or(AUDIO, |p| p.fill), 4.);
                if let (Some(region), Some(palette)) = (&clip.region, palette) {
                    canvas.save();
                    canvas.translate((r.right, r.top));
                    canvas.rotate(90., None);
                    region.mix.draw(
                        ui,
                        Rect::from_wh(r.height(), r.width()),
                        clip,
                        model.state.track_waveform_display_normalized,
                        palette,
                    );
                    canvas.restore();
                    palette.draw_outline(ui, r);
                    if selected && let Some(visible) = visible_part(r, track) {
                        region.mix.readout(ui, r, visible, true);
                    }
                } else if let Some(waveform) = &clip.waveform {
                    canvas.save();
                    canvas.translate((r.right - 1., r.top));
                    canvas.rotate(90., None);
                    canvas.scale((r.height(), r.width() - 2.));
                    waveform.draw(canvas, model.state.track_waveform_display_normalized);
                    canvas.restore();
                }
                if r.width() >= 55. && r.height() >= 17. {
                    let label = Rect::from_ltrb(r.left + 5., r.top, r.right - 3., r.bottom);
                    ui.clipped_text(&clip.name, label, r.top + 13., 11., TEXT, false);
                }
            }
        }
    }

    /// Use the same geometry for drawing and hit testing. Stack the readouts when
    /// the space before the transport buttons is too narrow for a single line.
    fn grid_fields(&self, model: &Studio) -> (Rect, Rect, bool) {
        let left = self.transport.left
            + if self.transport.width() < 460. {
                8.
            } else {
                MARGIN
            };
        let room = self.buttons()[0].1.left - left - 6.;
        let stacked = room < 305.;
        let grid = match model.grid_edit {
            Some(GridEdit::Drag { pending, .. }) => pending,
            _ => model.arrangement.music.unwrap_or_default(),
        };
        let chars = |field, normal: usize| match &model.grid_edit {
            Some(GridEdit::Text {
                field: editing,
                text,
                ..
            }) if *editing == field => (text.len() + 1).clamp(1, 12),
            _ => normal,
        };
        let digit = if self.transport.width() < 460. {
            9.
        } else {
            11.
        };
        let tempo_width =
            4. + digit * chars(GridField::Tempo, grid.bpm.round().to_string().len()) as f32;
        let meter_width =
            3. + digit * chars(GridField::Meter, GridField::Meter.value(grid).len()) as f32;
        let width = room.clamp(1., tempo_width + meter_width);
        let top = if stacked {
            self.transport.center_y()
        } else {
            self.transport.top + 6.
        };
        let end = self.transport.bottom - 2.;
        let split = left + width * tempo_width / (tempo_width + meter_width);
        (
            Rect::from_ltrb(left, top, split, end),
            Rect::from_ltrb(split, top, left + width, end),
            stacked,
        )
    }

    fn buttons(&self) -> [(Control, Rect); 6] {
        let width = self.transport.width();
        let narrow = width < 460.;
        let size = if narrow { 26. } else { 32. };
        let play_size = if narrow { 30. } else { 36. };
        let gap = if narrow { 2. } else { 5. };
        let margin = if narrow { 8. } else { MARGIN };
        let mid = self.transport.center_x();
        let y = self.transport.center_y();
        let button = |x, w, h| Rect::from_xywh(x, y - h / 2., w, h);
        let play = button(mid - play_size / 2., play_size, play_size);
        let full = button(self.transport.right - margin - 28., 28., 28.);
        let focus = button(full.left - gap - 28., 28., 28.);
        [
            (Control::Back, button(play.left - gap - size, size, size)),
            (Control::PlayPause, play),
            (Control::Forward, button(play.right + gap, size, size)),
            (Control::Cycle, button(focus.left - gap - 28., 28., 28.)),
            (Control::Focus, focus),
            (Control::Fullscreen, full),
        ]
    }

    fn track_height_in_slots(&self, model: &Studio, row: usize) -> usize {
        if model.state.selected_track_height_expanded && model.selected_row() == Some(row) {
            self.audio_slots.clamp(1, 3)
        } else {
            1
        }
    }

    pub(crate) fn max_scroll(&self, model: &Studio) -> usize {
        let mut used = 0;
        for row in (0..model.audio_rows()).rev() {
            used += self.track_height_in_slots(model, row);
            if used > self.audio_slots {
                return row + 1;
            }
        }
        0
    }

    fn visible_rows<'a>(
        &'a self,
        model: &'a Studio,
        scroll: usize,
    ) -> impl Iterator<Item = (usize, f32, f32)> + 'a {
        let mut top =
            self.tracks().top + RULER + SCENE_HEIGHT + self.film_height + self.energy_height + 6.;
        let mut slots = self.audio_slots;
        (scroll.min(self.max_scroll(model))..model.audio_rows()).map_while(move |row| {
            if slots == 0 {
                return None;
            }
            let used = self.track_height_in_slots(model, row).min(slots);
            slots -= used;
            let height = self.zoom.lane * used as f32;
            let start = top;
            top += height;
            Some((row, start, height))
        })
    }

    pub fn reveal_row(&self, model: &Studio, row: usize, scroll: &mut StudioScroll) {
        scroll.audio = scroll.audio.min(row);
        while scroll.audio < row
            && !self.visible_rows(model, scroll.audio).any(|(i, _, h)| {
                i == row && h >= self.zoom.lane * self.track_height_in_slots(model, row) as f32
            })
        {
            scroll.audio += 1;
        }
    }

    pub(crate) fn sample_drop_at(&self, point: Point, model: &Studio) -> Option<(String, f64)> {
        if self.portrait || !self.tracks().contains(point) {
            return None;
        }
        let (row, _, _) = self
            .visible_rows(model, model.state.scroll.audio)
            .find(|(_, y, h)| (*y..*y + *h).contains(&point.y))?;
        let id = &model.lanes()[row].track_id.as_ref()?.0;
        let track = model
            .arrangement
            .tracks
            .iter()
            .find(|t| &t.id == id && !t.state.locked)?;
        Some((
            track.id.clone(),
            model.snap_time(
                self.pointer_seconds(point, model),
                self.effective_snap(model),
            ),
        ))
    }

    pub fn drag_track_shift(&self, model: &Studio, origin: usize, point: Point) -> isize {
        let track_index = |row: usize| {
            let id = model.lanes().get(row)?.track_id.as_ref()?;
            model.arrangement.tracks.iter().position(|t| t.id == id.0)
        };
        let target = self
            .visible_rows(model, model.state.scroll.audio)
            .find(|(_, top, height)| (*top..*top + *height).contains(&point.y))
            .and_then(|(row, _, _)| track_index(row));
        match (track_index(origin), target) {
            (Some(a), Some(b)) => model
                .arrangement
                .track_shift(&model.selection, b as isize - a as isize),
            _ => 0,
        }
    }

    fn header_buttons(&self, top: f32, height: f32) -> [(crate::controls::TrackButton, Rect); 3] {
        use crate::controls::TrackButton::*;
        let width = ((self.track_header_width - 52.) / 5.).clamp(7., 24.);
        let size = (height - 4.).clamp(10., 22.);
        let left = self.timeline.left + self.track_header_width - 6. - 3. * width;
        [Mute, Solo, Lock].map(|button| {
            let offset = match button {
                Mute => 0.,
                Solo => 1.,
                Lock => 2.,
            };
            (
                button,
                Rect::from_xywh(left + offset * width, top + 2., width - 2., size),
            )
        })
    }

    pub(crate) fn swept_headers(&self, model: &Studio, from: f32, to: f32) -> Vec<String> {
        self.visible_rows(model, model.state.scroll.audio)
            .filter(|&(_, y, h)| y <= from.max(to) && y + h > from.min(to))
            .filter_map(|(i, _, _)| model.lanes()[i].track_id.as_ref().map(|id| id.0.clone()))
            .collect()
    }

    pub fn header_at(&self, point: Point, model: &Studio, scroll: usize) -> Option<Control> {
        if self.portrait
            || point.x >= self.timeline.left + self.track_header_width - 5.
            || point.x < self.timeline.left
        {
            return None;
        }
        self.visible_rows(model, scroll)
            .find(|(_, y, h)| (*y..*y + *h).contains(&point.y))
            .map(|(i, top, height)| {
                if let Some(track) = model.lanes()[i]
                    .track_id
                    .as_ref()
                    .and_then(|id| model.arrangement.tracks.iter().position(|t| t.id == id.0))
                    && let Some((button, _)) = self
                        .header_buttons(top, height)
                        .into_iter()
                        .find(|(_, rect)| rect.contains(point))
                {
                    return Control::TrackButton(track, button);
                }
                Control::TrackHeader(i)
            })
    }

    pub(crate) fn clamp_header_width(&self, width: f32) -> f32 {
        let max = (self.timeline.width() - 160.).max(48.);
        width.clamp(112_f32.min(max), max)
    }
    fn header_label_width(&self, has_dice: bool) -> f32 {
        let buttons = self.header_buttons(0., 20.);
        let end = if has_dice {
            self.roll_buttons(0., 20.).0.left
        } else {
            buttons[0].1.left
        };
        (end - self.timeline.left - 2. - HEADER_LABEL_LEFT).max(0.)
    }
    pub fn header_width_at(&self, x: f32) -> f32 {
        self.clamp_header_width(x - self.timeline.left)
    }
    pub fn arrange_width(&self) -> f32 {
        self.timeline.width()
    }
    fn inspector_space(&self) -> f32 {
        self.agent_left - self.timeline.left
    }
    pub fn clamp_inspector_width(&self, width: f32) -> f32 {
        width.clamp(156., (self.inspector_space() - 320.).max(156.))
    }
    pub fn dragged_inspector_width(&self, x: f32) -> f32 {
        self.clamp_inspector_width(self.agent_left - x)
    }

    pub fn inspector(&self) -> Option<Rect> {
        (!self.portrait && self.timeline.right < self.agent_left && !self.sample_editor_expanded)
            .then(|| {
                Rect::from_ltrb(
                    self.timeline.right,
                    0.,
                    self.agent_left,
                    self.timeline.bottom,
                )
            })
    }

    const PROPERTY_TOP: f32 = 140.;
    fn track_top(model: &Studio, panel: Rect) -> f32 {
        panel.top
            + if model.arrangement.master_gain_db.is_some() {
                Self::MASTER_HEADING_HEIGHT + 26.
            } else {
                0.
            }
    }

    fn track_header(model: &Studio, panel: Rect) -> Option<Rect> {
        (model.selected_section.is_none()
            && model.view_mode() != TimelineViewMode::PackedLanes
            && model.active_arrangement_track().is_some())
        .then(|| {
            Rect::from_xywh(
                panel.left,
                Self::track_top(model, panel),
                panel.width(),
                52.,
            )
        })
    }
    const PACKED_LANE_TRACK_TOP: f32 = 52.;
    const PACKED_LANE_TRACK_HEIGHT: f32 = 22.;
    const PROPERTY_HEIGHT: f32 = 26.;

    const MASTER_HEADING_HEIGHT: f32 = 24.;
    fn mixer_rows(model: &Studio, panel: Rect) -> Vec<(&'static str, String, f32, Rect)> {
        if model.arrangement.master_gain_db.is_none() {
            return vec![];
        }
        let track_y = Self::track_header(model, panel)
            .map_or_else(|| Self::track_top(model, panel), |h| h.bottom);
        let mut rows = Vec::with_capacity(3);
        rows.push((
            "master_level",
            "Master level".into(),
            model.arrangement.master_gain_db.unwrap_or(0.),
            panel.top + 3. + Self::MASTER_HEADING_HEIGHT,
        ));
        if let Some(t) = model.active_arrangement_track() {
            rows.push((
                "track_level",
                format!("{} level", t.name),
                t.state.gain_db,
                track_y + 3.,
            ));
            rows.push(("track_pan", "Track pan".into(), t.state.pan, track_y + 26.));
            let pos = model
                .arrangement
                .tracks
                .iter()
                .position(|track| track.id == t.id)
                .unwrap()
                + 1;
            rows.push((
                "track_position",
                "Track position".into(),
                pos as f32,
                track_y + 52.,
            ));
        }
        rows.into_iter()
            .map(|(k, l, v, y)| {
                let r = Rect::from_xywh(panel.left + MARGIN, y, panel.width() - 2. * MARGIN, 21.);
                (
                    k,
                    l,
                    model
                        .mixer_drag
                        .as_ref()
                        .filter(|d| d.kind == k)
                        .map_or(v, |d| d.value),
                    r,
                )
            })
            .collect()
    }
    fn master_heading(level: Rect) -> Rect {
        Rect::from_ltrb(
            level.left,
            level.top - Self::MASTER_HEADING_HEIGHT,
            level.right,
            level.top,
        )
    }
    fn inspector_body(model: &Studio, mut panel: Rect) -> Rect {
        panel.top = Self::track_header(model, panel)
            .map_or_else(|| Self::track_top(model, panel), |h| h.bottom);
        if model.arrangement.master_gain_db.is_some() && model.active_arrangement_track().is_some()
        {
            panel.top += 75.;
        }
        panel
    }
    pub fn inspector_scroll_limit(&self, model: &Studio) -> f32 {
        if let Some(g) = &model.inspector_web_geometry {
            return g["limit"].as_f64().unwrap_or(0.) as f32;
        }
        if model.selected_section.is_some() {
            return 0.;
        }
        if model.view().kind == TimelineViewMode::PackedLanes {
            return self
                .inspector()
                .map(|panel| Self::inspector_body(model, panel))
                .map_or(0., |panel| {
                    (Self::PACKED_LANE_TRACK_TOP
                        + model.packed_lane_tracks().len() as f32 * Self::PACKED_LANE_TRACK_HEIGHT
                        + 6.
                        - panel.height())
                    .max(0.)
                });
        }
        self.inspector()
            .map(|panel| Self::inspector_body(model, panel))
            .filter(|_| !model.selection.is_empty())
            .map_or(0., |panel| {
                (Self::PROPERTY_TOP
                    + model.property_rows().len() as f32 * Self::PROPERTY_HEIGHT
                    + 8.
                    - panel.height())
                .max(0.)
            })
    }

    fn inspector_content(&self, model: &Studio, mut panel: Rect) -> Rect {
        panel.top -= model
            .inspector_scroll
            .min(self.inspector_scroll_limit(model));
        panel
    }

    fn property_rect(panel: Rect, index: usize) -> Rect {
        Rect::from_xywh(
            panel.left + MARGIN,
            panel.top + Self::PROPERTY_TOP + index as f32 * Self::PROPERTY_HEIGHT,
            panel.width() - 2. * MARGIN,
            Self::PROPERTY_HEIGHT - 2.,
        )
    }

    fn gain_controls(panel: Rect) -> [(Control, Rect); 3] {
        let y = panel.top + 104.;
        let right = panel.right - MARGIN;
        [
            (
                Control::GainDown,
                Rect::from_xywh(panel.left + MARGIN, y, 28., 24.),
            ),
            (
                Control::EnterGain,
                Rect::from_ltrb(panel.left + MARGIN + 32., y, right - 32., y + 24.),
            ),
            (Control::GainUp, Rect::from_xywh(right - 28., y, 28., 24.)),
        ]
    }

    fn editor_button(panel: Rect) -> Rect {
        Rect::from_xywh(panel.right - MARGIN - 88., panel.top + 31., 88., 20.)
    }
    fn draw_inspector(&self, ui: &Ink<'_>, model: &Studio, panel: Rect) {
        ui.fill(panel, SURFACE);
        ui.fill(
            Rect::from_xywh(panel.left, panel.top, 1., panel.height()),
            LINE,
        );
        if let Some(header) = Self::track_header(model, panel)
            && let Some(track) = model.active_arrangement_track()
        {
            let x = header.left + MARGIN;
            let header = Rect::from_ltrb(x, header.top, header.right - MARGIN, header.bottom);
            ui.clipped_text(
                &format!(
                    "Track · {}",
                    model
                        .metadata_input
                        .as_ref()
                        .filter(|v| v.0 == "track")
                        .map_or_else(|| track.name.clone(), |v| format!("{}│", v.2))
                ),
                header,
                header.top + 18.,
                12.,
                TEXT,
                true,
            );
            if model.workspace.is_none() {
                let count = track.regions.len();
                let unit = if count == 1 { "region" } else { "regions" };
                ui.clipped_text(
                    &format!("{count} {unit}"),
                    header,
                    header.top + 38.,
                    12.,
                    QUIET,
                    false,
                );
            }
        }
        for (kind, label, v, r) in Self::mixer_rows(model, panel) {
            if kind == "master_level" {
                let heading = Self::master_heading(r);
                ui.clipped_text("Master", heading, heading.bottom - 6., 12., TEXT, true);
            }
            let split = r.right - 66.;
            ui.clipped_text(
                &label,
                Rect::from_ltrb(r.left, r.top, split - 3., r.bottom),
                r.top + 15.,
                11.,
                QUIET,
                false,
            );
            let value = Rect::from_ltrb(split, r.top, r.right, r.bottom);
            ui.round(value, CANVAS, 4.);
            let display = model
                .metadata_input
                .as_ref()
                .filter(|x| x.0 == kind)
                .map(|x| format!("{}│", x.2))
                .unwrap_or_else(|| {
                    if kind == "track_position" {
                        format!("{v:.0}")
                    } else if kind == "track_pan" {
                        format!("{v:.2}")
                    } else {
                        format!("{v:.1} dB")
                    }
                });
            ui.clipped_text(&display, value, r.top + 15., 12., TEXT, false);
        }
        let panel = Self::inspector_body(model, panel);
        let visible = panel;
        let panel = self.inspector_content(model, panel);
        let x = panel.left + MARGIN;
        let text_box = Rect::from_ltrb(x, panel.top, panel.right - MARGIN, panel.bottom);
        if let Some(section) = model
            .selected_section
            .as_ref()
            .and_then(|id| model.arrangement.sections.iter().find(|s| &s.id == id))
        {
            ui.text("Section", x, visible.top + 18., 12., TEXT, true);
            for (i, (kind, label, value)) in [
                ("section", "Name", section.name.clone()),
                ("boundary", "Start s", section.start.to_string()),
            ]
            .into_iter()
            .enumerate()
            {
                let y = visible.top + 28. + i as f32 * 28.;
                ui.text(label, x, y + 16., 11., QUIET, false);
                let rect = Rect::from_ltrb(x + 54., y, visible.right - MARGIN, y + 24.);
                ui.round(rect, CANVAS, 4.);
                let draft = model
                    .metadata_input
                    .as_ref()
                    .filter(|v| v.0 == kind)
                    .map(|v| format!("{}│", v.2));
                ui.clipped_text(
                    draft.as_ref().unwrap_or(&value),
                    rect,
                    y + 16.,
                    12.,
                    TEXT,
                    false,
                );
            }
            return;
        }
        if model.view().kind == TimelineViewMode::PackedLanes {
            let Some((row, lane)) = model.selected_packed_lane() else {
                ui.clipped_text(
                    "Select a packed lane",
                    visible,
                    visible.top + 18.,
                    12.,
                    QUIET,
                    false,
                );
                return;
            };
            let bounds = Rect::from_ltrb(x, visible.top, text_box.right, visible.bottom);
            let count = lane.clips.len();
            let unit = if count == 1 { "clip" } else { "clips" };
            ui.clipped_text(
                &format!("Packed lane A{} · {count} {unit}", row + 1),
                bounds,
                panel.top + 18.,
                12.,
                TEXT,
                true,
            );
            let tracks = model.packed_lane_tracks();
            if !tracks.is_empty() {
                ui.clipped_text(
                    &format!("Tracks ({})", tracks.len()),
                    bounds,
                    panel.top + 42.,
                    12.,
                    QUIET,
                    false,
                );
            }
            for (i, &index) in tracks.iter().enumerate() {
                let y = panel.top
                    + Self::PACKED_LANE_TRACK_TOP
                    + i as f32 * Self::PACKED_LANE_TRACK_HEIGHT
                    + 16.;
                if y > visible.bottom + 16. {
                    break;
                }
                if y >= visible.top {
                    ui.clipped_text(
                        &model.arrangement.tracks[index].name,
                        bounds,
                        y,
                        12.,
                        TEXT,
                        false,
                    );
                }
            }
            return;
        }
        if model.selection.is_empty() {
            return;
        }
        ui.canvas.save();
        ui.canvas.clip_rect(
            Rect::from_ltrb(visible.left, visible.top, visible.right, visible.bottom),
            None,
            false,
        );
        let mut regions = model
            .arrangement
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .filter(|r| model.selection.contains(&r.id));
        let Some(first) = regions.next() else {
            ui.canvas.restore();
            return;
        };
        let header = match model.selection.len() {
            1 => format!("Region · {}", first.id),
            count => format!("Regions · {count} selected"),
        };
        let header = if model.arrangement.selection_locked(&model.selection, 0) {
            format!("{header} · Locked")
        } else {
            header
        };
        ui.clipped_text(&header, text_box, panel.top + 18., 12., TEXT, true);
        let mut source = first.sample.as_str();
        let mut gain = Some(first.mix.gain_db);
        for r in regions {
            if r.sample != first.sample {
                source = "Multiple sources";
            }
            if r.mix.gain_db != first.mix.gain_db {
                gain = None;
            }
        }
        ui.text("Source", x, panel.top + 46., 11., QUIET, false);
        if model.workspace.is_some() && model.selection.len() == 1 {
            let r = Self::editor_button(panel);
            ui.round(r, LINE, 4.);
            ui.clipped_text("Sample Editor", r, r.top + 15., 11., TEXT, false);
        }
        ui.clipped_text(source, text_box, panel.top + 64., 12., TEXT, false);
        ui.text("Gain", x, panel.top + 96., 11., QUIET, false);
        let value = Self::gain_controls(panel)[1].1;
        ui.round(value, CANVAS, 4.);
        let label = gain.map_or_else(|| "Mixed".to_string(), |db| format!("{db} dB"));
        ui.clipped_text(&label, value, value.top + 16., 12., TEXT, false);
        for (i, row) in model.property_rows().iter().enumerate() {
            let rect = Self::property_rect(panel, i);
            if rect.bottom <= visible.top || rect.top >= visible.bottom {
                continue;
            }
            if row.property.is_none() && row.value.is_empty() {
                ui.clipped_text(&row.label, rect, rect.top + 17., 12., TEXT, true);
            } else {
                let split = rect.left + rect.width() * 0.51;
                let label = Rect::from_ltrb(rect.left, rect.top, split - 2., rect.bottom);
                let value = Rect::from_ltrb(split, rect.top, rect.right, rect.bottom);
                ui.clipped_text(&row.label, label, rect.top + 16., 11., QUIET, false);
                ui.round(value, CANVAS, 4.);
                let text =
                    Rect::from_ltrb(value.left + 4., value.top, value.right - 2., value.bottom);
                ui.clipped_text(&row.value, text, rect.top + 16., 12., TEXT, false);
            }
        }
        let limit = self.inspector_scroll_limit(model);
        if limit > 0. {
            let height = visible.height().max(1.);
            let thumb = (height * height / (height + limit)).clamp(12., height.max(12.));
            ui.round(
                Rect::from_xywh(
                    visible.right - 5.,
                    visible.top + (height - thumb) * model.inspector_scroll.min(limit) / limit,
                    3.,
                    thumb,
                ),
                QUIET,
                1.5,
            );
        }
        ui.canvas.restore();
    }

    pub(crate) fn text_button_state(&self, control: Control, model: &Studio) -> TextButtonState {
        use TextButtonState::*;
        match control {
            Control::ToggleInspector
                if (model.arrangement.master_gain_db.is_none()
                    && model.arrangement.tracks.is_empty()
                    && model.selected_packed_lane().is_none()
                    && !model.state.inspector_open)
                    || self.inspector_space() < 480. =>
            {
                Disabled
            }
            Control::SnapPlayhead if model.state.snap_playhead => Active,
            Control::AgentPane if model.state.agent_open => Active,
            Control::ProjectMedia if model.state.media_open => Active,
            Control::ToggleTrackHeaders if model.state.track_headers_open => Active,
            Control::ToggleInspector if model.state.inspector_open => Active,
            Control::TimingOption(k)
                if model.workspace.is_none()
                    || model.arrangement.music.is_none()
                    || k == "section_anchor" && model.selected_section.is_none() =>
            {
                Disabled
            }
            Control::Ruler | Control::Snap | Control::SectionLaunch
                if model.arrangement.music.is_none() =>
            {
                Disabled
            }
            Control::GoToCycleStart | Control::PlayFromCycleStart
                if model.cycle_range.is_none() =>
            {
                Disabled
            }
            Control::DeleteSelectedTracks
            | Control::SelectedTrackFlag(_)
            | Control::MoveSelectedTracks(_)
                if !model.editable_arrangement
                    || model.active_arrangement_track().is_none()
                    || model.view_mode() == TimelineViewMode::PackedLanes =>
            {
                Disabled
            }
            Control::SelectedTrackFlag(button) if model.all_flagged(button) => Active,
            Control::MoveSelectedTracks(direction)
                if model.workspace.is_none()
                    || crate::edit_history::ArrangementEdit::can_shift(
                        &model.arrangement,
                        |id| model.header_selected(id),
                        direction,
                    )
                    .is_err() =>
            {
                Disabled
            }
            Control::ProjectAction(crate::projects::MenuAction::Measure(kind))
                if model.workspace.is_none()
                    || (kind == "region" && model.selection.len() != 1) =>
            {
                Disabled
            }
            Control::MoveTrack
                if model.workspace.is_none()
                    || !model.editable_arrangement
                    || model
                        .active_arrangement_track()
                        .is_none_or(|t| t.state.locked) =>
            {
                Disabled
            }
            Control::TrimEdge(_) if model.selection.is_empty() => Disabled,
            Control::TrimEdge(_)
            | Control::DuplicateSelectedRegions
            | Control::DeleteSelectedRegions
                if !model.editable_arrangement
                    || model.arrangement.selection_locked(&model.selection, 0) =>
            {
                Disabled
            }
            Control::CopySelectedRegions
            | Control::DuplicateSelectedRegions
            | Control::DeleteSelectedRegions
                if model.workspace.is_none() || model.selection.is_empty() =>
            {
                Disabled
            }
            Control::SelectAllRegions if !model.editable_arrangement => Disabled,
            Control::CopyCycleRange | Control::SelectRegionsInCycle
                if model.workspace.is_none()
                    || !model.editable_arrangement
                    || model.cycle_range.is_none() =>
            {
                Disabled
            }
            Control::PasteAtPlayhead
                if !model
                    .workspace
                    .as_ref()
                    .is_some_and(|w| w.lock().unwrap().time_range_clipboard.is_some()) =>
            {
                Disabled
            }
            Control::SetCycleToSelectedRegions if model.selection.is_empty() => Disabled,
            Control::History(direction) if !model.history_available(direction) => Disabled,
            Control::Zoom(action)
                if !self.zoom.can_adjust(action, model.index.duration_in_frames) =>
            {
                Disabled
            }
            Control::ToggleSelectedTrackHeight if model.selected_row().is_none() => Disabled,
            Control::ToggleSelectedTrackHeight if model.state.selected_track_height_expanded => {
                Active
            }
            Control::ToggleTrackWaveformDisplayNormalization
                if model.state.track_waveform_display_normalized =>
            {
                Active
            }
            Control::ProjectAction(crate::projects::MenuAction::Preview(mode)) => {
                use crate::projects::PreviewMode;
                let current = if !model.state.mix_visualizer {
                    PreviewMode::Picture
                } else if model.state.string_style {
                    PreviewMode::Strings
                } else {
                    PreviewMode::Rings
                };
                if model.workspace.is_none() || model.file_menu || self.sample_editor_expanded {
                    Disabled
                } else if mode == current {
                    Active
                } else {
                    Normal
                }
            }
            Control::ToggleEnergy if model.state.energy_visible => Active,
            Control::ToggleHarmony if model.state.harmonic_visible => Active,
            Control::ToggleArrangeOverview if model.state.overview_visible => Active,
            Control::ArrangeOverviewStyle(s) if model.state.overview_style == s => Active,
            Control::FollowPlayhead if model.state.follow_playhead => Active,
            Control::LaneView(mode) if mode == model.view().kind => Active,
            _ => Normal,
        }
    }
    pub(crate) fn toolbar(&self) -> impl Iterator<Item = (Control, &'static str, Rect)> + '_ {
        toolbar_buttons(
            self.transport.width(),
            self.transport.bottom,
            self.native_arrange_menus,
        )
        .filter(|_| !self.portrait)
        .map(|(c, label, rect)| (c, label, rect.with_offset((self.timeline.left, 0.))))
    }

    pub(crate) fn agent_panel(&self) -> Option<Rect> {
        (!self.portrait && self.agent_left < self.window_width)
            .then(|| Rect::from_ltrb(self.agent_left, 0., self.window_width, self.timeline.bottom))
    }
    fn panel_buttons(&self, model: &Studio) -> impl Iterator<Item = (Control, &'static str, Rect)> {
        let (left, y) = self.view_button_geometry(model);
        [
            (Control::ProjectMedia, "Media"),
            (Control::ToggleTrackHeaders, "Track Headers"),
            (Control::ToggleInspector, "Inspector"),
            (Control::AgentPane, "Agent"),
        ]
        .into_iter()
        .enumerate()
        .filter(|_| !self.portrait)
        .map(move |(i, (c, l))| {
            let stride = self.panel_button_stride();
            let (x, y) = if self.media_chat_in_transport() {
                match c {
                    Control::ProjectMedia | Control::AgentPane => {
                        let n = if c == Control::ProjectMedia { 2. } else { 1. };
                        (
                            self.buttons()[3].1.left - n * stride,
                            self.transport.center_y() - 14.,
                        )
                    }
                    _ => (left + (i - 1) as f32 * stride, y),
                }
            } else {
                (left + i as f32 * stride, y)
            };
            (c, l, Rect::from_xywh(x, y, stride.min(28.), 28.))
        })
    }
    pub(crate) fn toolbar_focus_order(&self, m: &Studio) -> Vec<Control> {
        self.panel_buttons(m)
            .filter(|(c, _, _)| self.text_button_state(*c, m) != TextButtonState::Disabled)
            .map(|(c, _, _)| c)
            .chain(self.lane_buttons(m).map(|(v, _, _)| Control::LaneView(v)))
            .chain([Control::Cycle, Control::Focus, Control::Fullscreen])
            .chain(self.toolbar().filter_map(|(c, _, _)| {
                matches!(c, Control::ArrangeMenu(_) | Control::SnapPlayhead).then_some(c)
            }))
            .collect()
    }
    fn panel_button_stride(&self) -> f32 {
        if self.transport.width() < 300. {
            24.
        } else {
            36.
        }
    }

    fn media_chat_in_transport(&self) -> bool {
        let buttons = self.buttons();
        self.native_arrange_menus
            && buttons[3].1.left - 2. * self.panel_button_stride() >= buttons[2].1.right + 4.
    }

    fn panel_buttons_width(&self) -> f32 {
        if self.portrait {
            0.
        } else {
            (if self.media_chat_in_transport() {
                2.
            } else {
                4.
            }) * self.panel_button_stride()
        }
    }

    fn view_button_geometry(&self, model: &Studio) -> (f32, f32) {
        let panels = self.panel_buttons_width();
        let width = panels
            + model
                .views
                .iter()
                .filter(|_| model.has_custom_lanes())
                .count() as f32
                * transport_buttons::VIEW_TAB_WIDTH
            + if model.has_custom_lanes() {
                6. // TabsList has 3pt padding on both sides
            } else {
                0.
            };
        let narrow = self.native_arrange_menus || self.transport.width() < 1100.;
        let right = if self.native_arrange_menus {
            self.transport.right - MARGIN
        } else if narrow {
            self.transport.right - 6.
        } else {
            self.buttons()[3].1.left - 8.
        };
        let y = if self.portrait {
            self.stage.top + 8.
        } else if self.native_arrange_menus {
            self.transport.bottom + ARRANGE_TOOLBAR_PADDING
        } else if narrow {
            self.transport.bottom + 2.
        } else {
            self.transport.center_y() - 14.
        };
        (right - width, y)
    }
    fn lane_buttons<'a>(
        &self,
        model: &'a Studio,
    ) -> impl Iterator<Item = (TimelineViewMode, &'static str, Rect)> + 'a {
        let (left, y) = self.view_button_geometry(model);
        let mut left = left + 3. + self.panel_buttons_width();
        model
            .views
            .iter()
            .filter(|_| model.has_custom_lanes())
            .map(move |view| {
                let width = transport_buttons::VIEW_TAB_WIDTH;
                let rect = Rect::from_xywh(left, y + 1.5, width, 25.);
                left += width;
                (
                    view.kind,
                    transport_buttons::label(Control::LaneView(view.kind)).unwrap(),
                    rect,
                )
            })
    }

    /// The translation that moves the whole panel off its edge of the window, so the
    /// studio can slide away as the focus view takes over.
    pub fn closed_offset(&self) -> (f32, f32) {
        if self.portrait {
            (-self.timeline.right, 0.)
        } else {
            (0., self.timeline.bottom - self.timeline.top)
        }
    }

    pub fn time_axis(&self, point: Point) -> f32 {
        if self.portrait { point.y } else { point.x }
    }

    fn time_bounds(&self) -> (f32, f32) {
        let track = self.tracks();
        if self.portrait {
            (track.top, track.height())
        } else {
            (track.left, track.width())
        }
    }

    pub fn seconds_delta(&self, dx: f32, model: &Studio) -> f64 {
        f64::from(dx / self.time_bounds().1 * self.zoom.span)
            * model.index.duration_in_frames as f64
            / model.index.fps as f64
    }

    pub(crate) fn trim_edge(&self, model: &Studio, row: usize, col: usize, x: f32) -> Option<bool> {
        let bounds = self.clip_bounds(model.lanes().get(row)?.clips.get(col)?, model, 0.);
        let width = bounds.end - bounds.start;
        if width < 8. || !model.editable_arrangement {
            return None;
        }
        let edge = (width / 4.).min(7.);
        if x - bounds.start <= edge {
            Some(true)
        } else if bounds.end - x <= edge {
            Some(false)
        } else {
            None
        }
    }

    fn clip_bounds(&self, clip: &Clip, model: &Studio, shift: f64) -> Range<f32> {
        let duration = model.index.duration_in_frames;
        if let Some(region) = &clip.region {
            let seconds = duration as f64 / model.index.fps as f64;
            let (left, width) = self.time_bounds();
            let x = |t: f64| {
                left + width * (((t + shift) / seconds) as f32 - self.zoom.start) / self.zoom.span
            };
            return x(region.seconds.start)..x(region.seconds.end);
        }
        self.frame_position(clip.frames.start, duration)
            ..self.frame_position(clip.frames.end, duration)
    }

    fn seconds_position(&self, seconds: f64, model: &Studio) -> f32 {
        let (start, length) = self.time_bounds();
        start
            + length * ((seconds / model.duration_seconds()) as f32 - self.zoom.start)
                / self.zoom.span
    }

    pub fn effective_snap(&self, model: &Studio) -> fframes::SnapDivision {
        use fframes::SnapDivision::*;
        if model.snap != Adaptive {
            return model.snap;
        }
        let Some(grid) = model.arrangement.music else {
            return Off;
        };
        let pixels_per_second = f64::from(self.time_bounds().1)
            / (model.duration_seconds() * f64::from(self.zoom.span));
        [ThirtySecond, Sixteenth, Eighth, Beat, Bar]
            .into_iter()
            .filter(|&d| grid.division(d).unwrap() * pixels_per_second >= 14.)
            .min_by(|&a, &b| {
                grid.division(a)
                    .unwrap()
                    .total_cmp(&grid.division(b).unwrap())
            })
            .unwrap_or(Bar)
    }
    pub fn scroll_zoom_anchor(&self, point: Point) -> Option<f32> {
        let tracks = self.tracks();
        (!self.portrait && tracks.contains(point)).then(|| (point.x - tracks.left) / tracks.width())
    }

    pub fn pointer_seconds(&self, point: Point, model: &Studio) -> f64 {
        let (left, width) = self.time_bounds();
        let fraction = (self.time_axis(point) - left) / width.max(1.);
        (f64::from(self.zoom.start + fraction * self.zoom.span) * model.duration_seconds())
            .clamp(0., model.duration_seconds())
    }

    fn playhead_snap_division(&self, model: &Studio) -> fframes::SnapDivision {
        if model.state.snap_playhead && model.arrangement.music.is_some() {
            self.effective_snap(model)
        } else {
            fframes::SnapDivision::Off
        }
    }

    pub(crate) fn pointer_seek_seconds(&self, point: Point, model: &Studio) -> f64 {
        let seconds = self.pointer_seconds(point, model);
        model
            .snap_time(seconds, self.playhead_snap_division(model))
            .clamp(0., model.duration_seconds())
    }

    /// A scrub can land between video frames when snapping to musical time.
    pub(crate) fn scrub_position(&self, point: Point, model: &Studio) -> f64 {
        let duration = model.index.duration_in_frames;
        if self.playhead_snap_division(model) == fframes::SnapDivision::Off {
            self.frame_at(self.time_axis(point), duration) as f64
        } else {
            (self.pointer_seek_seconds(point, model) * model.index.fps as f64)
                .min(duration.saturating_sub(1) as f64)
        }
    }

    fn musical_ticks(
        &self,
        model: &Studio,
        grid: fframes::MusicalGrid,
    ) -> Vec<(f32, String, bool)> {
        let (_, pixels) = self.time_bounds();
        let duration = model.duration_seconds();
        let start = duration * f64::from(self.zoom.start);
        let span = duration * f64::from(self.zoom.span);
        let per_second = f64::from(pixels.max(1.)) / span;
        let mut stride = grid.bar();
        while stride * per_second < 64. {
            stride *= 2.;
        }
        let beat_visible = grid.beat() * per_second >= 12.;
        let step = if beat_visible { grid.beat() } else { stride };
        let mut ticks = Vec::new();
        for i in (start / step).ceil() as u64..=((start + span).min(duration) / step).floor() as u64
        {
            let t = i as f64 * step;
            let pos = grid.position(t);
            let label = if pos.beat == 1
                && (pos.bar - 1).is_multiple_of((stride / grid.bar()).round() as u64)
            {
                pos.bar.to_string()
            } else if step * per_second >= 64. {
                format!("{}.{}", pos.bar, pos.beat)
            } else {
                String::new()
            };
            let accent = pos.beat == 1
                || (grid.denominator == 8
                    && matches!(grid.numerator, 6 | 12)
                    && (pos.beat - 1) % 3 == 0);
            ticks.push((self.seconds_position(t, model), label, accent));
        }
        // Show the selected subdivision only when individual marks are distinguishable.
        let sub = grid
            .division(self.effective_snap(model))
            .unwrap_or(grid.quarter() / 4.);
        if sub < grid.beat() && sub * per_second >= 8. {
            for bar in
                (start / grid.bar()).floor() as u64..=((start + span) / grid.bar()).floor() as u64
            {
                let base = bar as f64 * grid.bar();
                for n in 1..(grid.bar() / sub).ceil() as u64 {
                    let t = base + n as f64 * sub;
                    if t >= start
                        && t <= (start + span).min(duration)
                        && ((t / grid.beat()).round() - t / grid.beat()).abs() > 1e-7
                    {
                        ticks.push((self.seconds_position(t, model), String::new(), false));
                    }
                }
            }
        }
        ticks
    }

    fn frame_position(&self, frame: usize, duration: usize) -> f32 {
        let (start, length) = self.time_bounds();
        start
            + length
                * ((frame.min(duration) as f32 / duration.max(1) as f32 - self.zoom.start)
                    / self.zoom.span)
    }

    pub fn frame_at(&self, position: f32, duration: usize) -> usize {
        let (start, length) = self.time_bounds();
        let fraction = ((position - start) / length).clamp(0., 1.);
        (((self.zoom.start + fraction * self.zoom.span) * duration as f32).floor() as usize)
            .min(duration.saturating_sub(1))
    }

    fn marquee_rect(&self, gesture: &RegionMarquee) -> Rect {
        let tracks = self.tracks();
        let top = tracks.top + RULER + SCENE_HEIGHT + self.film_height + self.energy_height + 6.;
        let x = gesture.end.x.clamp(tracks.left, tracks.right);
        let y = gesture.end.y.clamp(top.min(tracks.bottom), tracks.bottom);
        Rect::from_ltrb(
            x.min(gesture.origin.x),
            y.min(gesture.origin.y),
            x.max(gesture.origin.x),
            y.max(gesture.origin.y),
        )
    }

    pub fn marquee_selection(
        &self,
        model: &Studio,
        gesture: &RegionMarquee,
    ) -> std::collections::BTreeSet<String> {
        let rect = self.marquee_rect(gesture);
        let mut ids = if gesture.additive {
            model.selection.clone()
        } else {
            Default::default()
        };
        for (row, top, height) in self.visible_rows(model, model.state.scroll.audio) {
            if rect.bottom < top || rect.top > top + height - 3. {
                continue;
            }
            for clip in &model.lanes()[row].clips {
                if let Some(region) = &clip.region {
                    let bounds = self.clip_bounds(clip, model, 0.);
                    if bounds.start <= rect.right && bounds.end >= rect.left {
                        ids.insert(region.id.clone());
                    }
                }
            }
        }
        ids
    }

    fn report_panel(&self, body: &str) -> Rect {
        let width = self.stage.right.min(self.timeline.right).max(180.);
        let w = (width - 20.).min(460.);
        let h = (body.lines().count() as f32 * 19. + 60.).min(self.timeline.bottom - 24.);
        Rect::from_xywh((width - w) / 2., 12., w, h)
    }
    pub fn hit(&self, point: Point, model: &Studio) -> Option<Control> {
        if model.report.show {
            let (_, body) = crate::projects::measurements::display(&model.report.state);
            let panel = self.report_panel(&body);
            if panel.contains(point) {
                return Some(
                    if point.y < panel.top + 40. && point.x > panel.right - 80. {
                        Control::ProjectAction(crate::projects::MenuAction::Measure("cancel"))
                    } else {
                        Control::Bar
                    },
                );
            }
        }
        if !model.file_menu
            && self.media_panel().is_some_and(|r| {
                (point.x - r.right).abs() <= 3. && point.y >= r.top && point.y < r.bottom
            })
        {
            return Some(Control::LibraryDivider);
        }
        if !model.file_menu && !self.sample_editor_expanded && self.harmonic_height > 0. {
            let strip = self.lower_editor_strip();
            if Rect::from_ltrb(strip.left, strip.top - 12., strip.right, strip.top + 4.)
                .contains(point)
            {
                return Some(Control::HarmonyDivider);
            }
        }
        if let Some(control) = self.project_hit(point, model) {
            return Some(control);
        }
        if self.sample_editor_expanded && self.lower_editor_panel().contains(point) {
            return Some(Control::Bar);
        }
        if let Some(control) = self.media_hit(point, model) {
            return Some(control);
        }
        if self.agent_panel().is_some_and(|r| r.contains(point)) {
            return Some(Control::Bar);
        }
        if let Some(panel) = self.inspector() {
            if point.y >= panel.top && (point.x - panel.left).abs() <= 5. {
                return Some(Control::InspectorDivider);
            }
            if panel.contains(point) {
                if let Some(h) = Self::track_header(model, panel)
                    && (h.top..h.top + 24.).contains(&point.y)
                {
                    return Some(Control::TrackName);
                }
                for (k, _, _, r) in Self::mixer_rows(model, panel) {
                    if r.contains(point) {
                        return Some(Control::MixerField(k));
                    }
                }
                let panel = Self::inspector_body(model, panel);
                if point.y < panel.top {
                    return Some(Control::Bar);
                }
                if let Some(id) = &model.selected_section {
                    let y = point.y - panel.top;
                    return Some(if (28.0..52.).contains(&y) {
                        Control::SectionName
                    } else if (56.0..80.).contains(&y)
                        && model
                            .arrangement
                            .sections
                            .first()
                            .is_some_and(|s| &s.id != id)
                    {
                        Control::SectionStart
                    } else {
                        Control::Bar
                    });
                }
                let content = self.inspector_content(model, panel);
                if model.workspace.is_some()
                    && model.selection.len() == 1
                    && model.view().kind != TimelineViewMode::PackedLanes
                    && Self::editor_button(content).contains(point)
                {
                    return Some(Control::ProjectAction(
                        crate::projects::MenuAction::RegionStage,
                    ));
                }
                if model.view().kind == TimelineViewMode::PackedLanes
                    || model.arrangement.selection_locked(&model.selection, 0)
                {
                    return Some(Control::Bar);
                }
                if !model.selection.is_empty() {
                    let y = point.y - content.top - Self::PROPERTY_TOP;
                    if y >= 0. {
                        let i = (y / Self::PROPERTY_HEIGHT) as usize;
                        if model
                            .property_rows()
                            .get(i)
                            .is_some_and(|r| r.property.is_some())
                            && Self::property_rect(content, i).contains(point)
                        {
                            return Some(Control::RegionProperty(i));
                        }
                    }
                }
                return Some(
                    Self::gain_controls(content)
                        .into_iter()
                        .find(|(_, r)| !model.selection.is_empty() && r.contains(point))
                        .map_or(Control::Bar, |(c, _)| c),
                );
            }
        }
        if !self.portrait && (point.x < self.timeline.left || point.x >= self.timeline.right) {
            return None;
        }
        if let Some(control) = self.header_at(point, model, model.state.scroll.audio) {
            return Some(control);
        }
        if let Some((control, _, _)) = self.toolbar().find(|(_, _, r)| r.contains(point)) {
            return Some(self.text_button_state(control, model).hit(control));
        }
        if model.editable_arrangement {
            let (tempo, meter, _) = self.grid_fields(model);
            for (field, rect) in [(GridField::Tempo, tempo), (GridField::Meter, meter)] {
                if rect.contains(point) {
                    return Some(Control::GridField(field));
                }
            }
        }
        if let Some((control, _, _)) = self
            .panel_buttons(model)
            .find(|(_, _, r)| r.contains(point))
        {
            return Some(self.text_button_state(control, model).hit(control));
        }
        if let Some((kind, _, _)) = self
            .lane_buttons(model)
            .find(|(_, _, rect)| rect.contains(point))
        {
            return Some(Control::LaneView(kind));
        }
        if !self.portrait && (point.y - self.stage.bottom).abs() <= 6. {
            return Some(Control::PreviewTimelineDivider);
        }
        if let Some((control, _)) = self.buttons().into_iter().find(|(_, r)| r.contains(point)) {
            return Some(control);
        }
        let tracks = self.tracks();
        if let Some(c) = self.energy_hit(point) {
            return Some(c);
        }
        if self.harmonic_height > 0. && point.y >= self.harmony_top() - 4. {
            return Some(Control::Bar);
        }
        if self.track_headers_visible()
            && point.y >= tracks.top + RULER
            && (point.x - tracks.left).abs() <= 5.
            && (tracks.top..=tracks.bottom).contains(&point.y)
        {
            return Some(Control::TrackHeaderDivider);
        }
        if !self.portrait
            && point.x < tracks.left - 5.
            && (tracks.top + RULER..tracks.top + RULER + SCENE_HEIGHT).contains(&point.y)
            && !model.video_scenes.is_empty()
            && !model.arrangement.sections.is_empty()
        {
            return Some(Control::MarkerSource);
        }
        if tracks.contains(point) {
            if self.overview_visible
                && model.state.overview_style == crate::session::OverviewStyle::Strings
                && let Some(i) = self
                    .overview_strings
                    .borrow()
                    .iter()
                    .find(|(r, _)| r.contains(point))
                    .and_then(|(tile, hits)| {
                        if Some(*tile) == self.live_overview_tile {
                            self.live_overview_hits.nearest(point.x, point.y)
                        } else {
                            hits.nearest(point.x, point.y)
                        }
                    })
            {
                return Some(Control::TrackString(i));
            }
            if !self.portrait && point.y < tracks.top + RULER {
                let mut mode = CycleDragMode::Create;
                if let Some(range) = &model.cycle_range {
                    let left = self.seconds_position(range.start, model);
                    let right = self.seconds_position(range.end, model);
                    let inside = (left..right).contains(&point.x);
                    let reach = if inside {
                        ((right - left) * 0.27).min(6.)
                    } else {
                        6.
                    };
                    mode = if (point.x - left).abs() <= reach
                        && (point.x - left).abs() <= (point.x - right).abs()
                    {
                        CycleDragMode::In
                    } else if (point.x - right).abs() <= reach {
                        CycleDragMode::Out
                    } else if inside {
                        CycleDragMode::Move
                    } else {
                        CycleDragMode::Create
                    };
                }
                return Some(Control::CycleRuler(mode));
            }
            let in_scenes = if self.portrait {
                self.portrait_columns().1.contains(point)
            } else {
                (tracks.top + RULER..tracks.top + RULER + SCENE_HEIGHT).contains(&point.y)
            };
            if !self.portrait && model.view().kind == TimelineViewMode::Regions {
                for (row, top, height) in self.visible_rows(model, model.state.scroll.audio) {
                    if !(top..top + height - 3.).contains(&point.y) {
                        continue;
                    }
                    for (col, clip) in model.lanes()[row].clips.iter().enumerate().rev() {
                        if clip.region.is_some()
                            && self.clip_bounds(clip, model, 0.).contains(&point.x)
                        {
                            return Some(Control::Region(row, col));
                        }
                    }
                }
                if !model.arrangement.tracks.is_empty()
                    && point.y
                        >= tracks.top
                            + RULER
                            + SCENE_HEIGHT
                            + self.film_height
                            + self.energy_height
                            + 6.
                {
                    return Some(Control::RegionMarquee);
                }
            }
            if in_scenes && !model.show_video_scenes && !model.arrangement.sections.is_empty() {
                let pos = self.time_axis(point);
                let index = model
                    .arrangement
                    .sections
                    .partition_point(|s| self.seconds_position(s.start, model) <= pos);
                return Some(Control::Section(index.saturating_sub(1)));
            }
            if in_scenes {
                let frame = self.frame_at(self.time_axis(point), model.index.duration_in_frames);
                if let Some(scene) = model.index.scenes_at(frame).last() {
                    return Some(Control::Scene(scene.frames.start));
                }
            }
            if !self.portrait
                && point.y
                    >= tracks.top
                        + RULER
                        + SCENE_HEIGHT
                        + self.film_height
                        + self.energy_height
                        + 6.
            {
                return Some(Control::ArrangeSeek);
            }
            return Some(Control::Timeline);
        }
        (!self.stage.contains(point)).then_some(Control::Bar)
    }

    /// Plain scrolling uses system scroll deltas, independently of zoom gestures.
    pub fn scroll(
        &self,
        model: &Studio,
        point: Point,
        dx: f32,
        dy: f32,
        lines: bool,
    ) -> (StudioScroll, TimelineViewport) {
        let mut scroll = model.state.scroll;
        let mut viewport = model.state.viewport;
        let tracks = self.tracks();
        let mut rows_and_headers = tracks;
        if !self.portrait {
            rows_and_headers.left = self.timeline.left;
        }
        if rows_and_headers.contains(point) {
            let max = if self.portrait {
                model.audio_rows().saturating_sub(self.audio_slots)
            } else {
                self.max_scroll(model)
            };
            scroll.advance_rows(if lines { -dy } else { -dy / self.zoom.lane }, max);
            if !self.portrait && tracks.contains(point) {
                let pixels = if lines { dx * self.zoom.lane } else { dx };
                viewport.start = (viewport.start - pixels * viewport.span / tracks.width().max(1.))
                    .clamp(0., 1. - viewport.span);
            }
        }
        (scroll, viewport)
    }

    pub fn focus_hit(&self, point: Point) -> bool {
        self.restore.contains(point)
    }

    /// The pill that brings the studio back, shown with the focus dock: `reveal` fades it
    /// with the dock, `hover` lights it.
    pub fn draw_restore(&self, canvas: &Canvas, controls: &Controls, hover: f32, reveal: f32) {
        if reveal <= 0. {
            return;
        }
        let ui = Ink::new(canvas, controls);
        ui.round(
            self.restore,
            fade(crate::controls::mix(SURFACE, LINE, hover), reveal),
            7.,
        );
        ui.text(
            "Studio  ·  T",
            self.restore.left + 13.,
            30.,
            13.,
            fade(TEXT, reveal),
            true,
        );
    }

    pub fn draw(
        &mut self,
        canvas: &Canvas,
        controls: &Controls,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
    ) {
        let ui = Ink::new(canvas, controls);
        if model.file_menu && model.workspace.is_some() {
            self.draw_project_menu(&ui, model, state.hovered);
            return;
        }
        if self.sample_editor_expanded {
            if let Some(panel) = self.agent_panel() {
                ui.fill(panel, SURFACE);
            }
            self.draw_sample_stage(&ui, &model.sample_stage, model.sample_settings_open());
            self.draw_project_menu(&ui, model, state.hovered);
            return;
        }
        self.draw_cached_timeline(&ui, state, model, scroll);
        self.energy_tooltip(&ui, model);
        if model.sample_stage.open {
            self.draw_sample_stage(&ui, &model.sample_stage, model.sample_settings_open());
        } else {
            self.draw_harmony(&ui, model, state);
        }
        self.draw_live_strings(
            &ui,
            model,
            state.frame as f64 / state.fps.max(1) as f64,
            state.playing,
        );
        if !self.portrait
            && model
                .cycle_drag
                .as_ref()
                .is_some_and(|drag| drag.pending.is_some())
        {
            self.draw_cycle_ruler(
                &ui,
                state,
                model,
                model.cycle_drag.as_ref().and_then(|g| g.pending.as_ref()),
            );
        }
        if let Some(r) = self.agent_panel() {
            ui.fill(r, SURFACE);
            ui.fill(Rect::from_xywh(r.left, r.top, 1., r.height()), LINE);
        }
        if model.state.overview_style == crate::session::OverviewStyle::VideoFrames {
            self.draw_arriving_thumbnails(&ui, state, model);
        }
        self.draw_scene_hover(&ui, state, model);
        if self.portrait
            && model.view().kind == TimelineViewMode::Regions
            && state.hovered == Some(Control::Timeline)
            && let Some(point) = state.portrait_pointer
        {
            let (_, scenes, mut audio) = self.portrait_columns();
            if model.index.scenes.is_empty() {
                audio.left = scenes.left;
            }
            let width = audio.width() / self.audio_slots.max(1) as f32;
            if audio.contains(point) && width > 0. {
                let column = ((point.x - audio.left) / width) as usize;
                let first = scroll
                    .audio
                    .min(model.audio_rows().saturating_sub(self.audio_slots));
                if let Some(lane) = model.lanes().get(first + column) {
                    let x = audio.left + width * column as f32;
                    for clip in lane.clips.iter().rev() {
                        let r = Rect::from_ltrb(
                            x,
                            self.frame_position(clip.frames.start, state.duration_in_frames),
                            x + width - 3.,
                            self.frame_position(clip.frames.end, state.duration_in_frames),
                        );
                        if r.contains(point)
                            && let Some(region) = &clip.region
                        {
                            if !model.selection.contains(&region.id)
                                && let Some(visible) = visible_part(r, self.tracks())
                            {
                                region.mix.readout(&ui, r, visible, true);
                            }
                            break;
                        }
                    }
                }
            }
        }
        if model.view().kind == TimelineViewMode::Regions
            && let Some(Control::Region(row, col)) = state.hovered
            && let Some(clip) = model.lanes().get(row).and_then(|l| l.clips.get(col))
            && let Some(region) = &clip.region
            && !model.selection.contains(&region.id)
            && let Some((_, top, h)) = self
                .visible_rows(model, scroll.audio)
                .find(|(i, _, _)| *i == row)
            && !self.portrait
        {
            let bounds = self.clip_bounds(clip, model, 0.);
            let full = Rect::from_ltrb(bounds.start, top, bounds.end, top + h - 3.);
            if let Some(r) = visible_part(full, self.tracks()) {
                region.mix.readout(&ui, full, r, false);
            }
        }
        self.draw_project_media(&ui, model);
        if let Some(panel) = self.inspector() {
            canvas.save();
            canvas.clip_rect(panel, None, false);
            if model.inspector_web_geometry.is_some() {
                ui.fill(panel, SURFACE);
                ui.fill(Rect::from_xywh(panel.left, 0., 1., panel.height()), LINE);
            } else {
                self.draw_inspector(&ui, model, panel);
            }
            canvas.restore();
        }
        self.draw_transport(&ui, controls, state, model);
        self.draw_playhead(&ui, state);
        let region_panel = self
            .inspector()
            .map(|p| Self::inspector_body(model, p))
            .filter(|_| model.view().kind != TimelineViewMode::PackedLanes);
        if let (Some(panel), Some(input)) = (region_panel, model.gain_input.as_ref()) {
            let value = Self::gain_controls(self.inspector_content(model, panel))[1].1;
            canvas.save();
            canvas.clip_rect(panel, None, false);
            ui.round(value, AUDIO, 4.);
            ui.clipped_text(
                &format!("{input}│"),
                value,
                value.top + 16.,
                12.,
                TEXT,
                true,
            );
            canvas.restore();
        }
        if let (Some(panel), Some((i, input))) = (region_panel, model.property_input.as_ref()) {
            let rect = Self::property_rect(self.inspector_content(model, panel), *i);
            canvas.save();
            canvas.clip_rect(
                Rect::from_ltrb(panel.left, panel.top, panel.right, panel.bottom),
                None,
                false,
            );
            ui.round(rect, AUDIO, 4.);
            ui.clipped_text(&format!("{input}│"), rect, rect.top + 16., 12., TEXT, true);
            canvas.restore();
        }
        if let Some(gesture) = model.marquee.as_ref().filter(|g| g.active) {
            let rect = self.marquee_rect(gesture);
            ui.fill(rect, TEXT.with_a(32));
            let mut border = Ink::paint(TEXT.with_a(190));
            border.set_style(fframes_skia_renderer::skia_safe::paint::Style::Stroke);
            border.set_stroke_width(1.);
            canvas.draw_rect(rect, &border);
        }
        self.draw_project_menu(&ui, model, state.hovered);
        if let Some(r) = self.media_panel() {
            ui.fill(
                Rect::from_xywh(r.right - 1., r.top, 1., r.height()),
                if state.hovered == Some(Control::LibraryDivider) {
                    QUIET
                } else {
                    LINE
                },
            );
        }
        if let Some((message, _)) = &model.roll_notice {
            let font = ui.medium.with_size(12.).unwrap();
            let tracks = self.tracks();
            let space = tracks.right - self.timeline.left - 40.;
            let measure = |text: &str| font.measure_str(text, None).0;
            let label = project_menu::fit_pool_label(message, space, measure);
            if !label.is_empty() {
                let width = measure(&label) + 24.;
                let panel = Rect::from_xywh(
                    (self.timeline.left + tracks.right - width) / 2.,
                    tracks.top + 8.,
                    width,
                    32.,
                );
                ui.round(panel, LINE, 7.);
                ui.round(panel.with_inset((1., 1.)), SURFACE, 6.);
                ui.text(&label, panel.left + 12., panel.top + 20., 12., TEXT, true);
            }
        }
        if model.report.show {
            let (title, body) = crate::projects::measurements::display(&model.report.state);
            let panel = self.report_panel(&body);
            ui.round(panel, LINE, 10.);
            ui.round(panel.with_inset((1., 1.)), SURFACE, 9.);
            ui.text(title, panel.left + 14., panel.top + 25., 14., TEXT, true);
            ui.text(
                if model.report.busy() {
                    "Cancel"
                } else {
                    "Close"
                },
                panel.right - 61.,
                panel.top + 25.,
                12.,
                TEXT,
                true,
            );
            canvas.save();
            canvas.clip_rect(panel.with_inset((14., 6.)), None, false);
            for (i, line) in body.lines().enumerate() {
                ui.text(
                    line,
                    panel.left + 14.,
                    panel.top + 50. + 19. * i as f32,
                    13.,
                    QUIET,
                    false,
                )
            }
            // Draw fixed columns so that quiet steps and accents stay aligned on every font.
            if let Some(steps) = model.report.state["report"]["accent"].as_array() {
                let columns =
                    crate::projects::measurements::grid_columns(&model.report.state["report"]);
                let stride = (panel.width() - 80.) / (columns as f32 + 1.5);
                for (i, step) in steps.iter().enumerate() {
                    let col = i % columns;
                    let x = panel.left
                        + 60.
                        + (col as f32 + (col / (columns / 4)) as f32 * 0.5) * stride;
                    let y = panel.top + 107. + (i / columns) as f32 * 19.;
                    let v = step.as_f64().unwrap_or_default().clamp(0., 1.) as f32;
                    if v > 0. {
                        let h = (v * 14.).max(2.);
                        ui.fill(Rect::from_xywh(x, y - h, stride * 0.8, h), TEXT);
                    } else {
                        ui.fill(Rect::from_xywh(x + stride * 0.4, y - 2., 2., 2.), QUIET);
                    }
                }
            }
            canvas.restore();
        }
    }

    pub fn thumbnail_tier(&self, studio: &Studio, scale: f32) -> u8 {
        let n = studio.thumbnails.len() as f32;
        if !self.overview_visible
            || studio.state.overview_style != crate::session::OverviewStyle::VideoFrames
            || n == 0.
        {
            return 0;
        }
        let (w, h) = if self.portrait {
            let film = self.portrait_columns().0;
            (film.width(), film.height() / n)
        } else {
            (self.tracks().width() / self.zoom.span / n, self.film_height)
        };
        if w <= 0. || h <= 0. {
            return 0;
        }
        // The filmstrip draws aspect-fill, so both tile dimensions must be covered.
        let aspect = studio.video_aspect;
        let unit_h = 54f32.min(96. / aspect);
        ((w / aspect).max(h) * scale / unit_h).ceil().clamp(1., 4.) as u8
    }

    /// The rectangle of every thumbnail slot and the rounded strip that clips them.
    fn thumbnail_slots(&self, count: usize) -> Option<(RRect, Vec<Rect>)> {
        if !self.overview_visible || count == 0 {
            return None;
        }
        let track = self.tracks();
        if self.portrait {
            let film = self.portrait_columns().0;
            let h = film.height() / count as f32;
            let slots = (0..count)
                .map(|i| Rect::from_xywh(film.left, film.top + i as f32 * h, film.width(), h))
                .collect();
            return Some((RRect::new_rect_xy(film, 4., 4.), slots));
        }
        if self.film_height <= 0. {
            return None;
        }
        let strip_top = track.top + RULER + SCENE_HEIGHT;
        let strip = Rect::from_ltrb(
            track.left,
            strip_top,
            track.right,
            strip_top + self.film_height,
        );
        let w = strip.width() / self.zoom.span / count as f32;
        let slots = (0..count)
            .map(|i| {
                Rect::from_xywh(
                    self.frame_position(i, count),
                    strip.top,
                    w,
                    self.film_height,
                )
            })
            .collect();
        Some((RRect::new_rect_xy(strip, 5., 5.), slots))
    }

    /// A thumbnail that just arrived is still covered by the strip's own color, which
    /// clears over the fade: the picture resolves instead of popping in.
    fn draw_arriving_thumbnails(&self, ui: &Ink<'_>, state: &ControlsState, model: &Studio) {
        let arriving: Vec<(usize, f32)> = model.thumbnail_presence(state).collect();
        if arriving.is_empty() {
            return;
        }
        let Some((clip, slots)) = self.thumbnail_slots(model.thumbnails.len()) else {
            return;
        };
        let canvas = ui.canvas;
        canvas.save();
        canvas.clip_rrect(clip, None, true);
        for (slot, presence) in arriving {
            ui.fill(slots[slot], fade(CANVAS, 1. - presence));
        }
        canvas.restore();
    }

    /// The scene under the pointer is lit a step above its band, around the film strip.
    fn draw_scene_hover(&self, ui: &Ink<'_>, state: &ControlsState, model: &Studio) {
        let Some((start, lit)) = state.motion.scene else {
            return;
        };
        let Some(scene) = model
            .index
            .scenes
            .iter()
            .find(|scene| scene.frames.start == start)
        else {
            return;
        };
        let duration = state.duration_in_frames;
        let color = fade(
            SCENE_COLORS[scene.index % SCENE_COLORS.len()].with_a(26),
            lit,
        );
        let track = self.tracks();
        if self.portrait {
            let scenes = self.portrait_columns().1;
            let top = self.frame_position(scene.frames.start, duration);
            let bottom = self.frame_position(scene.frames.end, duration);
            ui.fill(
                Rect::from_ltrb(scenes.left, top, scenes.right, (bottom - 1.).max(top)),
                color,
            );
            return;
        }
        let left = self
            .frame_position(scene.frames.start, duration)
            .max(track.left);
        let right = self
            .frame_position(scene.frames.end, duration)
            .min(track.right);
        if right <= left {
            return;
        }
        let scene_top = track.top + RULER;
        let use_sections = !model.show_video_scenes && !model.arrangement.sections.is_empty();
        ui.clipped_text(
            if use_sections { "Sections" } else { "Scenes" },
            Rect::from_ltrb(
                self.timeline.left + MARGIN,
                scene_top,
                track.left - 4.,
                scene_top + SCENE_HEIGHT,
            ),
            scene_top + 16.,
            11.,
            QUIET,
            false,
        );
        let strip_top = scene_top + SCENE_HEIGHT;
        ui.fill(Rect::from_ltrb(left, scene_top, right, strip_top), color);
        ui.fill(
            Rect::from_ltrb(left, strip_top + self.film_height, right, track.bottom),
            color,
        );
    }

    pub(crate) fn tag_entry_contains(&self, point: Point) -> bool {
        self.transport.contains(point)
    }
    fn draw_transport(
        &self,
        ui: &Ink<'_>,
        controls: &Controls,
        state: &ControlsState,
        model: &Studio,
    ) {
        let canvas = ui.canvas;
        ui.fill(self.transport, SURFACE);
        ui.fill(
            Rect::from_xywh(
                self.transport.left,
                self.transport.top,
                self.transport.width(),
                1.,
            ),
            LINE,
        );
        if !self.portrait {
            ui.round(
                Rect::from_xywh(
                    self.transport.center_x() - 24.,
                    self.transport.top + 1.,
                    48.,
                    3.,
                ),
                QUIET,
                1.5,
            );
        }
        let buttons = self.buttons();
        let center = self.transport.center_y();
        let compact = self.transport.width() < 460.;
        let left = self.transport.left + if compact { 8. } else { MARGIN };
        let (tempo_rect, meter_rect, stacked) = self.grid_fields(model);
        let show_grid = model.editable_arrangement;
        let left = if show_grid && !stacked {
            meter_rect.right + 8.
        } else {
            left
        };
        let second_frame_row = self.portrait && !show_grid;
        let total = format_time(state.duration_in_frames, state.fps);
        let time = format_time(state.frame, state.fps);
        let size: f32 = if compact { 14. } else { 17. };
        let frame_size = (size * 0.74).min(if compact { 11. } else { 12. });
        let mut font = ui.medium.with_size(size).unwrap();
        let mut frame_font = ui.font.with_size(frame_size).unwrap();
        let mark_size = controls.frame_mark.root().intrinsic_size();
        let mark_aspect = mark_size.width / mark_size.height;
        let mark_height_ratio = 1.5;
        let inline_gap = if compact { 6. } else { 10. };
        let mut room = buttons[0].1.left - left - 6.;
        let mut readout_width = tabular_width(&font, &format!("{total} / {total}"));
        if !second_frame_row {
            room -= inline_gap + 2.;
            let mark_width = frame_font.metrics().1.cap_height * mark_height_ratio * mark_aspect;
            let last_frame = state.duration_in_frames.saturating_sub(1);
            readout_width += mark_width + tabular_width(&frame_font, &last_frame.to_string());
        }
        if readout_width > room {
            let scale = room / readout_width;
            font = font.with_size(size * scale).unwrap();
            frame_font = frame_font.with_size(frame_size * scale).unwrap();
        }
        let frame_height = frame_font.metrics().1.cap_height;
        let clock_height = font.metrics().1.cap_height;
        let second_row = if second_frame_row {
            4. + frame_height
        } else {
            0.
        };
        let baseline =
            center - if show_grid && stacked { 10. } else { 0. } + (clock_height - second_row) / 2.;
        let after_time = draw_tabular(
            canvas,
            &time,
            Point::new(left, baseline),
            &font,
            &Ink::paint(TEXT),
        );
        let after_clock = draw_tabular(
            canvas,
            &format!(" / {total}"),
            Point::new(after_time, baseline),
            &font,
            &Ink::paint(QUIET),
        );
        let frame_left = if second_frame_row {
            left
        } else {
            after_clock + inline_gap
        };
        let frame_baseline = baseline + second_row;
        let mark_height = frame_height * mark_height_ratio;
        let scale = mark_height / mark_size.height;
        canvas.save();
        canvas.translate((frame_left, frame_baseline - mark_height * 0.85));
        canvas.scale((scale, scale));
        controls.frame_mark.render(canvas);
        canvas.restore();
        draw_tabular(
            canvas,
            &state.frame.to_string(),
            Point::new(frame_left + mark_height * mark_aspect + 2., frame_baseline),
            &frame_font,
            &Ink::paint(QUIET),
        );

        if show_grid {
            let grid = match model.grid_edit {
                Some(GridEdit::Drag { pending, .. }) => pending,
                _ => model.arrangement.music.unwrap_or_default(),
            };
            let baseline = if stacked {
                tempo_rect.center_y() + size * 0.33
            } else {
                baseline
            };
            for (field, rect, color) in [
                (GridField::Tempo, tempo_rect, TEXT),
                (GridField::Meter, meter_rect, QUIET),
            ] {
                let label = match &model.grid_edit {
                    Some(GridEdit::Text {
                        field: editing,
                        text,
                        ..
                    }) if *editing == field => format!("{text}│"),
                    None if model.arrangement.music.is_none() => "—".into(),
                    _ if field == GridField::Tempo => grid.bpm.round().to_string(),
                    _ => field.value(grid),
                };
                let width = tabular_width(&font, &label);
                let fit = font
                    .with_size(font.size() * ((rect.width() - 2.) / width.max(1.)).clamp(0.1, 1.))
                    .unwrap();
                draw_tabular(
                    canvas,
                    &label,
                    Point::new(rect.left, baseline),
                    &fit,
                    &Ink::paint(color),
                );
            }
        }

        let font = ui.medium.with_size(12.).unwrap();
        if let Some(list) = self
            .lane_buttons(model)
            .map(|(_, _, rect)| rect)
            .reduce(|a, b| Rect::from_ltrb(a.left, a.top, b.right, b.bottom))
        {
            ui.round(
                list.with_outset((3., 3.5)),
                Color::from_rgb(41, 41, 41),
                10.,
            );
        }
        let views = self
            .lane_buttons(model)
            .map(|(mode, label, rect)| (Control::LaneView(mode), label, rect));
        let mut tip = None;
        let mut focus_tip = None;
        let gain_buttons = self
            .inspector()
            .map(|p| Self::inspector_body(model, p))
            .into_iter()
            .filter(|_| {
                model.view().kind != TimelineViewMode::PackedLanes && !model.selection.is_empty()
            })
            .flat_map(|panel| {
                Self::gain_controls(self.inspector_content(model, panel))
                    .into_iter()
                    .filter(move |(_, r)| r.top >= panel.top && r.bottom <= panel.bottom)
            })
            .filter_map(|(c, r)| match c {
                Control::GainDown => Some((c, "−", r)),
                Control::GainUp => Some((c, "+", r)),
                _ => None,
            });
        for (control, label, rect) in self
            .panel_buttons(model)
            .chain(views)
            .chain(self.toolbar())
            .chain(gain_buttons)
        {
            let button = self.text_button_state(control, model);
            if let Some(label) = transport_buttons::label(control) {
                let hover = state.motion.hover(control);
                if state.toolbar_focus == Some(control) {
                    focus_tip = Some((rect, label));
                }
                if hover > 0.98 {
                    tip = Some((rect, label));
                }
                if matches!(control, Control::LaneView(_)) {
                    let active = button == TextButtonState::Active;
                    let radius = 8.;
                    let shape =
                        RRect::new_rect_xy(rect.with_inset((0.5, 0.5)), radius - 0.5, radius - 0.5);
                    if active {
                        canvas.draw_rrect(shape, &Ink::paint(Color::from_rgb(51, 51, 51)));
                        let mut border = Ink::paint(Color::from_argb(38, 255, 255, 255));
                        border
                            .set_style(fframes_skia_renderer::skia_safe::PaintStyle::Stroke)
                            .set_stroke_width(1.);
                        canvas.draw_rrect(shape, &border);
                    }
                    let color = if active {
                        TEXT
                    } else {
                        crate::controls::mix(Color::from_rgb(163, 163, 163), TEXT, hover)
                    };
                    transport_buttons::glyph(canvas, control, active, rect, 16., color);
                } else {
                    transport_buttons::icon(
                        canvas,
                        control,
                        rect,
                        button == TextButtonState::Active,
                        button == TextButtonState::Disabled,
                        state,
                        1.,
                    );
                }
                continue;
            }
            let (background, foreground) = button.colors(state.motion.hover(control));
            canvas.save();
            if button != TextButtonState::Disabled {
                crate::controls::press_into(canvas, rect, state.motion.press(control));
            }
            ui.round(rect, background, rect.height() / 2.);
            let dynamic;
            let label = match control {
                Control::TimingOption(k) => model.timeline_setting(k).0,
                Control::Ruler => {
                    if model.beat_ruler {
                        "Ruler: Bars & Beats"
                    } else {
                        "Ruler: Time"
                    }
                }
                Control::SectionLaunch => {
                    dynamic = format!("Section Launch: {:?}", model.launch_quantization);
                    &dynamic
                }
                Control::ArrangeMenu(crate::controls::ArrangeGroup::Snap) => {
                    dynamic = format!("Snap: {} ▾", model.snap.label());
                    &dynamic
                }
                Control::Snap => {
                    dynamic = format!("Snap: {}", model.snap.label());
                    &dynamic
                }
                _ => label,
            };
            let width = font.measure_str(label, None).0;
            canvas.draw_str(
                label,
                (
                    rect.center_x() - width / 2.,
                    rect.center_y() + font.metrics().1.cap_height / 2.,
                ),
                &font,
                &Ink::paint(foreground),
            );
            canvas.restore();
        }

        if let Some((kind, _, count)) = &model.metadata_input
            && matches!(
                kind.as_str(),
                "audio_track_count"
                    | "create_section"
                    | "semantic-query"
                    | "roll-strength"
                    | "roll-description"
                    | "roll-tags"
                    | "tags-term"
                    | "tags-review"
                    | "tags-model"
            )
        {
            let r = self.transport;
            ui.fill(r, SURFACE);
            if kind == "roll-tags" {
                let y = r.center_y();
                ui.text("Required tags", r.left + 12., y + 4., 12., TEXT, true);
                let field =
                    Rect::from_xywh(r.left + 110., y - 15., (r.width() - 310.).max(80.), 30.);
                ui.fill(field, ORANGE);
                ui.fill(
                    Rect::from_xywh(field.left + 1., field.top + 1., field.width() - 2., 28.),
                    CANVAS,
                );
                ui.clipped_text(&format!("  {count}▏"), field, y + 4., 13., TEXT, false);
                ui.text(
                    "Enter to apply · Esc to cancel",
                    field.right + 10.,
                    y + 4.,
                    12.,
                    QUIET,
                    false,
                );
                return;
            }
            canvas.draw_str(
                if matches!(
                    kind.as_str(),
                    "semantic-query"
                        | "roll-strength"
                        | "roll-description"
                        | "roll-tags"
                        | "tags-term"
                        | "tags-review"
                        | "tags-model"
                ) {
                    let label = match kind.as_str() {
                        "roll-strength" => "Semantic strength (0–100%)",
                        "roll-description" => "Roll description",
                        "tags-term" => "Custom ID=prompt|second prompt · remove with -ID=",
                        "tags-review" => "Whole file · +kick confirm · -kick reject · ~kick reset",
                        "tags-model" => {
                            "Publish classifier IDs separated by spaces · clear to withdraw"
                        }
                        _ => "Search by sound description",
                    };
                    format!("{label}   {count}▏   Enter to apply · Esc to cancel")
                } else if kind == "create_section" {
                    format!("Section name   ·   {count}▏    Enter to create · Esc to cancel")
                } else {
                    format!(
                        "Add audio tracks   ·   Count: {}▏    Enter to add · Esc to cancel",
                        count
                    )
                },
                (r.left + 16., r.center_y() + 4.),
                &font,
                &Ink::paint(TEXT),
            );
        }
        for (control, rect) in buttons {
            if let Some(label) = transport_buttons::label(control) {
                let active = match control {
                    Control::Cycle => state.motion.cycle_enabled > 0.5,
                    Control::Fullscreen => state.fullscreen,
                    _ => false,
                };
                transport_buttons::icon(canvas, control, rect, active, false, state, 1.);
                if state.toolbar_focus == Some(control) {
                    focus_tip = Some((rect, label));
                }
                if state.motion.hover(control) > 0.98 {
                    tip = Some((
                        rect,
                        if control == Control::Fullscreen && active {
                            "Exit full screen"
                        } else {
                            label
                        },
                    ));
                }
            } else {
                controls.draw_button(canvas, control, rect, state, 1., 1.);
            }
        }
        if let Some((r, _)) = focus_tip {
            let mut p = Ink::paint(TEXT);
            p.set_style(fframes_skia_renderer::skia_safe::PaintStyle::Stroke)
                .set_stroke_width(2.);
            canvas.draw_rrect(RRect::new_rect_xy(r.with_inset((1., 1.)), 7., 7.), &p);
        }
        ui.fill(
            Rect::from_xywh(
                self.transport.left,
                self.transport.bottom - 1.,
                self.transport.width(),
                1.,
            ),
            LINE,
        );
        if self.native_arrange_menus && !self.portrait {
            let bottom = self.transport.bottom + toolbar_height(self.transport.width(), true);
            ui.fill(
                Rect::from_xywh(self.transport.left, bottom - 1., self.transport.width(), 1.),
                LINE,
            );
        }
        if let Some((r, label)) = focus_tip.or(tip) {
            let w = font.measure_str(label, None).0 + 16.;
            let x = (r.center_x() - w / 2.).clamp(2., (self.timeline.right - w - 2.).max(2.));
            let t = Rect::from_xywh(x, r.bottom + 3., w, 22.);
            ui.round(t, TEXT, 8.);
            ui.text(label, x + 8., t.top + 15., 12., SURFACE, false);
        }
    }

    fn draw_cached_timeline(
        &mut self,
        ui: &Ink<'_>,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
    ) {
        let canvas = ui.canvas;
        let matrix = canvas.local_to_device_as_3x3();
        let scale = (matrix.scale_x(), matrix.scale_y());
        let translation = (matrix.translate_x(), matrix.translate_y());
        let valid = self.timeline_cache.as_ref().is_some_and(|cache| {
            cache.cycle_highlight == (state.motion.cycle_enabled > 0.5)
                && cache.frames.contains(&state.frame)
                && cache.translation == translation
                && cache.timeline_revision == model.timeline_revision
                && cache.selected_row == model.selected_row()
                && cache.selected_track_height_expanded
                    == model.state.selected_track_height_expanded
                && cache.track_waveform_display_normalized
                    == model.state.track_waveform_display_normalized
                && cache.audio_scroll == scroll.audio
                && cache.active_view == model.state.active_view
                && cache.scale == scale
        });
        if !valid {
            // Align the panel to device pixels so its labels stay sharp at fractional DPI.
            let bounds: IRect = matrix.map_rect(self.timeline).0.round_out();
            let info = ImageInfo::new_n32_premul(bounds.size(), None);
            self.timeline_cache = canvas.new_surface(&info, None).map(|mut surface| {
                let target = surface.canvas();
                target.clear(Color::TRANSPARENT);
                target.translate((-bounds.left as f32, -bounds.top as f32));
                target.concat(&matrix);
                self.draw_tracks(
                    &Ink {
                        canvas: target,
                        ..ui.clone()
                    },
                    state,
                    model,
                    scroll,
                );

                // Scene labels change color at either end of an overlapping scene.
                let mut frames = 0..usize::MAX;
                for scene in &model.index.scenes {
                    for boundary in [scene.frames.start, scene.frames.end] {
                        if boundary <= state.frame {
                            frames.start = frames.start.max(boundary);
                        } else {
                            frames.end = frames.end.min(boundary);
                        }
                    }
                }
                TimelineCache {
                    cycle_highlight: state.motion.cycle_enabled > 0.5,
                    image: surface.image_snapshot(),
                    bounds,
                    translation,
                    frames,
                    timeline_revision: model.timeline_revision,
                    track_waveform_display_normalized: model
                        .state
                        .track_waveform_display_normalized,
                    audio_scroll: scroll.audio,
                    selected_row: model.selected_row(),
                    selected_track_height_expanded: model.state.selected_track_height_expanded,
                    active_view: model.state.active_view,
                    scale,
                }
            });
        }
        if let Some(cache) = &self.timeline_cache {
            canvas.save();
            canvas.reset_matrix();
            canvas.draw_image(
                &cache.image,
                (cache.bounds.left as f32, cache.bounds.top as f32),
                None,
            );
            canvas.restore();
        } else {
            self.draw_tracks(ui, state, model, scroll);
        }
    }

    fn draw_cycle_ruler(
        &self,
        ui: &Ink<'_>,
        state: &ControlsState,
        model: &Studio,
        preview: Option<&Range<f64>>,
    ) {
        let track = self.tracks();
        ui.fill(
            Rect::from_ltrb(
                self.timeline.left,
                track.top,
                track.right,
                track.top + RULER,
            ),
            SURFACE,
        );
        let scene_top = track.top + RULER;
        let duration = state.duration_in_frames;
        let fps = state.fps.max(1);
        let band = preview.or(model.cycle_range.as_ref()).map(|range| {
            self.seconds_position(range.start, model)..self.seconds_position(range.end, model)
        });
        if let Some(band) = &band {
            let left = band.start.max(track.left);
            let right = band.end.min(track.right);
            if left < right {
                let opacity = if state.motion.cycle_enabled > 0.5 {
                    145
                } else {
                    58
                };
                ui.fill(
                    Rect::from_ltrb(left, track.top, right, scene_top),
                    ORANGE.with_a(opacity),
                );
                for edge in [band.start, band.end - 1.] {
                    if edge >= track.left && edge < track.right {
                        ui.fill(
                            Rect::from_ltrb(edge, track.top, edge + 1., scene_top),
                            ORANGE,
                        );
                    }
                }
            }
        }
        let ink = |x, color| {
            if band.as_ref().is_some_and(|r| r.contains(&x)) {
                TEXT
            } else {
                color
            }
        };
        if let Some(grid) = model.arrangement.music.filter(|_| model.beat_ruler) {
            for (x, label, accent) in self.musical_ticks(model, grid) {
                ui.text(
                    &label,
                    x.min(track.right - 30.),
                    track.top + 13.,
                    11.,
                    ink(x, if accent { TEXT } else { QUIET }),
                    false,
                );
                ui.fill(
                    Rect::from_ltrb(
                        x,
                        scene_top - if accent { 9. } else { 4. },
                        x + 1.,
                        scene_top,
                    ),
                    ink(x, if accent { QUIET } else { LINE }),
                );
            }
        } else {
            let visible_frames = (duration as f32 * self.zoom.span).ceil() as usize;
            let step = tick_step(visible_frames, fps, track.width(), 100.);
            let first = self.frame_at(track.left, duration).div_ceil(step) * step;
            let last = ((self.zoom.start + self.zoom.span) * duration as f32).ceil() as usize;
            for frame in (first..=last.min(duration)).step_by(step) {
                let x = self.frame_position(frame, duration);
                let time = if visible_frames < fps {
                    format!("{frame}f")
                } else {
                    format_time(frame, state.fps)
                };
                ui.text(
                    &time,
                    x.min(track.right - 37.),
                    track.top + 13.,
                    11.,
                    ink(x, QUIET),
                    false,
                );
                ui.fill(
                    Rect::from_ltrb(x, track.top + 16., x + 1., scene_top),
                    ink(x, LINE),
                );
            }
        }
        if let Some(range) = preview {
            let label = format!(
                "{:.3}–{:.3} s · {}",
                range.start,
                range.end,
                self.effective_snap(model).label()
            );
            ui.clipped_text(
                &label,
                Rect::from_ltrb(
                    self.timeline.left + 4.,
                    track.top,
                    track.left - 2.,
                    scene_top,
                ),
                track.top + 14.,
                11.,
                TEXT,
                false,
            );
        }
    }

    fn draw_tracks(
        &self,
        ui: &Ink<'_>,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
    ) {
        let canvas = ui.canvas;
        ui.fill(self.timeline, SURFACE);
        let track = self.tracks();
        if self.portrait {
            return self.draw_portrait_tracks(ui, state, model, scroll);
        }
        ui.fill(
            Rect::from_xywh(track.left - 1., track.top, 1., track.height()),
            LINE,
        );
        self.draw_cycle_ruler(ui, state, model, None);
        let scene_top = track.top + RULER;
        let duration = state.duration_in_frames;

        let use_sections = !model.show_video_scenes && !model.arrangement.sections.is_empty();
        ui.clipped_text(
            if use_sections { "Sections" } else { "Scenes" },
            Rect::from_ltrb(
                self.timeline.left + MARGIN,
                scene_top,
                track.left - 4.,
                scene_top + SCENE_HEIGHT,
            ),
            scene_top + 16.,
            11.,
            QUIET,
            false,
        );
        let strip_top = scene_top + SCENE_HEIGHT;
        let mut previous_end = 0;
        for scene in &model.index.scenes {
            let (left, right) = if use_sections {
                let range = model.section_bounds(scene.index);
                (
                    self.seconds_position(range.start, model),
                    self.seconds_position(range.end, model),
                )
            } else {
                (
                    self.frame_position(scene.frames.start, duration),
                    self.frame_position(scene.frames.end, duration),
                )
            };
            let left = left.max(track.left);
            let right = right.min(track.right);
            if right <= left {
                continue;
            }
            let rail = if use_sections {
                left
            } else {
                self.frame_position(previous_end.max(scene.frames.start), duration)
                    .clamp(left, right)
            };
            previous_end = scene.frames.end;
            let color = SCENE_COLORS[scene.index % SCENE_COLORS.len()];
            ui.fill(
                Rect::from_ltrb(left, scene_top, right, track.bottom),
                color.with_a(13),
            );
            ui.fill(
                Rect::from_ltrb(rail, scene_top, right, scene_top + 3.),
                color,
            );
            let queued = use_sections
                && model
                    .pending_launch
                    .as_ref()
                    .is_some_and(|p| p.section_id == model.arrangement.sections[scene.index].id);
            if queued {
                ui.fill(
                    Rect::from_ltrb(rail, scene_top + 3., right, strip_top),
                    color.with_a(120),
                );
            }
            let notch = (right - rail).min(9.);
            let mut marker = PathBuilder::new();
            marker.move_to((right - notch, scene_top));
            marker.line_to((right, scene_top));
            marker.line_to((right, scene_top + notch));
            marker.close();
            canvas.draw_path(&marker.detach(), &Ink::paint(color));
            if right - rail > 12. {
                let ink = if scene.frames.contains(&state.frame) {
                    TEXT
                } else {
                    QUIET
                };
                let queued_label;
                let label = if queued {
                    queued_label = format!("› {}", scene.name);
                    &queued_label
                } else {
                    &scene.name
                };
                ui.clipped_text(
                    label,
                    Rect::from_ltrb(rail + 3., scene_top, right - 2., strip_top),
                    scene_top + 16.,
                    11.,
                    ink,
                    false,
                );
            }
        }
        if self.film_height > 0.
            && model.state.overview_style == crate::session::OverviewStyle::Strings
        {
            self.draw_strings_overview(
                ui,
                model,
                Rect::from_ltrb(
                    track.left,
                    strip_top,
                    track.right,
                    strip_top + self.film_height,
                ),
            );
        } else if self.film_height > 0. && !model.thumbnails.is_empty() {
            let strip = Rect::from_ltrb(
                track.left,
                strip_top,
                track.right,
                strip_top + self.film_height,
            );
            canvas.save();
            canvas.clip_rrect(RRect::new_rect_xy(strip, 5., 5.), None, true);
            ui.fill(strip, CANVAS);
            let w = strip.width() / self.zoom.span / model.thumbnails.len() as f32;
            for (slot, image) in model.thumbnails.iter().enumerate() {
                let Some(image) = image else {
                    continue;
                };
                let rect = Rect::from_xywh(
                    self.frame_position(slot, model.thumbnails.len()),
                    strip.top,
                    w,
                    self.film_height,
                );
                ui.thumbnail(image, rect);
            }
            canvas.restore();
        }
        self.draw_energy(ui, model);
        for (row, top, height) in self.visible_rows(model, scroll.audio) {
            let lane = &model.lanes()[row];
            if model.selected_row() == Some(row)
                || lane
                    .track_id
                    .as_ref()
                    .is_some_and(|id| model.header_selected(&id.0))
            {
                ui.fill(
                    Rect::from_ltrb(self.timeline.left, top, track.right, top + height - 2.),
                    TEXT.with_a(27),
                );
            }
            if self.track_headers_visible() && model.view().kind != TimelineViewMode::PackedLanes {
                let mut label_end = track.left - 4.;
                let mut label = lane.label.clone();
                if let Some((index, t)) = lane
                    .track_id
                    .as_ref()
                    .and_then(|id| model.numbered_track(&id.0))
                {
                    use crate::controls::TrackButton::*;
                    let buttons = self.header_buttons(top, height);
                    let width = self.header_label_width(model.workspace.is_some());
                    label_end = self.timeline.left + HEADER_LABEL_LEFT + width;
                    label = audio_header_label(index, &t.name, width);
                    for (button, rect) in buttons {
                        let (label, on) = match button {
                            Mute => ("M", t.state.muted),
                            Solo => ("S", t.state.solo),
                            Lock => ("L", t.state.locked),
                        };
                        let on = model
                            .header_sweep
                            .as_ref()
                            .filter(|d| d.button == button && d.ids.contains(&t.id))
                            .map_or(on, |d| d.enabled);
                        ui.round(rect, if on { TEXT } else { AUDIO }, 4.);
                        if button == Lock {
                            let color = if on { CANVAS } else { QUIET };
                            let mut pen = Ink::paint(color);
                            pen.set_style(fframes_skia_renderer::skia_safe::paint::Style::Stroke);
                            pen.set_stroke_width(1.4);
                            let x = rect.center_x();
                            let y = rect.center_y();
                            canvas.draw_round_rect(
                                Rect::from_xywh(x - 2.6, y - 5., 5.2, 7.),
                                2.6,
                                2.6,
                                &pen,
                            );
                            ui.round(Rect::from_xywh(x - 4.4, y - 1., 8.8, 6.5), color, 1.6);
                            continue;
                        }
                        let font = ui.medium.with_size(11.).unwrap();
                        let width = font.measure_str(label, None).0;
                        ui.text(
                            label,
                            rect.center_x() - width / 2.,
                            rect.center_y() + font.metrics().1.cap_height / 2.,
                            11.,
                            if on { CANVAS } else { QUIET },
                            true,
                        );
                    }
                }
                ui.clipped_text(
                    &label,
                    Rect::from_ltrb(
                        self.timeline.left + HEADER_LABEL_LEFT,
                        top,
                        label_end.max(self.timeline.left + HEADER_LABEL_LEFT),
                        top + height,
                    ),
                    top + 14.,
                    12.,
                    TEXT,
                    false,
                );
            } else if self.track_headers_visible() {
                let label = if model.audio_rows() > self.audio_slots {
                    format!("A{}/{}", row + 1, model.audio_rows())
                } else {
                    format!("A{}", row + 1)
                };
                ui.text(
                    &label,
                    self.timeline.left + MARGIN,
                    top + 14.,
                    12.,
                    QUIET,
                    false,
                );
            }
            canvas.save();
            canvas.clip_rect(track, None, false);
            let view = model.view().kind;
            if view == TimelineViewMode::Tracks {
                region_display::draw_track(
                    ui,
                    Rect::from_ltrb(track.left, top, track.right, top + height - 3.),
                    false,
                    &lane.clips,
                    |clip| self.clip_bounds(clip, model, 0.),
                    model.state.track_waveform_display_normalized,
                );
                canvas.restore();
                continue;
            }
            let shifted = model.drag_tracks != 0 && model.view().kind == TimelineViewMode::Regions;
            let is_selected = |c: &Clip| {
                c.region
                    .as_ref()
                    .is_some_and(|r| model.selection.contains(&r.id))
            };
            let incoming = if shifted {
                lane.track_id
                    .as_ref()
                    .and_then(|id| model.arrangement.tracks.iter().position(|t| t.id == id.0))
                    .and_then(|i| i.checked_add_signed(-model.drag_tracks))
                    .and_then(|i| model.arrangement.tracks.get(i))
                    .and_then(|t| {
                        model
                            .lanes()
                            .iter()
                            .find(|l| l.track_id.as_ref().is_some_and(|id| id.0 == t.id))
                    })
            } else {
                None
            };
            let originals = lane
                .clips
                .iter()
                .filter(|c| {
                    model.duplicate_drag && (shifted || model.drag_seconds != 0.) && is_selected(c)
                })
                .map(|c| (c, false));
            let moving = lane
                .clips
                .iter()
                .filter(|c| !shifted || !is_selected(c))
                .chain(
                    incoming
                        .into_iter()
                        .flat_map(|l| &l.clips)
                        .filter(|c| is_selected(c)),
                )
                .map(|c| (c, is_selected(c)));
            for (clip, selected) in originals.chain(moving) {
                let shift = if selected { model.drag_seconds } else { 0. };
                let mut bounds = self.clip_bounds(clip, model, shift);
                if selected && let Some(left) = model.trim_left {
                    let original = self.clip_bounds(clip, model, 0.);
                    if left {
                        bounds.end = original.end;
                    } else {
                        bounds.start = original.start;
                    }
                }
                let r = Rect::from_ltrb(bounds.start, top, bounds.end, top + height - 3.);
                if r.right <= track.left || r.left >= track.right {
                    continue;
                }
                let palette = RegionPalette::for_view(view, selected);
                let fill = match palette {
                    Some(p) => p.fill,
                    None if selected => ORANGE,
                    None if view == TimelineViewMode::PackedLanes => AUDIO,
                    None => Color::from_rgb(138, 194, 168),
                };
                ui.round(r, fill, 4.);
                if let (Some(region), Some(palette)) = (&clip.region, palette) {
                    if selected && model.trim_left.is_some() {
                        let original = self.clip_bounds(clip, model, 0.);
                        canvas.save();
                        canvas.clip_rect(r, None, false);
                        region.mix.draw(
                            ui,
                            Rect::from_ltrb(original.start, r.top, original.end, r.bottom),
                            clip,
                            model.state.track_waveform_display_normalized,
                            palette,
                        );
                        canvas.restore();
                    } else {
                        region.mix.draw(
                            ui,
                            r,
                            clip,
                            model.state.track_waveform_display_normalized,
                            palette,
                        );
                    }
                    palette.draw_outline(ui, r);
                    if view == TimelineViewMode::Regions
                        && selected
                        && let Some(visible) = visible_part(r, track)
                    {
                        region.mix.readout(ui, r, visible, false);
                    }
                } else if let Some(waveform) = &clip.waveform {
                    canvas.save();
                    canvas.translate((r.left, r.top + 2.));
                    canvas.scale((r.width(), r.height() - 3.));
                    waveform.draw(canvas, model.state.track_waveform_display_normalized);
                    canvas.restore();
                }
                if r.width() > 20. {
                    let label = Rect::from_ltrb(r.left + 5., r.top, r.right - 2., r.bottom);
                    ui.clipped_text(&clip.name, label, r.top + 13., 11., TEXT, true);
                }
            }
            canvas.restore();
        }
    }

    fn draw_playhead(&self, ui: &Ink<'_>, state: &ControlsState) {
        let track = self.tracks();
        if self.portrait {
            let film = self.portrait_columns().0;
            let y = self.frame_position(state.frame, state.duration_in_frames);
            ui.fill(
                Rect::from_ltrb(film.left - 2., y - 1., track.right, y + 1.),
                ORANGE,
            );
            ui.round(Rect::from_xywh(film.left - 4., y - 4., 7., 8.), ORANGE, 2.);
            return;
        }
        let x = self.frame_position(state.frame, state.duration_in_frames);
        if x < track.left || x > track.right {
            return;
        }
        ui.fill(
            Rect::from_ltrb(x - 1., track.top, x + 1., track.bottom),
            ORANGE,
        );
        ui.round(Rect::from_xywh(x - 4., track.top - 3., 8., 7.), ORANGE, 2.);
    }
}

fn visible_part(mut r: Rect, viewport: Rect) -> Option<Rect> {
    r.intersect(viewport).then_some(r)
}

fn tick_step(duration: usize, fps: usize, span: f32, spacing: f32) -> usize {
    let fps = fps.max(1);
    let unit = if duration < fps { 1 } else { fps };
    let ticks = (span / spacing).floor().max(1.) as usize;
    let target = duration.div_ceil(unit).div_ceil(ticks).max(1);
    let power = 10_usize.pow(target.ilog10());
    [1_usize, 2, 5, 10]
        .into_iter()
        .map(|m| power.saturating_mul(m))
        .find(|&step| step >= target)
        .unwrap()
        .saturating_mul(unit)
}

#[derive(Clone)]
struct Ink<'a> {
    canvas: &'a Canvas,
    font: Font,
    medium: Font,
}

impl<'a> Ink<'a> {
    fn new(canvas: &'a Canvas, controls: &Controls) -> Self {
        Self {
            canvas,
            font: controls.font(false, 1.),
            medium: controls.font(true, 1.),
        }
    }

    fn paint(color: Color) -> Paint {
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_color(color);
        paint
    }

    fn thumbnail(&self, image: &Image, rect: Rect) {
        let canvas = self.canvas;
        let scale =
            (rect.width() / image.width() as f32).max(rect.height() / image.height() as f32);
        let mut dst = Rect::from_wh(image.width() as f32 * scale, image.height() as f32 * scale);
        dst.offset((
            rect.center_x() - dst.center_x(),
            rect.center_y() - dst.center_y(),
        ));
        canvas.save();
        canvas.clip_rect(rect, None, false);
        canvas.draw_image_rect_with_sampling_options(
            image,
            None,
            dst,
            SamplingOptions::from(FilterMode::Linear),
            &Paint::default(),
        );
        canvas.restore();
    }

    fn fill(&self, rect: Rect, color: Color) {
        self.canvas.draw_rect(rect, &Self::paint(color));
    }

    fn round(&self, rect: Rect, color: Color, radius: f32) {
        self.canvas
            .draw_round_rect(rect, radius, radius, &Self::paint(color));
    }

    fn text(&self, text: &str, x: f32, y: f32, size: f32, color: Color, medium: bool) {
        let font = if medium { &self.medium } else { &self.font };
        self.canvas.draw_str(
            text,
            (x, y),
            &font.with_size(size).unwrap(),
            &Self::paint(color),
        );
    }

    fn clipped_text(
        &self,
        text: &str,
        rect: Rect,
        baseline: f32,
        size: f32,
        color: Color,
        medium: bool,
    ) {
        self.canvas.save();
        self.canvas.clip_rect(rect, None, false);
        self.text(text, rect.left, baseline, size, color, medium);
        self.canvas.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fframes::TimelineScene;

    #[test]
    fn track_number_survives_compact_header_with_dice() {
        let mut layout = StudioLayout::new(1200., 720., 3, 1.6).unwrap();
        for width in [112., 160., 218., 320.] {
            layout.set_track_header_width(width);
            let space = layout.header_label_width(true);
            assert!(space >= 32.);
            assert_eq!(
                audio_header_label(47, "Kicks", space),
                if width >= 218. { "A48 Kicks" } else { "A48" }
            );
        }
        assert_eq!(audio_header_label(0, "Foundation", 74.9), "A1");
        assert_eq!(audio_header_label(0, "Foundation", 75.), "A1 Foundation");
    }

    fn studio() -> Studio {
        Studio {
            video_aspect: 16. / 9.,
            show_video_scenes: false,
            video_scenes: Vec::new(),
            index: TimelineIndex {
                fps: 30,
                duration_in_frames: 100,
                scenes: [0..60, 50..100, 110..115]
                    .into_iter()
                    .enumerate()
                    .map(|(index, frames)| TimelineScene {
                        index,
                        frames,
                        name: format!("Scene {index}"),
                        full_name: String::new(),
                    })
                    .collect(),
            },
            views: vec![LaneView {
                kind: TimelineViewMode::PackedLanes,

                lanes: vec![],
            }],
            editable_arrangement: false,
            beat_ruler: false,
            launch_quantization: Default::default(),
            pending_launch: None,
            snap: Default::default(),
            grid_edit: None,
            selected_section: None,
            metadata_input: None,
            cycle_beats: false,
            cycle_range: None,
            cycle_drag: None,
            state: TimelineViewState::default(),
            thumbnails: vec![],
            thumbnail_arrivals: vec![],
            history: Default::default(),
            arrangement: Default::default(),
            selection: Default::default(),
            property_input: None,
            choosing_source: false,
            workspace: None,
            file_menu: false,
            roll_menu: None,
            harmony: Default::default(),
            energy: Default::default(),
            report: Default::default(),
            roll_notice: None,
            roll_success: Default::default(),
            roll_in_progress: None,
            dice_hover: None,
            project_media: Default::default(),
            media_grid: false,
            sample_stage: Default::default(),
            media_detail: None,
            media_selection_anchor: None,
            media_highlight: None,
            media_list_scroll: 0.,
            media_expanded: Default::default(),
            media_auto_preview: false,
            media_locate_region: false,
            media_playing_region: None,
            media_playing: None,
            library_web_visible: false,
            inspector_web_geometry: None,
            library_search_focused: false,
            media_scroll: 0.,
            available_sources: Vec::new(),
            headers_focused: false,
            header_sweep: None,
            mixer_drag: None,
            inspector_scroll: 0.,
            packed_lane_tracks: Default::default(),
            string_owners: Default::default(),
            inspector_rows: Default::default(),
            gain_input: None,
            marquee: None,
            trim_left: None,
            duplicate_drag: false,
            drag_seconds: 0.,
            drag_tracks: 0,
            timeline_revision: 0,
        }
    }

    #[test]
    fn preview_menu_checks_only_the_visible_mode() {
        use crate::projects::{MenuAction::Preview, PreviewMode::*, Workspace};
        let mut m = studio();
        let dir = tempfile::tempdir().unwrap();
        m.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(
            Workspace::new(dir.path().into()).unwrap(),
        )));
        let ui = StudioLayout::new(1200., 720., 3, 1.6).unwrap();
        for mode in [Strings, Rings, Picture] {
            m.state.mix_visualizer = mode != Picture;
            m.state.string_style = mode == Strings;
            for option in [Picture, Strings, Rings] {
                let control = Control::ProjectAction(Preview(option));
                assert_eq!(
                    ui.text_button_state(control, &m) == TextButtonState::Active,
                    mode == option
                );
            }
        }
    }

    #[test]
    fn pool_actions_follow_target_and_keep_native_browser_scroll() {
        use crate::projects::{MenuAction, library::Browser};
        let m = studio();
        let mut b = Browser::default();
        b.scroll = 37.;
        let actions = m.library_pool_actions(&b);
        assert!(
            actions
                .iter()
                .any(|(a, _)| *a == MenuAction::ClearLibraryPool)
        );
        assert!(!actions.iter().any(|(a, _)| matches!(
            a,
            MenuAction::LibraryRollSource(..) | MenuAction::InheritSongPool
        )));
        b.show_pool_menu(true);
        if cfg!(any(target_os = "macos", windows)) {
            assert!(!b.inline_pool_menu());
            assert_eq!(b.scroll, 37.);
        }
        b.show_pool_menu(false);
        assert_eq!(b.scroll, 37.);
    }
    #[test]
    #[ignore = "requires a project with a placed instrument or automated effect render"]
    fn sample_editor_stage_on_render() {
        use crate::projects::{MenuAction, Workspace, document};
        let path = std::env::var("FFRAMES_PLUGIN_TEST_PROJECT").unwrap();
        let song = document::Loaded::open(std::path::Path::new(&path)).unwrap();
        let media = song.media.clone();
        let mut m = studio();
        m.views[0].kind = TimelineViewMode::Regions;
        m.arrangement = song.doc.translate(&song.doc.arrangement, false).unwrap();
        let asset = song
            .doc
            .assets
            .iter()
            .rev()
            .find(|a| {
                a.processing.as_ref().is_some_and(|p| {
                    ["notes", "automation"]
                        .iter()
                        .any(|key| p["recipe"][*key].as_array().is_some_and(|v| !v.is_empty()))
                }) && m
                    .arrangement
                    .tracks
                    .iter()
                    .flat_map(|t| &t.regions)
                    .any(|r| r.sample == a.name)
            })
            .unwrap();
        let id = asset.id.clone();
        let r = m
            .arrangement
            .tracks
            .iter_mut()
            .flat_map(|t| &mut t.regions)
            .find(|r| r.sample == asset.name)
            .unwrap();
        r.mix.offset = 0.5;
        r.mix.rate = 2.;
        r.mix.reverse = true;
        r.duration = 1.;
        m.selection.insert(r.id.clone());
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::new(dir.path().into()).unwrap();
        w.open(song).unwrap();
        m.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(w)));
        m.state.inspector_open = true;
        m.state.media_open = true;
        let mut layout = StudioLayout::new(1200., 900., 3, 1.6).unwrap();
        layout.apply_view_state(&m.state, 900., 3);
        let panel = StudioLayout::inspector_body(&m, layout.inspector().unwrap());
        assert_eq!(
            layout.hit(StudioLayout::editor_button(panel).center(), &m),
            Some(Control::ProjectAction(MenuAction::RegionStage))
        );
        m.state.harmonic_visible = true;
        layout.apply_view_state(&m.state, 900., 3);
        assert_eq!(
            layout.hit(layout.lower_editor_tabs()[1].center(), &m),
            Some(Control::ProjectAction(MenuAction::SampleStage))
        );
        m.sample_stage.show(None);
        m.update_sample_stage(Some(media.as_ref()));
        let info = m.sample_stage.info();
        assert_eq!(info["highlight_seconds"], serde_json::json!([0.5, 2.5]));
        assert!(
            info["notes"].as_u64().unwrap() > 0 || info["automation_lanes"].as_u64().unwrap() > 0
        );
        let controls = Controls::new();
        let mut surface = surfaces::raster_n32_premul((1200, 900)).unwrap();
        let ui = Ink::new(surface.canvas(), &controls);
        layout.apply_sample_editor_layout(&m);
        layout.draw_sample_stage(&ui, &m.sample_stage, m.sample_settings_open());
        layout.draw_project_menu(&ui, &m, None);
        if let Ok(output) = std::env::var("FFRAMES_STAGE_SNAPSHOT") {
            let bytes = surface
                .image_snapshot()
                .encode(
                    None,
                    fframes_skia_renderer::skia_safe::EncodedImageFormat::PNG,
                    None,
                )
                .unwrap();
            std::fs::write(output, bytes.as_bytes()).unwrap();
        }
        m.sample_stage.show(Some(serde_json::json!({"asset":id})));
        m.update_sample_stage(Some(media.as_ref()));
        assert!(m.sample_stage.info()["highlight_seconds"].is_null());
    }
    #[test]
    fn match_controls_are_clickable_in_both_media_tabs() {
        use crate::projects::{MenuAction::*, Workspace};
        for editor in [false, true] {
            for preset in ["layer", "similar_rhythm"] {
                let dir = tempfile::tempdir().unwrap();
                let mut w = Workspace::new(dir.path().into()).unwrap();
                if editor {
                    w.select_editor().unwrap()
                } else {
                    w.browser = Some(Default::default())
                }
                let b = w.browser.as_mut().unwrap();
                b.match_search = serde_json::json!({"query":{"preset":preset},"results":[{"interval":{"source":{"path":"test"}}}]});
                b.match_selected = Some(0);
                let mut m = studio();
                m.state.media_open = true;
                let mut layout = StudioLayout::new(1400., 1800., 3, 1.6).unwrap();
                layout.apply_view_state(&m.state, 1800., 3);
                let buttons = layout.library_widgets(&m, b);
                m.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(w)));
                let mut hits = vec![];
                for (a, _, r) in buttons {
                    if matches!(
                        a,
                        MatchPreset(3 | 4)
                            | MatchToggle("brightness" | "decay" | "all_libraries")
                            | MatchText("timing")
                            | MatchPlay("aligned")
                    ) {
                        assert_eq!(layout.hit(r.center(), &m), Some(Control::ProjectAction(a)));
                        hits.push(a);
                    }
                }
                assert_eq!(hits.len(), 5, "{hits:?}")
            }
        }
    }
    #[test]
    fn lane_buttons_target_independent_source_and_effect_parameters() {
        use crate::projects::{
            MenuAction::LaneMode, Workspace, processing::plugins::set_lane_mode,
        };
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::new(dir.path().into()).unwrap();
        w.select_editor().unwrap();
        let b = w.browser.as_mut().unwrap();
        b.processing_open = true;
        let points = serde_json::json!([{"beat":0,"parameter":"mix","value":0.2},{"beat":1,"parameter":"mix","value":0.9}]);
        b.plugin_draft = serde_json::json!({"automation":points,"effects":[{"automation":points}]});
        set_lane_mode(&mut b.plugin_draft, 1, "mix", "smooth").unwrap();
        assert_eq!(b.plugin_draft["automation"], points);
        let mut m = studio();
        m.state.media_open = true;
        let mut layout = StudioLayout::new(1200., 950., 3, 1.6).unwrap();
        layout.apply_view_state(&m.state, 950., 3);
        let buttons = layout.library_widgets(&m, b);
        m.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(w)));
        let mut count = 0;
        for (a, _, r) in buttons {
            if let LaneMode(index, mode, selected) = a {
                assert_eq!(layout.hit(r.center(), &m), Some(Control::ProjectAction(a)));
                assert_eq!(selected, mode == ["step", "smooth"][index]);
                count += 1;
            }
        }
        assert_eq!(count, 6);
    }

    #[test]
    fn library_tab_leaves_transport_live_and_keeps_project_import_separate() {
        use crate::projects::{MenuAction, Workspace};
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::new(dir.path().into()).unwrap();
        w.browser = Some(Default::default());
        let mut m = studio();
        m.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(w)));
        m.state.media_open = true;
        let mut layout = StudioLayout::new(1200., 720., 3, 1.6).unwrap();
        layout.apply_view_state(&m.state, 720., 3);
        let button = |x, y| layout.hit(Point::new(x, y), &m);
        assert_eq!(
            button(40., 12.),
            Some(Control::ProjectAction(MenuAction::LibrariesTab))
        );
        assert_eq!(
            button(100., 12.),
            Some(Control::ProjectAction(MenuAction::ProjectTab))
        );
        assert_eq!(
            button(100., 82.),
            Some(Control::ProjectAction(MenuAction::LibrarySearch))
        );
        assert_eq!(
            layout.hit(layout.buttons()[1].1.center(), &m),
            Some(Control::PlayPause)
        );
        assert_eq!(
            button(162., 12.),
            Some(Control::ProjectAction(MenuAction::EditorTab))
        );
        {
            let mut w = m.workspace.as_ref().unwrap().lock().unwrap();
            w.select_editor().unwrap();
            assert_eq!(w.media_tab(), "editor");
            w.browser.as_mut().unwrap().source_label = "Project Media › Kick.wav".into();
            w.select_media_tab(false).unwrap();
            assert_eq!(w.media_tab(), "project");
            w.select_editor().unwrap();
            assert_eq!(
                w.browser.as_ref().unwrap().source_label,
                "Project Media › Kick.wav"
            );
            w.select_media_tab(false).unwrap();
            w.browser = Some(Default::default());
        }
        let speaker =
            StudioLayout::media_speaker_rect(layout.media_panel().unwrap(), false).center();
        let speaker_hit = || button(speaker.x, speaker.y + StudioLayout::media_tab_height(&m));
        assert_eq!(
            speaker_hit(),
            Some(Control::ProjectAction(MenuAction::StopListen))
        );
        m.workspace
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .select_media_tab(false)
            .unwrap();
        assert_eq!(speaker_hit(), Some(Control::MediaAuto));
        assert_eq!(
            button(122., 52.),
            Some(Control::ProjectAction(MenuAction::Import))
        );
    }

    #[test]
    fn recent_project_rows_open_or_forget_independently() {
        use crate::projects::{MenuAction, Recent, Workspace};
        let tmp = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(tmp.path().to_owned()).unwrap();
        for (i, name) in ["Metro Contact", "Glass Hours", "Percussion Studies"]
            .iter()
            .enumerate()
        {
            let path = tmp.path().join(name).join("Project.json");
            if i < 2 {
                std::fs::create_dir(path.parent().unwrap()).unwrap();
                std::fs::write(&path, b"{}").unwrap();
            }
            ws.recents.push(Recent {
                id: i.to_string(),
                title: name.to_string(),
                path,
            });
        }
        let mut m = studio();
        m.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(ws)));
        m.file_menu = true;
        let l = StudioLayout::new(840., 520., 2, 1.6).unwrap();
        let controls = Controls::new();
        let info = ImageInfo::new_n32_premul((840, 520), None);
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        l.draw_project_menu(&Ink::new(surface.canvas(), &controls), &m, None);
        for (i, a) in [
            MenuAction::Recent(0),
            MenuAction::Forget(0),
            MenuAction::Recent(2),
        ]
        .iter()
        .enumerate()
        {
            let point = Point::new(
                if i == 1 { 700. } else { 210. },
                if i == 2 { 289. } else { 182. },
            );
            assert_eq!(l.project_hit(point, &m), Some(Control::ProjectAction(*a)));
        }
        if let Some(path) = std::env::var_os("FFRAMES_CHOOSER_TEST_PIXELS") {
            let mut pixels = vec![0; 840 * 520 * 4];
            assert!(surface.read_pixels(&info, &mut pixels, 840 * 4, (0, 0)));
            std::fs::write(path, pixels).unwrap();
        }
    }

    #[test]
    fn only_target_dice_change_during_roll() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = studio();
        let ws = crate::projects::Workspace::new(dir.path().to_owned()).unwrap();
        m.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(ws)));
        m.views[0].kind = TimelineViewMode::Regions;
        for id in ["kick", "snare"] {
            m.views[0].lanes.push(TimelineLane {
                track_id: Some(fframes::PreviewTrackId(id.into())),
                label: id.into(),
                clips: vec![],
            });
            m.arrangement.tracks.push(fframes::SampleLane {
                id: id.into(),
                name: id.into(),
                state: Default::default(),
                regions: vec![fframes::SampleRegion {
                    id: id.into(),
                    start: 0.,
                    duration: 0.1,
                    sample: "hit.wav".into(),
                    mix: Default::default(),
                }],
            });
        }
        let layout = StudioLayout::new(1200., 900., 2, 1.6).unwrap();
        let controls = Controls::new();
        let render = |m: &Studio| {
            let info = ImageInfo::new_n32_premul((1200, 900), None);
            let mut surface = surfaces::raster(&info, None, None).unwrap();
            layout.draw_project_menu(&Ink::new(surface.canvas(), &controls), m, None);
            let mut pixels = vec![0; 1200 * 900 * 4];
            assert!(surface.read_pixels(&info, &mut pixels, 1200 * 4, (0, 0)));
            pixels
        };
        let idle = render(&m);
        let (_, top, height) = layout.visible_rows(&m, 0).next().unwrap();
        let dice = layout.roll_buttons(top, height).1;
        assert!(layout.visible_rows(&m, 0).count() >= 2);
        m.roll_in_progress = Some((vec!["kick".into()], Instant::now() - ROLL_SPINNER_DELAY));
        let rolling = render(&m);
        m.roll_in_progress = None;
        m.roll_success.insert("kick".into(), Instant::now());
        let success = render(&m);
        assert!(success != rolling);
        for feedback in [rolling, success] {
            assert!(idle != feedback);
            for (i, (before, after)) in idle
                .chunks_exact(4)
                .zip(feedback.chunks_exact(4))
                .enumerate()
            {
                if before != after {
                    assert!(dice.contains(Point::new((i % 1200) as f32, (i / 1200) as f32)));
                }
            }
        }
    }

    #[test]
    fn track_header_actions_respect_selection_and_track_lock() {
        use crate::projects::{MenuAction::*, library::TrackRollSource as Source};
        let mut m = studio();
        m.arrangement.tracks.push(fframes::SampleLane {
            id: "kick".into(),
            name: "Kick".into(),
            state: Default::default(),
            regions: vec![fframes::SampleRegion {
                id: "hit".into(),
                start: 0.,
                duration: 0.1,
                sample: "kick.wav".into(),
                mix: Default::default(),
            }],
        });
        let enabled = |m: &Studio, a| {
            m.track_header_actions(0, Source::AssignedPool)
                .into_iter()
                .find(|(action, _, _)| *action == a)
                .unwrap()
                .2
        };
        #[cfg(any(target_os = "macos", windows))]
        assert!(
            m.track_header_actions(0, Source::AssignedPool)
                .iter()
                .all(|(a, _, _)| !matches!(
                    a,
                    InspectRegion
                        | ProcessView(_)
                        | MatchRegion(_)
                        | HeaderLibraries(_)
                        | DeleteSelectedTracks
                ))
        );
        m.selection.insert("another track's hit".into());
        assert!(!enabled(&m, RollSelected(0)));
        #[cfg(not(any(target_os = "macos", windows)))]
        assert!(!enabled(&m, InspectRegion));
        assert!(enabled(&m, RollAll(0)));
        m.selection.clear();
        m.selection.insert("hit".into());
        #[cfg(not(any(target_os = "macos", windows)))]
        assert!(enabled(&m, InspectRegion));
        assert!(enabled(&m, RollSelected(0)));
        #[cfg(not(any(target_os = "macos", windows)))]
        assert!(enabled(&m, DeleteSelectedTracks));
        m.arrangement.tracks[0].state.locked = true;
        assert!(!enabled(&m, RollAll(0)));
        #[cfg(not(any(target_os = "macos", windows)))]
        assert!(!enabled(&m, DeleteSelectedTracks));
        assert!(!enabled(
            &m,
            TrackRollSource(0, Source::OriginalLibraryFolder)
        ));
        #[cfg(not(any(target_os = "macos", windows)))]
        assert!(enabled(&m, HeaderLibraries(0)));
        let mut other = m.arrangement.tracks[0].clone();
        other.id = "snare".into();
        other.regions.clear();
        other.state.locked = false;
        m.arrangement.tracks.push(other);
        m.set_headers(&["kick".into(), "snare".into()]).unwrap();
        assert_eq!(m.roll_targets("snare"), ["kick", "snare"]);
        assert_eq!(m.roll_targets("outside"), ["outside"]);
        assert!(!enabled(&m, HeaderDice(0)));
        assert!(
            crate::projects::populated_roll_tracks(&m.arrangement, m.roll_targets("kick"), false)
                .is_err()
        );
        assert!(
            !m.track_header_actions(1, Source::AssignedPool)
                .iter()
                .any(|(a, _, on)| matches!(a, TrackRollSource(..)) && *on)
        );
        m.arrangement.tracks[0].state.locked = false;
        assert!(enabled(&m, HeaderDice(0)));
        assert_eq!(
            crate::projects::populated_roll_tracks(&m.arrangement, m.roll_targets("kick"), false)
                .unwrap(),
            ["kick"]
        );
        assert!(
            m.track_header_actions(1, Source::AssignedPool)
                .iter()
                .any(|(a, l, on)| matches!(a, TrackRollSource(..))
                    && l.contains("2 tracks")
                    && *on)
        );
    }
    #[test]
    fn selected_regions_bound_one_cycle_across_tracks() {
        let mut model = studio();
        for (id, start, duration) in [
            ("late", 2.25, 0.125),
            ("early", 0.5, 0.25),
            ("unselected", 0., 3.),
        ] {
            model.arrangement.tracks.push(fframes::SampleLane {
                id: id.into(),
                name: id.into(),
                state: Default::default(),
                regions: vec![fframes::SampleRegion {
                    id: id.into(),
                    start,
                    duration,
                    sample: "same.wav".into(),
                    mix: Default::default(),
                }],
            });
        }
        assert_eq!(model.selected_region_cycle(), None);
        model.selection.insert("late".into());
        assert_eq!(model.selected_region_cycle(), Some(2.25..2.375));
        model.selection.insert("early".into());
        assert_eq!(model.selected_region_cycle(), Some(0.5..2.375));
    }

    #[test]
    fn used_in_selection_ranges_follow_expanded_tracks_and_keep_their_anchor() {
        use crate::session::RegionSelectionMode::*;
        let mut m = studio();
        for (id, start) in [("a", 3.), ("b", 2.), ("c", 1.)] {
            m.arrangement.tracks.push(fframes::SampleLane {
                id: id.into(),
                name: id.into(),
                state: Default::default(),
                regions: vec![fframes::SampleRegion {
                    id: id.into(),
                    start,
                    duration: 0.1,
                    sample: "kick".into(),
                    mix: Default::default(),
                }],
            });
        }
        m.media_detail = Some("kick".into());
        m.media_expanded = ["a".into(), "c".into()].into();
        let select = |m: &mut Studio, id, mode| {
            let (ids, anchor) = m.reveal_selection(id, mode).unwrap();
            m.set_region_selection(ids);
            m.media_selection_anchor = anchor;
        };
        select(&mut m, "c", Replace);
        select(&mut m, "a", Range);
        assert_eq!(m.selection, ["a".into(), "c".into()].into());
        assert_eq!(m.media_selection_anchor.as_deref(), Some("c"));
        assert!(m.reveal_selection("b", Range).is_err());
        select(&mut m, "c", Range);
        assert_eq!(m.selection, ["c".into()].into());
        select(&mut m, "c", Toggle);
        assert!(m.selection.is_empty());
        m.selection.insert("other".into());
        select(&mut m, "a", AddRange);
        assert_eq!(m.selection, ["other".into(), "a".into(), "c".into()].into());
    }
    #[test]
    fn snapped_group_drag_preserves_timing_and_undo_across_tracks() {
        let mut model = studio();
        let mut project = fframes::SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            sections: Vec::new(),
            music: Some(Default::default()),
            tracks: vec![],
        };
        let mut clips = vec![];
        for (id, start) in [("first", 0.21), ("grabbed", 0.51), ("last", 1.25)] {
            let region = fframes::SampleRegion {
                id: id.into(),
                start,
                duration: 0.1,
                sample: "same.wav".into(),
                mix: Default::default(),
            };
            clips.push(Clip {
                region: Some(ClipRegion {
                    mix: Default::default(),
                    faded_shape: None,
                    id: id.into(),
                    seconds: start..start + 0.1,
                }),
                name: "same.wav".into(),
                frames: 0..4,
                waveform: None,
            });
            project.tracks.push(fframes::SampleLane {
                id: id.into(),
                name: id.into(),
                state: Default::default(),
                regions: vec![region],
            });
        }
        model.views[0].lanes.push(TimelineLane::packed(clips));
        let mut model = model.with_arrangement(Some(&project)).unwrap();
        model.snap = fframes::SnapDivision::Sixteenth;
        model.set_region_selection(["first".into(), "grabbed".into()].into());
        let layout = StudioLayout::new(1600., 900., model.audio_rows(), 1.78).unwrap();
        let bounds = layout.clip_bounds(&model.lanes()[1].clips[0], &model, 0.);
        assert_eq!(
            layout.trim_edge(&model, 1, 0, bounds.start + 1.),
            Some(true)
        );
        assert_eq!(layout.trim_edge(&model, 1, 0, bounds.end - 1.), Some(false));
        assert_eq!(
            layout.trim_edge(&model, 1, 0, (bounds.start + bounds.end) * 0.5),
            None
        );
        assert_eq!(model.drag_delta(1, 0, 0., model.snap), 0.);
        let delta = model.drag_delta(1, 0, 0.24, model.snap);
        let mut moved = project.clone();
        moved.move_selected_across(&model.selection, delta, 3., 1);
        let find = |p: &fframes::SampleArrangement, id: &str| {
            p.tracks
                .iter()
                .enumerate()
                .find_map(|(i, t)| t.regions.iter().find(|r| r.id == id).map(|r| (i, r.start)))
                .unwrap()
        };
        assert_eq!(find(&moved, "grabbed"), (2, 0.75));
        assert_eq!(find(&moved, "first").0, 1);
        assert!((0.75 - find(&moved, "first").1 - 0.30).abs() < 1e-12);
        model
            .history
            .record(crate::edit_history::ArrangementEdit::capture(
                &project,
                &moved,
                &model.selection,
            ));
        let (restored, _) = model.history.prepare(&moved, Direction::Undo).unwrap();
        for id in ["first", "grabbed", "last"] {
            assert_eq!(find(&project, id), find(&restored, id));
        }
    }

    #[test]
    fn packed_lane_inspector_follows_region_ownership_after_track_moves() {
        let mut model = studio();
        let mut arrangement = fframes::SampleArrangement::default();
        let mut clips = Vec::new();
        for (index, id) in ["a", "b", "c"].into_iter().enumerate() {
            let start = index as f64;
            let region = fframes::SampleRegion {
                id: id.into(),
                start,
                duration: 0.5,
                sample: "same.wav".into(),
                mix: Default::default(),
            };
            clips.push(Clip {
                region: Some(ClipRegion {
                    mix: Default::default(),
                    faded_shape: None,
                    id: id.into(),
                    seconds: start..start + 0.5,
                }),
                name: region.sample.clone(),
                frames: index * 30..index * 30 + 15,
                waveform: None,
            });
            arrangement.tracks.push(fframes::SampleLane {
                id: id.into(),
                name: id.into(),
                state: Default::default(),
                regions: vec![region],
            });
        }
        clips.reverse();
        model.views[0].lanes.push(TimelineLane::packed(clips));
        let mut model = model.with_arrangement(Some(&arrangement)).unwrap();
        model.select_lane_view(TimelineViewMode::PackedLanes);
        model.select_track(0);
        assert_eq!(model.packed_lane_tracks(), &[0, 1, 2]);
        let moved = arrangement.tracks[1].regions.pop().unwrap();
        arrangement.tracks[2].regions.push(moved);
        model.install_edit(arrangement, None);
        assert_eq!(model.packed_lane_tracks(), &[0, 2]);
    }

    #[test]
    fn hovered_string_uses_latest_start_and_excludes_ended_regions() {
        let mut model = studio();
        model.arrangement.tracks = vec![fframes::SampleLane {
            id: "t".into(),
            name: "Kick".into(),
            state: Default::default(),
            regions: [(1., "accent"), (0., "body")]
                .map(|(start, id)| fframes::SampleRegion {
                    id: id.into(),
                    start,
                    duration: 2.,
                    sample: format!("{id}.wav"),
                    mix: Default::default(),
                })
                .to_vec(),
        }];
        let info = model.string_info(0, 1.).unwrap();
        assert_eq!(
            (
                info.track_number,
                info.track_name,
                info.sample_name,
                info.region_count
            ),
            (1, "Kick", Some("accent.wav"), 2)
        );
        assert_eq!(model.string_info(0, 2.).unwrap().region_count, 1);
        let gap = model.string_info(0, 3.).unwrap();
        assert!(gap.region_id.is_none() && gap.sample_name.is_none());
        assert_eq!(gap.display_sample_name, Some("accent.wav"));
        assert_eq!(
            model.string_info(0, -0.1).unwrap().display_sample_name,
            None
        );
    }

    #[test]
    fn track_header_selection_respects_exclusive_cycle_edges() {
        let arrangement = fframes::SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            tracks: vec![fframes::SampleLane {
                id: "a".into(),
                name: "A".into(),
                state: Default::default(),
                regions: vec![],
            }],
            ..Default::default()
        };
        let mut m = studio().with_arrangement(Some(&arrangement)).unwrap();
        m.arrangement.tracks[0].regions = [
            ("touch-in", 0., 1.),
            ("over-in", 0.5, 1.),
            ("inside", 1., 1.),
            ("span", 0., 3.),
            ("over-out", 1.5, 1.),
            ("touch-out", 2., 1.),
        ]
        .map(|(id, start, duration)| fframes::SampleRegion {
            id: id.into(),
            start,
            duration,
            sample: "sample".into(),
            mix: Default::default(),
        })
        .to_vec();
        m.cycle_range = Some(1.0..2.0);
        m.selection.insert("other-track".into());
        assert!(m.select_header_regions(0, true));
        assert_eq!(
            m.selection,
            ["over-in", "inside", "span", "over-out"]
                .map(String::from)
                .into()
        );
        let ids = m.selected_track_ids();
        let cancelled = crate::edit_history::ArrangementEdit::delete_tracks(
            &mut m.arrangement,
            &ids,
            |count| {
                assert_eq!(count, 6);
                Ok(false)
            },
        )
        .unwrap();
        assert!(cancelled.is_none());
        assert_eq!(m.arrangement.tracks[0].regions.len(), 6);
        assert!(m.select_header_regions(0, false));
        assert_eq!(m.selection.len(), 6);
        m.cycle_range = Some(4.0..5.0);
        assert!(m.select_header_regions(0, true));
        assert!(m.selection.is_empty());
    }
    #[test]
    fn header_ranges_keep_anchor_and_leave_region_selection_intact() {
        let song = fframes::SampleArrangement {
            timing: Default::default(),
            tracks: ["a", "b", "c", "d", "e"]
                .map(|id| fframes::SampleLane {
                    id: id.into(),
                    name: id.into(),
                    state: Default::default(),
                    regions: vec![],
                })
                .into(),
            music: None,
            master_gain_db: None,
            sections: vec![],
        };
        let mut m = studio().with_arrangement(Some(&song)).unwrap();
        m.selection.insert("hit".into());
        m.select_track(1);
        m.extend_headers(3, true, false);
        assert_eq!(
            m.selected_track_ids(),
            ["b", "c", "d"].map(String::from).into()
        );
        m.extend_headers(2, true, false);
        assert_eq!(m.selected_track_ids(), ["b", "c"].map(String::from).into());
        m.extend_headers(4, false, true);
        m.extend_headers(3, true, true);
        assert_eq!(
            m.selected_track_ids(),
            ["b", "c", "d", "e"].map(String::from).into()
        );
        m.extend_headers(2, false, true);
        assert_eq!(
            m.selected_track_ids(),
            ["b", "d", "e"].map(String::from).into()
        );
        assert_eq!(m.selection, ["hit".to_string()].into());
        let revision = m.timeline_revision;
        m.select_track(m.selected_row().unwrap());
        assert!(m.timeline_revision > revision);
        assert_eq!(m.selected_track_ids().len(), 1);
        m.select_track(0);
        assert_eq!(m.selected_track_ids(), ["a".to_string()].into());
    }

    #[test]
    fn active_track_is_independent_of_marquee_selection_and_lane_view() {
        let lane = |id: &str| fframes::SampleLane {
            id: id.into(),
            name: id.into(),
            state: Default::default(),
            regions: vec![],
        };
        let arrangement = fframes::SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            sections: Vec::new(),
            music: None,
            tracks: vec![lane("kick"), lane("hats")],
        };
        let mut model = studio().with_arrangement(Some(&arrangement)).unwrap();
        assert_eq!(model.active_arrangement_track().unwrap().id, "kick");
        model.select_track(1);
        model.set_region_selection(["kick-hit".into(), "hat-hit".into()].into());
        model.select_lane_view(TimelineViewMode::PackedLanes);
        assert_eq!(model.selected_row(), None);
        assert_eq!(model.active_arrangement_track().unwrap().id, "hats");
        model.set_region_selection(Default::default());
        assert_eq!(model.active_arrangement_track().unwrap().id, "hats");
        assert!(
            studio()
                .with_arrangement(Some(&Default::default()))
                .unwrap()
                .active_arrangement_track()
                .is_none()
        );
    }

    #[test]
    fn cycle_drag_preserves_length_at_limits_and_keeps_the_opposite_edge_exact() {
        use fframes::SnapDivision::{Beat, Off};
        let mut model = studio();
        model.arrangement.music = Some(Default::default());
        model.cycle_range = Some(0.013..0.638);
        let duration = model.duration_seconds();
        assert_eq!(
            model.edited_cycle(CycleDragMode::Move, 0., -3., Beat),
            Some(0.0..0.625)
        );
        assert_eq!(
            model.edited_cycle(CycleDragMode::Move, 0., 100., Beat),
            Some(duration - 0.625..duration)
        );
        assert_eq!(
            model.edited_cycle(CycleDragMode::In, 0., 0.44, Beat),
            Some(0.5..0.638)
        );
        assert_eq!(
            model.edited_cycle(CycleDragMode::Out, 0., 0.874, Off),
            Some(0.013..0.874)
        );
        assert_eq!(model.edited_cycle(CycleDragMode::In, 0., 1., Off), None);
        assert_eq!(
            model.edited_cycle(CycleDragMode::Create, 0.874, 0.015, Off),
            Some(0.015..0.874)
        );
    }

    #[test]
    fn tracks_share_the_named_rows_and_seek_over_the_waveform() {
        let mut model = studio();
        let arrangement = fframes::SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            sections: Vec::new(),
            music: None,
            tracks: vec![fframes::SampleLane {
                id: "kick".into(),
                name: "Kick".into(),
                state: Default::default(),
                regions: vec![],
            }],
        };
        model = model.with_arrangement(Some(&arrangement)).unwrap();
        assert_eq!(model.active_arrangement_track().unwrap().id, "kick");
        let rows = model.lanes().as_ptr();
        model.select_lane_view(TimelineViewMode::Tracks);
        assert_eq!(model.lanes().as_ptr(), rows);
        assert_eq!(model.selected_row(), Some(0));
        let layout = StudioLayout::new(1200., 720., model.audio_rows(), 16. / 9.).unwrap();
        let (_, top, height) = layout.visible_rows(&model, 0).next().unwrap();
        assert_eq!(
            layout.hit(
                Point::new(layout.tracks().center_x(), top + height / 2.),
                &model
            ),
            Some(Control::ArrangeSeek)
        );
        assert!(
            layout
                .lane_buttons(&model)
                .any(|(mode, label, _)| mode == TimelineViewMode::Tracks && label == "Tracks")
        );
    }

    #[test]
    fn both_split_editors_allow_resizing_the_preview_and_lower_pane() {
        let mut m = studio();
        m.state.harmonic_visible = true;
        for sample in [false, true] {
            if sample {
                m.sample_stage.show(None);
            }
            let layout = |m: &Studio| {
                let mut ui = StudioLayout::new(1400., 1000., m.audio_rows(), 1.6).unwrap();
                ui.apply_view_state(&m.state, 1000., m.audio_rows());
                ui.apply_sample_editor_layout(m);
                ui
            };
            m.state.resize_lower_editor(260);
            for y in [60., 300., 180.] {
                m.state.resize_preview(y / 1000.);
                let ui = layout(&m);
                assert_eq!(ui.stage.bottom, y);
                assert_eq!(ui.harmonic_height, 260.);
                assert_eq!(
                    ui.hit(Point::new(700., y), &m),
                    Some(Control::PreviewTimelineDivider)
                );
            }
            m.state.resize_lower_editor(640);
            let tall = layout(&m);
            m.state.resize_preview(0.45);
            let wide = layout(&m);
            assert!(wide.stage.bottom > tall.stage.bottom);
            assert!(wide.harmonic_height >= 208.);
            assert!(wide.harmonic_height < tall.harmonic_height);
            m.state.resize_lower_editor(640);
            assert_eq!(layout(&m).stage.bottom, tall.stage.bottom);
        }
    }

    #[test]
    fn divider_gives_the_timeline_more_lanes_without_moving_time() {
        let mut layout = StudioLayout::new(1100., 720., 24, 16. / 9.).unwrap();
        let time_x = layout.frame_position(50, 100);
        let original_slots = layout.audio_slots;
        // The toolbar can wrap. Drag by eight lane heights from the actual divider.
        let divider_y = layout.stage.bottom - 8. * layout.zoom.lane;
        layout.set_stage_height(divider_y, 24);
        assert_eq!(layout.audio_slots, original_slots + 8);
        assert_eq!(layout.frame_position(50, 100), time_x);
        assert_eq!(
            layout.hit(Point::new(550., divider_y), &studio()),
            Some(Control::PreviewTimelineDivider)
        );
        layout.set_stage_height(900., 24);
        assert_eq!(layout.audio_slots, 1);
    }

    #[test]
    fn fixed_stems_keep_nonoverlapping_files_on_separate_rows() {
        let mut model = studio();
        model.views[0].lanes = vec![TimelineLane::packed(vec![
            Clip {
                region: None,
                name: "kick".into(),
                frames: 0..10,
                waveform: None,
            },
            Clip {
                region: None,
                name: "bass".into(),
                frames: 20..30,
                waveform: None,
            },
        ])];
        let mut model = model
            .with_preview_lanes(
                vec![
                    fframes::PreviewStemLane {
                        track_id: "bass".into(),
                        name: "Bass",
                        file: "bass",
                    },
                    fframes::PreviewStemLane {
                        track_id: "kick".into(),
                        name: "Kick",
                        file: "kick",
                    },
                ],
                vec![fframes::PreviewRegionLane {
                    track_id: "hit".into(),
                    name: "Hit",
                    stem: None,
                    regions: vec![],
                }],
                None,
            )
            .unwrap();
        assert!(model.view().kind == TimelineViewMode::Regions);
        model.cycle_lane_view();
        assert_eq!(
            model
                .lanes()
                .iter()
                .map(|l| l.label.as_str())
                .collect::<Vec<_>>(),
            ["Bass", "Kick"]
        );
        assert_eq!(model.lanes()[0].clips[0].frames, 20..30);
        assert_eq!(model.lanes()[1].clips[0].frames, 0..10);
        model.cycle_lane_view();
        assert!(model.view().kind == TimelineViewMode::PackedLanes);
        assert_eq!(model.audio_rows(), 1);
        let layout = StudioLayout::new(1000., 720., 24, 1.5).unwrap();
        let (_, y, _) = layout.visible_rows(&model, 0).next().unwrap();
        assert_eq!(
            layout.header_at(Point::new(20., y + 4.), &model, 0),
            Some(Control::TrackHeader(0))
        );
        let previous_track = model.state.selected_track_id.clone();
        model.select_track(0);
        assert_eq!(model.selected_packed_lane().unwrap().1.clips.len(), 2);
        assert_eq!(model.state.selected_track_id, previous_track);
        model.state.selected_track_height_expanded = true;
        assert_eq!(layout.visible_rows(&model, 0).next().unwrap().2, 3. * LANE);
        model.cycle_lane_view();
        assert!(model.view().kind == TimelineViewMode::Regions);
        assert!(model.selected_packed_lane().is_none());
        model.select_lane_view(TimelineViewMode::PackedLanes);
        assert_eq!(model.selected_row(), Some(0));
    }

    #[test]
    fn track_ids_survive_shared_files_labels_reordering_and_absent_views() {
        let stem = |id: &'static str| fframes::PreviewStemLane {
            track_id: id.into(),
            name: "Hit",
            file: "same.wav",
        };
        let region = |id: &'static str| fframes::PreviewRegionLane {
            track_id: id.into(),
            name: "Renamed",
            stem: Some("replacement.wav"),
            regions: vec![],
        };
        let mut model = studio()
            .with_preview_lanes(
                vec![stem("a"), stem("b")],
                vec![region("b"), region("extra")],
                None,
            )
            .unwrap();
        model.select_track(0);
        model.select_lane_view(TimelineViewMode::Stems);
        assert_eq!(model.selected_row(), Some(1));
        model.select_track(0);
        model.select_lane_view(TimelineViewMode::Regions);
        assert_eq!(model.selected_row(), None);
        model.select_lane_view(TimelineViewMode::PackedLanes);
        assert_eq!(model.selected_row(), None);
        model.select_lane_view(TimelineViewMode::Stems);
        assert_eq!(model.selected_row(), Some(0));
        for (result, mode) in [
            (
                studio().with_preview_lanes(vec![stem("a"), stem("a")], vec![], None),
                "Stems",
            ),
            (
                studio().with_preview_lanes(vec![], vec![region("a"), region("a")], None),
                "Regions",
            ),
        ] {
            let error = result.err().unwrap().to_string();
            assert!(error.contains(mode) && error.contains("\"a\""));
        }
    }

    #[test]
    fn resized_layout_preserves_view_preferences_across_modes() {
        let mut model = studio()
            .with_preview_lanes(
                vec![fframes::PreviewStemLane {
                    track_id: "kick".into(),
                    name: "Kick",
                    file: "k",
                }],
                vec![],
                None,
            )
            .unwrap();
        model.select_track(0);
        model.state.selected_track_height_expanded = true;
        model.state.track_header_width = 203.;
        model.state.preview_height_fraction = Some(0.4);
        model
            .state
            .viewport
            .adjust(ViewportAction::WiderRegions, 1200, 4800, ZoomInput::Step);
        for (width, height, mode) in [
            (1200., 720., TimelineViewMode::Stems),
            (900., 600., TimelineViewMode::PackedLanes),
            (1000., 680., TimelineViewMode::Stems),
        ] {
            model.select_lane_view(mode);
            let mut layout = StudioLayout::new(width, height, model.audio_rows(), 1.6).unwrap();
            layout.apply_view_state(&model.state, height, model.audio_rows());
            assert_eq!(layout.tracks().left, 203.);
            assert_eq!(layout.stage.bottom, height * 0.4);
            assert_eq!(layout.zoom.span, 0.5);
            assert!(model.state.selected_track_height_expanded);
            assert_eq!(
                model.selected_row(),
                (mode == TimelineViewMode::Stems).then_some(0)
            );
        }
    }

    #[test]
    fn follow_pages_at_edges_and_wraps_without_continuous_scrolling() {
        let mut zoom = TimelineViewport {
            start: 0.,
            span: 0.25,
            lane: LANE,
        };
        assert!(!zoom.page_to(99, 400));
        assert!(zoom.page_to(100, 400));
        assert_eq!(zoom.start, 0.25);
        assert!(!zoom.page_to(199, 400));
        assert!(zoom.page_to(350, 400));
        assert_eq!(zoom.start, 0.75);
        assert!(zoom.page_to(0, 400));
        assert_eq!(zoom.start, 0.);
    }

    #[test]
    fn selected_track_follows_identity_and_expands_only_its_own_lane() {
        let mut model = studio()
            .with_preview_lanes(
                vec![
                    fframes::PreviewStemLane {
                        track_id: "bass".into(),
                        name: "Bass",
                        file: "bass.flac",
                    },
                    fframes::PreviewStemLane {
                        track_id: "kick".into(),
                        name: "Kick",
                        file: "kick.flac",
                    },
                ],
                vec![
                    fframes::PreviewRegionLane {
                        track_id: "kick".into(),
                        name: "Kick",
                        stem: Some("kick.flac"),
                        regions: vec![],
                    },
                    fframes::PreviewRegionLane {
                        track_id: "bass".into(),
                        name: "Bass",
                        stem: Some("bass.flac"),
                        regions: vec![],
                    },
                ],
                None,
            )
            .unwrap();
        model.select_track(0);
        model.state.selected_track_height_expanded = true;
        model.select_lane_view(TimelineViewMode::Stems);
        assert_eq!(model.selected_row(), Some(1));
        let layout = StudioLayout::new(1000., 720., 24, 1.5).unwrap();
        let mut scroll = StudioScroll::default();
        layout.reveal_row(&model, 1, &mut scroll);
        let (row, y, height) = layout
            .visible_rows(&model, scroll.audio)
            .find(|(row, _, _)| *row == 1)
            .unwrap();
        assert_eq!(height, 3. * LANE);
        assert_eq!(
            layout.header_at(Point::new(20., y + height / 2.), &model, scroll.audio),
            Some(Control::TrackHeader(row))
        );
        model.select_lane_view(TimelineViewMode::PackedLanes);
        assert_eq!(model.selected_row(), None);
        model.select_lane_view(TimelineViewMode::Regions);
        assert_eq!(model.selected_row(), Some(0));
    }

    #[test]
    fn timeline_zoom_keeps_seek_and_playhead_aligned() {
        let mut layout = StudioLayout::new(1100., 720., 24, 16. / 9.).unwrap();
        let duration = 4800;
        let anchor = layout.frame_position(1200, duration);
        layout.zoom.adjust(
            ViewportAction::WiderRegions,
            1200,
            duration,
            ZoomInput::Step,
        );
        assert_eq!(layout.frame_position(1200, duration), anchor);
        assert_eq!(layout.frame_at(anchor, duration), 1200);
        layout
            .zoom
            .adjust(ViewportAction::PanLater, 1200, duration, ZoomInput::Step);
        assert_eq!(layout.frame_at(anchor, duration), 2400);
        layout.set_stage_height(160., 24);
        let slots = layout.audio_slots;
        layout
            .zoom
            .adjust(ViewportAction::TallerRows, 1200, duration, ZoomInput::Step);
        layout.set_stage_height(160., 24);
        assert!(layout.audio_slots < slots);
        layout
            .zoom
            .adjust(ViewportAction::Reset, 1200, duration, ZoomInput::Step);
        assert_eq!(layout.zoom.lane, LANE);
        assert_eq!(layout.frame_position(1200, duration), anchor);
    }

    #[test]
    fn media_column_spans_the_window_and_leaves_input_within_arrange() {
        let mut m = studio();
        m.state.media_open = true;
        m.state.native_arrange_menus = true;
        let mut layout = StudioLayout::new(1440., 850., 8, m.video_aspect).unwrap();
        for chat in [false, true] {
            m.state.agent_open = chat;
            layout.apply_view_state(&m.state, 850., 8);
            let media = layout.media_panel().unwrap();
            assert_eq!((media.top, media.bottom), (0., 850.));
            assert_eq!(media.right, layout.timeline.left);
            assert_eq!(media.right, layout.stage.left);
            assert_eq!(media.right, layout.transport.left);
            assert!(
                layout
                    .toolbar()
                    .all(|(_, _, r)| r.left >= media.right && r.right <= layout.timeline.right)
            );
            assert_eq!(
                layout.buttons()[1].1.center_x(),
                layout.transport.center_x()
            );
            let track = layout.tracks();
            assert!(track.left > media.right && track.right <= layout.timeline.right);
            assert_eq!(layout.frame_at(track.center_x(), 100), 50);
            assert_eq!(
                layout.header_width_at(track.left),
                layout.track_header_width
            );
        }
        m.state.media_open = false;
        layout.apply_view_state(&m.state, 850., 8);
        assert!(layout.media_panel().is_none());
        assert_eq!(layout.timeline.left, 0.);
    }

    #[test]
    fn agent_pane_reserves_a_full_height_column() {
        for width in [320., 800., 1200., 1600.] {
            let mut layout = StudioLayout::new(width, 720., 8, 16. / 9.).unwrap();
            let mut state = TimelineViewState {
                media_open: true,
                inspector_open: true,
                ..Default::default()
            };
            layout.apply_view_state(&state, 720., 8);
            let original = (
                layout.stage,
                layout.timeline,
                layout.media_panel(),
                layout.inspector(),
            );
            state.agent_open = true;
            layout.apply_view_state(&state, 720., 8);
            let panel = layout.agent_panel().unwrap();
            if width >= 800. {
                assert!((panel.width() - layout.media_panel().unwrap().width()).abs() < 0.001);
                assert_eq!(
                    layout.inspector().is_some(),
                    panel.left - layout.timeline.left >= 480.
                );
                if let Some(i) = layout.inspector() {
                    assert_eq!(i.right, panel.left);
                    assert_eq!((i.top, i.bottom), (0., 720.));
                    assert_eq!(i.left, layout.timeline.right);
                    assert_eq!(layout.tracks().right, i.left - MARGIN);
                }
            }
            assert_eq!(panel.top, 0.);
            assert_eq!(panel.right, width);
            let edge = layout.inspector().map_or(panel.left, |i| i.left);
            assert_eq!(edge, layout.stage.right);
            assert_eq!(edge, layout.timeline.right);
            assert_eq!(edge, layout.transport.right);
            assert_eq!(panel.bottom, 720.);
            assert!(layout.stage.width() > 0.);
            assert!(layout.tracks().width() > 0.);
            layout.apply_view_state(&state, 720., 8);
            assert_eq!(layout.agent_panel(), Some(panel));
            state.agent_open = false;
            layout.apply_view_state(&state, 720., 8);
            assert_eq!(layout.agent_panel(), None);
            assert_eq!(layout.stage.right, original.0.right);
            assert_eq!(layout.timeline.right, original.1.right);
            assert_eq!(
                layout.media_panel().unwrap().width(),
                original.2.unwrap().width()
            );
            assert_eq!(
                layout.inspector().map(|r| r.right),
                original.3.map(|r| r.right)
            );
        }
    }

    #[test]
    fn hiding_track_headers_reclaims_width_and_removes_the_divider() {
        let mut model = studio();
        model.state.inspector_open = true;
        model.state.track_header_width = 180.;
        let mut layout = StudioLayout::new(1000., 760., 8, 16. / 9.).unwrap();
        layout.apply_view_state(&model.state, 760., 8);
        let tracks = layout.tracks();
        let inspector = layout.inspector();

        model.state.track_headers_open = false;
        layout.apply_view_state(&model.state, 760., 8);
        assert!(!layout.track_headers_visible());
        assert_eq!(layout.tracks().left, 0.);
        assert_eq!(layout.tracks().right, tracks.right);
        assert_eq!(layout.inspector(), inspector);
        let y = tracks.top + RULER + SCENE_HEIGHT + 5.;
        assert_ne!(
            layout.hit(Point::new(1., y), &model),
            Some(Control::TrackHeaderDivider)
        );

        model.state.track_headers_open = true;
        layout.apply_view_state(&model.state, 760., 8);
        assert_eq!(layout.tracks(), tracks);
    }

    #[test]
    fn inspector_mixer_hit_targets_match_the_displayed_controls() {
        let mut model = studio();
        model.arrangement.master_gain_db = Some(-1.);
        model.arrangement.tracks.push(fframes::SampleLane {
            id: "mix".into(),
            name: "Balance".into(),
            state: Default::default(),
            regions: vec![],
        });
        model.state.selected_track_id = Some(fframes::PreviewTrackId("mix".into()));
        model.state.inspector_open = true;
        let mut layout = StudioLayout::new(1200., 700., 8, 16. / 9.).unwrap();
        layout.apply_view_state(&model.state, 700., 8);
        let panel = layout.inspector().unwrap();
        model.views[0].kind = TimelineViewMode::Regions;
        model.selection.insert("selected".into());
        for scroll in [0., 100.] {
            model.inspector_scroll = scroll;
            let header = StudioLayout::track_header(&model, panel).unwrap();
            let rows = StudioLayout::mixer_rows(&model, panel);
            assert_eq!(rows[0].0, "master_level");
            assert!(rows[0].3.bottom <= header.top);
            assert_eq!(
                layout.hit(Point::new(header.center_x(), header.top + 12.), &model),
                Some(Control::TrackName)
            );
            assert!(rows[1].3.top >= header.bottom);
            assert!(rows[3].3.bottom <= StudioLayout::inspector_body(&model, panel).top);
        }
        let rows = StudioLayout::mixer_rows(&model, panel);
        assert_eq!(rows.len(), 4);
        for (key, _, _, r) in rows {
            assert_eq!(
                layout.hit(Point::new(r.right - 12., r.center_y()), &model),
                Some(Control::MixerField(key))
            );
        }
    }

    #[test]
    fn media_drawer_does_not_shift_inspector_resize_coordinates() {
        let mut layout = StudioLayout::new(1200., 720., 8, 16. / 9.).unwrap();
        for media_open in [false, true] {
            let mut state = TimelineViewState {
                media_open,
                inspector_open: true,
                inspector_width: 156.,
                ..Default::default()
            };
            layout.apply_view_state(&state, 720., 8);
            let panel = layout.inspector().unwrap();
            assert_eq!(
                layout.hit(Point::new(panel.left, panel.center_y()), &studio()),
                Some(Control::InspectorDivider)
            );
            state.inspector_width = layout.dragged_inspector_width(panel.left - 130.);
            layout.apply_view_state(&state, 720., 8);
            let resized = layout.inspector().unwrap();
            assert_eq!(resized.width(), 286.);
            for y in [1., 719.] {
                assert_eq!(
                    layout.hit(Point::new(resized.left, y), &studio()),
                    Some(Control::InspectorDivider)
                );
            }
        }
    }

    #[test]
    fn eight_bar_string_tiles_share_track_hit_testing_including_the_last_partial_tile() {
        let mut model = studio();
        model.index.duration_in_frames = 33 * 30;
        model.arrangement.music = Some(Default::default()); // 120 BPM, eight bars = 16s
        model.arrangement.tracks = ["kick", "bass"]
            .map(|id| fframes::SampleLane {
                id: id.into(),
                name: id.into(),
                regions: vec![],
                state: Default::default(),
            })
            .to_vec();
        model.state.overview_style = crate::session::OverviewStyle::Strings;
        let controls = Controls::new();
        let mut surface = surfaces::raster_n32_premul((800, 800)).unwrap();
        for aspect in [16. / 9., 9. / 16.] {
            let mut l = StudioLayout::new(800., 800., 2, aspect).unwrap();
            l.apply_view_state(&model.state, 800., 2);
            let t = l.tracks();
            let top = t.top + RULER + SCENE_HEIGHT;
            let strip = if l.portrait {
                l.portrait_columns().0
            } else {
                Rect::from_ltrb(t.left, top, t.right, top + l.film_height)
            };
            l.draw_strings_overview(&Ink::new(surface.canvas(), &controls), &model, strip);
            let tiles = l.overview_strings.borrow();
            assert_eq!(tiles.len(), 3);
            for (rect, _) in tiles.iter() {
                for (i, fraction) in [0.27, 0.73].into_iter().enumerate() {
                    let pt = Point::new(rect.left + rect.width() * fraction, rect.center_y());
                    assert_eq!(l.hit(pt, &model), Some(Control::TrackString(i)));
                }
            }
            let first = tiles[0].0;
            let second = tiles[1].0;
            drop(tiles);
            model.state.string_levels = vec![0.9, 0.2];
            let ink = Ink::new(surface.canvas(), &controls);
            l.draw_live_strings(&ink, &model, 15.9, true);
            assert_eq!(l.live_overview_tile, Some(first));
            l.draw_live_strings(&ink, &model, 16., true);
            assert_eq!(l.live_overview_tile, Some(second));
            let point = Point::new(
                second.left + second.width() * 0.73,
                second.top + second.height() * 0.12,
            );
            assert_eq!(l.hit(point, &model), Some(Control::TrackString(1)));
            l.draw_live_strings(&ink, &model, 16., false);
            assert_eq!(l.live_overview_tile, None);
            assert_eq!(l.thumbnail_tier(&model, 2.), 0);
        }
    }

    #[test]
    fn hiding_overview_reclaims_space_without_moving_the_ruler() {
        let mut s = TimelineViewState {
            preview_height_fraction: Some(0.36),
            ..Default::default()
        };
        let mut l = StudioLayout::new(1280., 800., 64, 16. / 9.).unwrap();
        l.apply_view_state(&s, 800., 64);
        let slots = l.audio_slots;
        let track = l.tracks();
        assert!(l.thumbnail_slots(8).is_some());
        s.overview_visible = false;
        l.apply_view_state(&s, 800., 64);
        assert!(l.thumbnail_slots(8).is_none());
        assert_eq!(l.film_height, 0.);
        assert!(l.audio_slots > slots);
        assert_eq!(l.tracks(), track);
        s.overview_visible = true;
        l.apply_view_state(&s, 800., 64);
        assert_eq!(l.audio_slots, slots);
        assert!(l.thumbnail_slots(8).is_some());
        let mut p = StudioLayout::new(600., 800., 10, 9. / 16.).unwrap();
        s.overview_visible = false;
        p.apply_view_state(&s, 800., 10);
        assert!(p.thumbnail_slots(8).is_none());
        assert_eq!(p.portrait_columns().0.width(), 0.);
    }

    #[test]
    fn zoom_toolbar_actions_have_hit_targets_above_the_ruler() {
        for width in [320., 1200.] {
            let layout = StudioLayout::new(width, 720., 24, 16. / 9.).unwrap();
            let model = studio();
            let buttons = layout.toolbar().collect::<Vec<_>>();
            assert_eq!(
                buttons.iter().take(5).map(|b| b.1).collect::<Vec<_>>(),
                [
                    "Undo",
                    "Redo",
                    "Copy Cycle Range",
                    "Paste at Playhead",
                    "Select Regions in Cycle"
                ]
            );
            assert!(
                buttons
                    .iter()
                    .all(|(c, _, _)| *c != Control::ToggleInspector)
            );
            for (control, _, rect) in buttons {
                assert!(rect.bottom <= layout.tracks().top && rect.right <= width);
                let expected = match control {
                    Control::Zoom(
                        ViewportAction::WiderRegions
                        | ViewportAction::TallerRows
                        | ViewportAction::ShorterRows,
                    )
                    | Control::SnapPlayhead
                    | Control::FollowPlayhead
                    | Control::ProjectMedia
                    | Control::ToggleEnergy
                    | Control::ToggleHarmony
                    | Control::ToggleArrangeOverview
                    | Control::ArrangeOverviewStyle(_)
                    | Control::ToggleTrackWaveformDisplayNormalization => control,
                    _ => Control::Bar,
                };
                assert_eq!(layout.hit(rect.center(), &model), Some(expected));
            }
        }
    }

    #[test]
    fn pointer_seeks_snap_only_when_enabled_and_preserve_subframe_time() {
        use fframes::SnapDivision;
        let mut model = studio();
        model.arrangement.music = Some(fframes::MusicalGrid {
            bpm: 120.,
            ..Default::default()
        });
        model.snap = SnapDivision::Sixteenth;
        let layout = StudioLayout::new(1200., 720., 8, 16. / 9.).unwrap();
        let point = Point::new(
            layout.seconds_position(0.61, &model),
            layout.tracks().top + 2.,
        );
        let raw = layout.pointer_seconds(point, &model);
        assert!((raw - 0.61).abs() < 1e-5);
        assert_eq!(layout.pointer_seek_seconds(point, &model), raw);
        assert_eq!(
            layout.scrub_position(point, &model),
            layout.frame_at(point.x, model.index.duration_in_frames) as f64,
        );

        model.state.snap_playhead = true;
        assert_eq!(layout.pointer_seek_seconds(point, &model), 0.625);
        assert_eq!(
            layout.scrub_position(point, &model),
            0.625 * model.index.fps as f64
        );
        model.snap = SnapDivision::Adaptive;
        assert_eq!(
            layout.pointer_seek_seconds(point, &model),
            model.snap_time(raw, layout.effective_snap(&model)),
        );
        model.snap = SnapDivision::Off;
        assert_eq!(layout.pointer_seek_seconds(point, &model), raw);
        model.snap = SnapDivision::Beat;
        model.arrangement.music = None;
        assert_eq!(layout.pointer_seek_seconds(point, &model), raw);
    }

    #[test]
    fn native_arrange_toolbar_shares_the_row_when_it_fits() {
        let mut model = studio();
        model.arrangement.music = Some(Default::default());
        for width in [800., 1000., 1092., 1200.] {
            let mut layout = StudioLayout::new(width, 720., 8, 16. / 9.).unwrap();
            layout.native_arrange_menus = true;
            let p = layout.panel_buttons(&model).collect::<Vec<_>>();
            let headers = p[1].2;
            assert_eq!(
                headers.top - layout.transport.bottom,
                ARRANGE_TOOLBAR_PADDING
            );
            if width >= 1000. {
                let divider = layout.transport.bottom + toolbar_height(width, true) - 1.;
                assert_eq!(divider - headers.bottom, ARRANGE_TOOLBAR_PADDING);
            }
            for (c, _, r) in [p[0], p[3]] {
                assert_eq!(r.center_y(), layout.transport.center_y());
                assert_eq!(
                    layout.hit(r.center(), &model),
                    Some(layout.text_button_state(c, &model).hit(c))
                );
            }
            for (control, _, r) in layout.toolbar() {
                if width >= 1000. {
                    assert_eq!(r.center_y(), headers.center_y());
                    assert!(r.right < headers.left);
                } else {
                    assert!(r.top > headers.bottom);
                }
                assert_eq!(layout.hit(r.center(), &model), Some(control));
            }
        }
    }

    #[test]
    fn native_arrange_menus_leave_the_ruler_and_snap_reachable() {
        use crate::controls::ArrangeGroup::*;
        let mut model = studio();
        model.arrangement.music = Some(Default::default());
        model.state.agent_open = true;
        for width in [320., 800., 1200., 1600.] {
            let mut layout = StudioLayout::new(width, 720., 8, 16. / 9.).unwrap();
            layout.apply_view_state(&model.state, 720., 8);
            let inline_height = toolbar_height(layout.timeline.width(), false);
            model.state.native_arrange_menus = true;
            layout.apply_view_state(&model.state, 720., 8);
            let buttons = layout.toolbar().collect::<Vec<_>>();
            let expected = [Edit, Cycle, Track, Region, View, Analyze]
                .map(Control::ArrangeMenu)
                .into_iter()
                .chain([Control::Ruler, Control::ArrangeMenu(Snap)]);
            assert!(buttons.iter().map(|b| b.0).eq(expected));
            assert!(toolbar_height(layout.timeline.width(), true) < inline_height);
            for (control, _, bounds) in buttons {
                assert!(bounds.right <= layout.timeline.right);
                assert!(bounds.bottom <= layout.tracks().top);
                assert_eq!(layout.hit(bounds.center(), &model), Some(control));
            }
            model.state.native_arrange_menus = false;
        }
    }

    #[test]
    fn view_buttons_select_one_view_and_share_the_keyboard_selection() {
        let mut model = studio();
        for kind in [TimelineViewMode::Stems, TimelineViewMode::Regions] {
            model.views.insert(
                0,
                LaneView {
                    kind,

                    lanes: Vec::new(),
                },
            );
        }
        for width in [320., 800., 1200.] {
            let layout = StudioLayout::new(width, 720., 24, 16. / 9.).unwrap();
            let buttons: Vec<_> = layout.lane_buttons(&model).collect();
            for (mode, label, rect) in &buttons {
                assert_eq!(rect.width(), transport_buttons::VIEW_TAB_WIDTH);
                assert_eq!(
                    Some(*label),
                    transport_buttons::label(Control::LaneView(*mode))
                );
            }
            for pair in buttons.windows(2) {
                assert_eq!(pair[1].2.left - pair[0].2.right, 0.);
            }
            let panels = layout.panel_buttons(&model).collect::<Vec<_>>();
            let [media, headers, inspector, agent] = panels.as_slice() else {
                panic!("Expected four pane toggles")
            };
            {
                assert_eq!(agent.0, Control::AgentPane);
                assert!(media.2.right <= agent.2.left && agent.2.right <= buttons[0].2.left);
                assert_eq!(
                    (inspector.0, media.0),
                    (Control::ToggleInspector, Control::ProjectMedia)
                );
                assert!(media.2.right <= inspector.2.left && media.2.right <= buttons[0].2.left);
                assert_eq!(inspector.2.center_y(), buttons[0].2.center_y());
                for (c, _, r) in [inspector, media, headers, agent] {
                    assert_eq!(
                        layout.hit(r.center(), &model),
                        Some(layout.text_button_state(*c, &model).hit(*c))
                    );
                }
            }
            for (kind, _, rect) in buttons {
                assert_eq!(
                    layout.hit(rect.center(), &model),
                    Some(Control::LaneView(kind))
                );
                model.select_lane_view(kind);
                model.select_lane_view(kind);
                assert_eq!(model.view().kind, kind);
            }
            model.cycle_lane_view();
            assert_eq!(model.view().kind, TimelineViewMode::Regions);
        }
    }

    #[test]
    fn navigation_uses_resolved_starts_and_skips_unreachable_scenes() {
        let mut studio = studio();
        studio.video_scenes = studio.index.scenes.clone();
        let at = |frame: f64| frame / 30.;
        assert_eq!(studio.adjacent_scene(at(49.), true), Some(at(50.)));
        assert_eq!(studio.adjacent_scene(at(50.), false), Some(0.));
        assert_eq!(studio.adjacent_scene(at(51.), false), Some(at(50.)));
        assert_eq!(studio.adjacent_scene(at(50.), true), None);
        assert_eq!(studio.adjacent_scene(0., false), None);
    }

    #[test]
    fn transport_divider_stays_behind_agent_tooltip() {
        let controls = Controls::new();
        let model = studio();
        let layout = StudioLayout::new(1200., 720., 4, 1.6).unwrap();
        let now = Instant::now();
        let state = ControlsState {
            playing: false,
            hovered: None,
            portrait_pointer: None,
            toolbar_focus: Some(Control::AgentPane),
            frame: 0,
            duration_in_frames: 100,
            fps: 30,
            fullscreen: false,
            motion: crate::motion::Motion::new(
                crate::motion::Intent {
                    studio: true,
                    dock: false,
                    playing: false,
                    cycle_enabled: false,
                    hovered: None,
                    pressed: None,
                },
                crate::motion::Timing::DEFAULT,
                now,
            )
            .sample(now),
        };
        let mut surface = surfaces::raster_n32_premul((1200, 720)).unwrap();
        let ui = Ink::new(surface.canvas(), &controls);
        layout.draw_transport(&ui, &controls, &state, &model);
        let rect = layout
            .panel_buttons(&model)
            .find(|(c, _, _)| *c == Control::AgentPane)
            .unwrap()
            .2;
        let x = rect.center_x() as i32;
        let y = layout.transport.bottom as i32 - 1;
        let pixels = surface.peek_pixels().unwrap();
        assert_eq!(pixels.get_color((x, y)), TEXT);
        assert_eq!(pixels.get_color((x + 50, y)), LINE);
    }

    #[test]
    fn cached_timeline_matches_fresh_draws_after_scene_scroll_thumbnail_and_scale_changes() {
        let controls = Controls::new();
        let mut model = studio();
        model.thumbnails = vec![None];
        model.thumbnail_arrivals = vec![None];
        model.views[0].lanes = (0..4)
            .map(|i| {
                TimelineLane::packed(vec![Clip {
                    region: None,
                    name: format!("Audio {i}"),
                    frames: i * 10..100,
                    waveform: None,
                }])
            })
            .collect();
        let mut scroll = StudioScroll::default();
        let mut state = ControlsState {
            playing: false,
            hovered: None,
            portrait_pointer: None,
            toolbar_focus: None,
            frame: 0,
            duration_in_frames: 100,
            fps: 30,
            fullscreen: false,
            motion: crate::motion::Motion::new(
                crate::motion::Intent {
                    studio: true,
                    dock: false,
                    playing: true,
                    cycle_enabled: true,
                    hovered: None,
                    pressed: None,
                },
                crate::motion::Timing::DEFAULT,
                Instant::now(),
            )
            .sample(Instant::now()),
        };
        let draw = |layout: &mut StudioLayout,
                    state: &ControlsState,
                    model: &Studio,
                    scroll: &StudioScroll,
                    scale: f32,
                    cached: bool| {
            let size = (800. * scale) as i32;
            let info = ImageInfo::new_n32_premul((size, size), None);
            let mut surface = surfaces::raster(&info, None, None).unwrap();
            let canvas = surface.canvas();
            canvas.clear(Color::BLACK);
            canvas.scale((scale, scale));
            if cached {
                layout.draw(canvas, &controls, state, model, scroll);
            } else {
                let ui = Ink::new(canvas, &controls);
                layout.draw_tracks(&ui, state, model, scroll);
                layout.draw_transport(&ui, &controls, state, model);
                layout.draw_playhead(&ui, state);
            }
            let mut pixels = vec![0; (size * size * 4) as usize];
            assert!(surface.read_pixels(&info, &mut pixels, size as usize * 4, (0, 0)));
            pixels
        };
        // A zoomed stem extends off-screen. Its waveform must stay out of the header.
        let mut clipped = StudioLayout::new(800., 800., 4, 1.6).unwrap();
        clipped
            .zoom
            .adjust(ViewportAction::WiderRegions, 50, 100, ZoomInput::Step);
        let before = draw(&mut clipped, &state, &model, &scroll, 1., false);
        let mut path = PathBuilder::new();
        path.move_to((0., 0.))
            .line_to((1., 0.))
            .line_to((1., 1.))
            .line_to((0., 1.))
            .close();
        model.views[0].lanes[0].clips[0].waveform = Some(Waveform {
            shape: path.detach().with_offset((0., -1.)),
            peak: 0.25,
            relative_peaks: vec![1.].into(),
        });
        let after = draw(&mut clipped, &state, &model, &scroll, 1., false);
        assert!(before != after);
        for (left, right) in before.chunks_exact(3200).zip(after.chunks_exact(3200)) {
            assert_eq!(&left[..138 * 4], &right[..138 * 4]);
        }
        // Compare only the lane pixels so the toolbar highlight cannot satisfy this check.
        let clip = model.views[0].lanes[0].clips[0].clone();
        let mut modes = studio();
        for kind in [
            TimelineViewMode::PackedLanes,
            TimelineViewMode::Regions,
            TimelineViewMode::Stems,
        ] {
            let lanes = vec![TimelineLane::packed(vec![clip.clone()])];
            if kind == TimelineViewMode::PackedLanes {
                modes.views[0].lanes = lanes;
            } else {
                modes.views.push(LaneView { kind, lanes });
            }
        }
        modes.views.push(LaneView {
            kind: TimelineViewMode::Tracks,
            lanes: vec![],
        });
        for mode in [
            TimelineViewMode::Regions,
            TimelineViewMode::Tracks,
            TimelineViewMode::PackedLanes,
            TimelineViewMode::Stems,
        ] {
            modes.select_lane_view(mode);
            let mut layout = StudioLayout::new(800., 800., 1, 1.6).unwrap();
            let (_, top, height) = layout.visible_rows(&modes, 0).next().unwrap();
            let strip = (top as usize * 3200)..((top + height) as usize * 3200);
            let original = draw(&mut layout, &state, &modes, &scroll, 1., true);
            modes.state.track_waveform_display_normalized = true;
            let enlarged = draw(&mut layout, &state, &modes, &scroll, 1., true);
            assert!(original[strip.clone()] != enlarged[strip], "{mode:?}");
            modes.state.track_waveform_display_normalized = false;
            assert_eq!(
                original,
                draw(&mut layout, &state, &modes, &scroll, 1., true)
            );
        }
        // Check that the icon itself is visible inside each tab, excluding its border.
        let mut radio_model = studio();
        for kind in [TimelineViewMode::Regions, TimelineViewMode::Stems] {
            radio_model.views.push(LaneView {
                kind,
                lanes: vec![],
            });
        }
        let mut layout = StudioLayout::new(800., 800., 24, 16. / 9.).unwrap();
        layout.set_track_header_width(194.);
        for _ in 0..3 {
            let pixels = draw(&mut layout, &state, &radio_model, &scroll, 1., true);
            assert_eq!(layout.tracks().left, 194.);
            assert_eq!(
                layout.hit(Point::new(194., layout.tracks().center_y()), &radio_model),
                Some(Control::TrackHeaderDivider)
            );
            for (kind, _, rect) in layout.lane_buttons(&radio_model) {
                let sample = |x: f32, y: f32| pixels[(y as usize * 800 + x as usize) * 4];
                let fill = sample(rect.center_x(), rect.top + 4.);

                if kind == radio_model.view().kind {
                    assert_eq!(fill, 51, "selected tab is highlighted");
                } else {
                    assert_eq!(fill, 41, "idle tab shows the shared strip");
                }
                let mut ink_pixels = 0;
                for y in rect.center_y() as usize - 8..rect.center_y() as usize + 8 {
                    for x in rect.center_x() as usize - 8..rect.center_x() as usize + 8 {
                        if pixels[(y * 800 + x) * 4] > fill + 35 {
                            ink_pixels += 1;
                        }
                    }
                }
                assert!(
                    ink_pixels > 12,
                    "{kind:?} icon must be visible inside its tab"
                );
            }
            radio_model.cycle_lane_view();
        }
        for aspect in [16. / 9., 9. / 16.] {
            let mut layout = StudioLayout::new(800., 800., 4, aspect).unwrap();
            for scale in [1., 1.25, 2.] {
                let mut first_id = None;
                for frame in [0, 1, 49, 50, 59, 60, 99, 0] {
                    state.frame = frame;
                    assert!(
                        draw(&mut layout, &state, &model, &scroll, scale, true)
                            == draw(&mut layout, &state, &model, &scroll, scale, false),
                        "aspect={aspect}, frame={frame}, scale={scale}"
                    );
                    let id = layout.timeline_cache.as_ref().unwrap().image.unique_id();
                    if frame == 0 {
                        first_id = Some(id);
                    } else if frame == 1 {
                        assert_eq!(first_id, Some(id));
                    }
                }
            }
            scroll.audio = 1;
            let mut thumbnail = surfaces::raster_n32_premul((20, 10)).unwrap();
            thumbnail.canvas().clear(Color::RED);
            for updated_thumbnail in [false, true] {
                if updated_thumbnail {
                    // arrived long ago: its fade-in is over, so the cached and the fresh
                    // draw show it the same way
                    let arrival = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
                    model.set_thumbnail(0, thumbnail.image_snapshot(), arrival);
                }
                assert!(
                    draw(&mut layout, &state, &model, &scroll, 2., true)
                        == draw(&mut layout, &state, &model, &scroll, 2., false),
                    "aspect={aspect}, updated_thumbnail={updated_thumbnail}"
                );
            }
            // The panel slides while the views change: a moved canvas gets a fresh cache
            scroll.audio = 0;
            model.thumbnails[0] = None;
        }
    }

    #[test]
    fn plain_scroll_accumulates_small_deltas_without_sticking_at_edges() {
        let mut scroll = StudioScroll::default();
        scroll.advance_rows(-10., 3);
        for _ in 0..4 {
            scroll.advance_rows(0.25, 3);
        }
        assert_eq!(scroll.audio, 1);
        scroll.advance_rows(10.5, 3);
        assert_eq!(scroll.audio, 3);
        scroll.advance_rows(-1., 3);
        assert_eq!(scroll.audio, 2);
    }

    #[test]
    fn scroll_zoom_keeps_pointer_time_and_respects_limits() {
        let mut v = TimelineViewport::default();
        for factor in [1.01_f32, 1.27, 2., 1000., 0.9, 0.001] {
            let anchor = v.start + 0.73 * v.span;
            let (action, magnitude) = if factor >= 1. {
                (ViewportAction::WiderRegions, factor)
            } else {
                (ViewportAction::NarrowerRegions, factor.recip())
            };
            v.adjust(
                action,
                0,
                4800,
                ZoomInput::Scroll {
                    anchor: 0.73,
                    magnitude,
                },
            );
            assert!((v.start + 0.73 * v.span - anchor).abs() < 1e-6);
            assert!((1. / 128. ..=1.).contains(&v.span));
            assert_eq!(v.lane, LANE);
        }
        assert!(!v.zoom_at(0., 0.5, 4800));
    }

    #[test]
    fn tempo_and_meter_have_separate_transport_targets_at_all_widths() {
        let mut model = studio();
        model.editable_arrangement = true;
        for width in [360., 640., 1200.] {
            let layout = StudioLayout::new(width, 700., 2, model.video_aspect).unwrap();
            let (tempo, meter, stacked) = layout.grid_fields(&model);
            assert_eq!(stacked, width < 1200.);
            assert!(tempo.right <= meter.left && meter.right < layout.buttons()[0].1.left);
            for (rect, field) in [(tempo, GridField::Tempo), (meter, GridField::Meter)] {
                assert_eq!(
                    layout.hit(rect.center(), &model),
                    Some(Control::GridField(field))
                );
            }
        }
    }

    #[test]
    fn timeline_seek_and_hit_regions_agree_across_sizes() {
        let model = studio();
        for width in [320., 440., 460., 560., 1280.] {
            let layout = StudioLayout::new(width, 700., 2, model.video_aspect).unwrap();
            let track = layout.tracks();
            assert_eq!(layout.hit(track.center(), &model), Some(Control::Timeline));
            assert_eq!(layout.hit(layout.stage.center(), &model), None);
            assert_eq!(layout.stage.top, 0.);
            let buttons = layout.buttons();
            assert_eq!(buttons[1].1.center_x(), width / 2.);
            assert!(
                buttons
                    .windows(2)
                    .all(|pair| pair[0].1.right <= pair[1].1.left)
            );
            assert!(layout.focus_hit(layout.restore.center()));
            assert_eq!(layout.hit(layout.restore.center(), &model), None);
            assert_eq!(layout.frame_at(track.left - 1., 100), 0);
            assert_eq!(layout.frame_at(track.right, 100), 99);
            assert_eq!(layout.frame_at(track.center_x(), 100), 50);
            assert_eq!(layout.frame_at(track.right, 1), 0);
            assert_eq!(layout.frame_at(track.right, 0), 0);
            let scene = Point::new(track.center_x() + 1., track.top + RULER + SCENE_HEIGHT / 2.);
            assert_eq!(layout.hit(scene, &model), Some(Control::Scene(50)));
            assert_eq!(layout.stage.left, 0.);
            assert!(track.bottom < 700.);
            for (control, rect) in layout.buttons() {
                assert_eq!(layout.hit(rect.center(), &model), Some(control));
            }
        }
        let compact = StudioLayout::new(320., 240., 2, model.video_aspect).unwrap();
        assert_eq!(compact.timeline.bottom, 240.);
        assert_eq!(compact.audio_slots, 0);
        assert!(StudioLayout::new(300., 200., 0, model.video_aspect).is_none());
    }

    #[test]
    fn portrait_uses_the_left_timeline_for_scenes_and_vertical_seeking() {
        let model = studio();
        for (width, height) in [(765., 720.), (1280., 720.), (405., 720.), (320., 240.)] {
            let ui = StudioLayout::new(width, height, 2, 9. / 16.).unwrap();
            let track = ui.tracks();
            let (film, scenes, audio) = ui.portrait_columns();
            assert!(ui.portrait);
            assert_eq!(ui.stage.top, 0.);
            assert_eq!(ui.stage.left, ui.timeline.right);
            assert!(
                track.right < ui.stage.left
                    && film.right < scenes.left
                    && scenes.right < audio.left
            );
            assert_eq!(ui.hit(ui.stage.center(), &model), None);
            assert_eq!(ui.frame_at(ui.time_axis(film.center()), 100), 50);
            assert_eq!(ui.frame_at(track.top - 10., 100), 0);
            assert_eq!(ui.frame_at(track.bottom + 10., 100), 99);
            assert_eq!(ui.hit(film.center(), &model), Some(Control::Timeline));
            assert_eq!(ui.hit(scenes.center(), &model), Some(Control::Scene(50)));
            assert_eq!(ui.buttons()[1].1.center_x(), ui.transport.center_x());
            for (control, button) in ui.buttons() {
                assert_eq!(ui.hit(button.center(), &model), Some(control));
            }
            if width == 765. {
                assert_eq!(ui.stage, Rect::from_ltrb(360., 0., 765., 720.));
            }
        }
        assert!(!StudioLayout::new(405., 720., 2, 16. / 9.).unwrap().portrait);
        assert!(!StudioLayout::new(405., 720., 2, 1.).unwrap().portrait);
    }

    #[test]
    fn waveform_uses_both_channels_and_the_selected_source_interval() {
        let data = PreloadedAudioData {
            sample_rate: 512,
            samples: vec![0.; 1024].into(),
            right: Some([vec![0.; 512], vec![0.75; 512]].concat().into()),
        };
        assert_eq!(waveform(&data, 0., 1., false).peak, 0.);
        assert_eq!(waveform(&data, 1., 1., false).peak, 0.75);
        assert_eq!(waveform(&data, 2., 1., false).peak, 0.);
        for (reverse, expected) in [(false, [0., -1.]), (true, [-1., 0.])] {
            let shape = waveform_bins(&data, 0.5, 1., 2, reverse).shape;
            let pts = shape.points();
            assert_eq!([pts[1].y, pts[2].y], expected);
        }
    }

    #[test]
    fn overlapping_audio_stacks_and_reuses_the_first_free_lane() {
        let clips = [15..18, 0..32, 3..5, 5..7].map(|frames| Clip {
            region: None,
            name: String::new(),
            waveform: None,
            frames,
        });
        let lanes = pack_clips(Vec::from(clips));
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0][0].frames, 0..32);
        assert_eq!(
            lanes[1]
                .iter()
                .map(|clip| clip.frames.clone())
                .collect::<Vec<_>>(),
            [3..5, 5..7, 15..18]
        );
    }
}

pub(crate) struct HeaderSweep {
    pub button: crate::controls::TrackButton,
    pub enabled: bool,
    pub ids: std::collections::BTreeSet<String>,
    pub last_y: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct MixerDrag {
    pub kind: &'static str,
    pub id: String,
    pub initial: f32,
    pub value: f32,
    pub origin_y: f32,
    pub moved: bool,
}
