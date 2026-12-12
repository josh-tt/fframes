mod agent_controls;
#[cfg(any(target_os = "macos", windows))]
mod inspector_web;
#[cfg(any(target_os = "macos", windows))]
mod library_web;
#[cfg(any(target_os = "macos", windows))]
mod native_menu;
pub(crate) mod project_controls;
#[cfg(target_os = "macos")]
mod required_tags;
mod sample_automation;
mod session_controls;

use fframes_skia_renderer::skia_safe::Contains;

use std::fmt::Write as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key, NamedKey};
use winit::window::{CursorIcon, Fullscreen, Window, WindowId};

use crate::controls::{Control, ControlsState, format_time};
use crate::edit_history::{ArrangementEdit, Direction};
use crate::error::PlayerError;
use crate::motion::{Intent, Motion, Timing};
use crate::musical_controls::{GridEdit, GridField};
use crate::options::PlayerBackend;
use crate::presenter::Presenter;
use crate::scheduler::Scheduler;
use crate::studio::{CycleDrag, CycleDragMode, Studio, StudioLayout, ZoomInput};
use fframes_skia_renderer::skia_safe::Point;

fn scroll_zoom_delta(delta: MouseScrollDelta, scale: f64) -> (f32, f32) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => (x / 4., y / 4.),
        MouseScrollDelta::PixelDelta(d) => {
            // With macOS natural scrolling, finger motion up/left produces
            // negative precise deltas. Only zoom uses this gesture convention.
            let unit = if cfg!(target_os = "macos") {
                -160.
            } else {
                160.
            } * scale;
            ((d.x / unit) as f32, (d.y / unit) as f32)
        }
    }
}

/// The focus dock hides after this long without pointer movement while playing.
const CONTROLS_IDLE_TIMEOUT: Duration = Duration::from_millis(2500);
/// Redraw interval while something of the chrome is moving.
const MOTION_FRAME: Duration = Duration::from_micros(8333);

/// A frame worker finished a playback or filmstrip job.
pub(crate) enum FrameReady {
    Playback,
    Failed { position: u64, epoch: u64 },
    Thumbnail(usize, fframes_skia_renderer::skia_safe::Image),
}

pub(crate) enum PlayerEvent {
    AgentWake,
    #[cfg(any(target_os = "macos", windows))]
    NativeMenu(muda::MenuId),
    Frame(u64, FrameReady),
    Session(
        u64,
        Option<String>,
        crate::session::SessionCommand,
        std::sync::mpsc::Sender<crate::session::Reply>,
    ),
}

/// Playback clock in player positions (see `scheduler`), driven by wall time.
struct Clock {
    fps: f64,
    anchor_position: f64,
    /// `Some` while playing.
    anchor_instant: Option<Instant>,
}

impl Clock {
    fn position(&self) -> u64 {
        self.exact_position() as u64
    }

    fn exact_position(&self) -> f64 {
        match self.anchor_instant {
            Some(instant) => self.anchor_position + instant.elapsed().as_secs_f64() * self.fps,
            None => self.anchor_position,
        }
    }

    fn is_playing(&self) -> bool {
        self.anchor_instant.is_some()
    }

    fn set(&mut self, position: f64, playing: bool) {
        self.anchor_position = position;
        self.anchor_instant = playing.then(Instant::now);
    }

    /// When the next frame is due.
    fn next_frame_at(&self) -> Option<Instant> {
        let instant = self.anchor_instant?;
        let next = (self.exact_position().floor() + 1.) - self.anchor_position;
        Some(instant + Duration::from_secs_f64(next / self.fps))
    }
}

pub(crate) struct AppConfig<'a, 'media> {
    pub media: Option<&'media dyn fframes::MediaProvider<'media>>,
    pub studio: Studio,
    pub save_regions: &'a dyn Fn(&fframes::SampleArrangement) -> Result<(), String>,
    pub on_selection: &'a dyn Fn(&fframes::SampleArrangement, &std::collections::BTreeSet<String>),
    pub title: &'a str,
    pub window_size: LogicalSize<u32>,
    pub fit_portrait_to_screen: bool,
    pub backend: PlayerBackend,
    pub vsync: bool,
    pub fps: usize,
    pub duration_in_frames: usize,
    pub background: fframes::Color,
    pub cycle_enabled: bool,
    pub autoplay: bool,
    pub start_frame: usize,
}

/// Window-owned objects retained while the playback workers rebuild for the same song.
pub(crate) struct EditSurface {
    presenter: Presenter,
    #[cfg(any(target_os = "macos", windows))]
    menu: Option<native_menu::NativeMenu>,
    agent: agent_controls::AgentPanel,
    frame: Option<(u64, fframes::usvgr::Tree)>,
    thumbnails: Vec<Option<fframes_skia_renderer::skia_safe::Image>>,
    studio_open: bool,
    motion: Motion,
}

pub(crate) struct App<'s, 'media> {
    pub(crate) generation: u64,
    pub(crate) agent: agent_controls::AgentPanel,
    #[cfg(any(target_os = "macos", windows))]
    native_menu: Option<native_menu::NativeMenu>,
    #[cfg(any(target_os = "macos", windows))]
    pool_popup_pending: bool,
    config: AppConfig<'s, 'media>,
    scheduler: &'s Scheduler,
    #[cfg(feature = "audio")]
    audio: Option<&'s crate::audio::AudioOutput>,
    #[cfg(feature = "audio")]
    pub(super) audition_output: Option<&'s crate::audio::AudioOutput>,

    pub(crate) window: Option<Rc<Window>>,
    /// The tree on screen. Skia copies its video frames to the GPU during the flush.
    current: Option<(u64, fframes::usvgr::Tree)>,
    presenter: Option<Presenter>,
    redraw_pending: bool,
    thumbnail_tier: u8,
    pub(crate) error: Option<PlayerError>,

    clock: Clock,
    cycle_enabled: bool,
    /// Whether this playback pass can still cross Cycle Out.
    cycle_wrap_active: bool,
    /// Toggled with `b`.
    controls_enabled: bool,
    controls_visible: bool,
    motion: Motion,
    /// Something of the chrome moved at the last check: one more frame then draws the
    /// settled values, even when that frame was late.
    was_animating: bool,
    needs_redraw: bool,

    cursor: PhysicalPosition<f64>,
    cursor_inside: bool,
    /// The pointer is hidden with the dock while the video plays in the focus view.
    cursor_hidden: bool,
    last_pointer_activity: Instant,
    last_mixer_click: Option<(&'static str, String, Instant)>,
    last_grid_click: Option<(GridField, Point, Instant)>,
    toolbar_focus: Option<Control>,
    #[cfg(target_os = "macos")]
    tag_editor: Option<required_tags::Editor>,
    hovered: Option<Control>,
    /// The button under a held pointer.
    pressed: Option<Control>,
    drag: Option<Control>,
    library_drag: Option<(crate::projects::library::Source, Point)>,
    scene_press_axis: f32,
    modifiers: winit::keyboard::ModifiersState,
    /// The newest destination under the pointer while a native frame is being prepared.
    // Exact frame position of the latest ruler pointer, including fractional frames.
    scrub_target: Option<f64>,
    studio_open: bool,
    track_list_focused: bool,
    media_focused: bool,
    pending_roll: Option<project_controls::PendingRoll>,
    next_roll: Option<project_controls::Prediction>,
    region_save_error: Option<String>,

    stats_since: Instant,
    /// New frames drawn into the window since `stats_since`. Frames taken from the
    /// scheduler can be replaced before a redraw, so they are not counted.
    frames_shown: usize,
    /// The position of the frame last drawn into the window.
    presented: Option<u64>,
    shown_fps: f64,
    title_updated_at: Instant,
}

impl<'s, 'media> App<'s, 'media> {
    pub(crate) fn new(
        config: AppConfig<'s, 'media>,
        scheduler: &'s Scheduler,
        #[cfg(feature = "audio")] audio: Option<&'s crate::audio::AudioOutput>,
    ) -> Self {
        let now = Instant::now();
        let clock = Clock {
            fps: config.fps as f64,
            anchor_position: 0.,
            anchor_instant: None,
        };

        let mut app = Self {
            generation: 0,
            agent: Default::default(),
            #[cfg(any(target_os = "macos", windows))]
            native_menu: None,
            #[cfg(any(target_os = "macos", windows))]
            pool_popup_pending: false,
            cycle_enabled: config.cycle_enabled,
            cycle_wrap_active: false,
            scheduler,
            #[cfg(feature = "audio")]
            audio,
            #[cfg(feature = "audio")]
            audition_output: audio,
            window: None,
            presenter: None,
            redraw_pending: false,
            thumbnail_tier: 0,
            error: None,
            clock,
            current: None,
            controls_enabled: true,
            controls_visible: true,
            motion: Motion::new(
                Intent {
                    studio: true,
                    dock: false,
                    playing: config.autoplay,
                    cycle_enabled: config.cycle_enabled,
                    hovered: None,
                    pressed: None,
                },
                Timing::DEFAULT,
                now,
            ),
            was_animating: false,
            needs_redraw: true,
            cursor: PhysicalPosition::default(),
            cursor_inside: false,
            cursor_hidden: false,
            last_pointer_activity: now,
            last_grid_click: None,
            last_mixer_click: None,
            toolbar_focus: None,
            #[cfg(target_os = "macos")]
            tag_editor: None,
            hovered: None,
            pressed: None,
            drag: None,
            library_drag: None,
            scene_press_axis: 0.,
            modifiers: Default::default(),
            scrub_target: None,
            studio_open: true,
            track_list_focused: false,
            media_focused: false,
            pending_roll: None,
            next_roll: None,
            region_save_error: None,
            stats_since: now,
            frames_shown: 0,
            presented: None,
            shown_fps: 0.,
            title_updated_at: now,
            config,
        };

        if app.cycle_enabled {
            app.config.studio.cycle_range = Some(0.0..app.config.studio.duration_seconds());
        }
        let start = app.config.start_frame.min(app.last_frame()) as u64;
        let resume = app
            .config
            .studio
            .workspace
            .as_ref()
            .and_then(|w| w.lock().unwrap().resume_transport.take());
        if let Some((seconds, playing, range, enabled, old_bpm)) = resume {
            app.config.studio.cycle_beats = old_bpm.is_some();
            let scale = old_bpm
                .zip(app.config.studio.arrangement.music)
                .map_or(1., |(old, g)| old / g.bpm);
            let range = range.map(|r| r.start * scale..r.end * scale);
            let duration = app.config.studio.duration_seconds();
            app.config.studio.cycle_range = range
                .map(|r| r.start..r.end.min(duration))
                .filter(|r| r.start < r.end);
            app.cycle_enabled = enabled && app.config.studio.cycle_range.is_some();
            app.seek_seconds(seconds.min(duration), playing);
        } else {
            app.seek_to(start, app.config.autoplay);
        }
        app
    }

    fn last_frame(&self) -> usize {
        self.config.duration_in_frames.saturating_sub(1)
    }

    fn current_frame(&self) -> usize {
        let position = self
            .current
            .as_ref()
            .map_or_else(|| self.clock.position(), |(position, _)| *position);

        self.scheduler.frame_of(position, self.cycle_wrap_active)
    }

    fn active_cycle(&self, playing: bool) -> Option<(f64, f64)> {
        self.config
            .studio
            .cycle_range
            .as_ref()
            .filter(|_| playing && self.cycle_enabled)
            .map(|r| (r.start, r.end))
    }

    fn set_cycle_to_selected_regions(&mut self) {
        if let Some(range) = self.config.studio.selected_region_cycle() {
            self.mark_cycle_at(Some(range), self.transport_seconds());
        }
    }

    fn toggle_cycle(&mut self) {
        let seconds = self.transport_seconds();
        self.cycle_enabled = !self.cycle_enabled;
        let range = self
            .config
            .studio
            .cycle_range
            .clone()
            .unwrap_or(0.0..self.config.studio.duration_seconds());
        let beats = self.config.studio.cycle_beats;
        self.mark_cycle_at(Some(range), seconds);
        self.config.studio.cycle_beats = beats;
    }

    fn effective_snap(&self) -> fframes::SnapDivision {
        let studio = &self.config.studio;
        self.studio_layout().map_or_else(
            || {
                if studio.snap == fframes::SnapDivision::Adaptive {
                    fframes::SnapDivision::Bar
                } else {
                    studio.snap
                }
            },
            |layout| layout.effective_snap(studio),
        )
    }

    fn mark_cycle_edge(&mut self, mark_in: bool) -> Result<(), String> {
        let end = self.config.studio.duration_seconds();
        let here = self
            .config
            .studio
            .snap_time(self.transport_seconds(), self.effective_snap())
            .clamp(0., end);
        let old = self.config.studio.cycle_range.clone().unwrap_or(0.0..end);
        let range = if mark_in && here < end {
            here..if old.end > here { old.end } else { end }
        } else if !mark_in && here > 0. {
            (if old.start < here { old.start } else { 0. })..here
        } else {
            return Err("Cycle must have positive duration".into());
        };
        self.mark_cycle_at(Some(range), self.transport_seconds());
        Ok(())
    }

    fn mark_cycle(&mut self, range: Option<std::ops::Range<f64>>, frame: usize) {
        self.mark_cycle_at(range, frame as f64 / self.config.fps as f64);
    }

    fn apply_cycle_range(&mut self, range: std::ops::Range<f64>, enabled: Option<bool>) {
        let seconds = self.transport_seconds();
        if let Some(enabled) = enabled {
            self.cycle_enabled = enabled;
        }
        self.mark_cycle_at(Some(range), seconds);
    }

    fn mark_cycle_at(&mut self, range: Option<std::ops::Range<f64>>, seconds: f64) {
        if range.is_none() {
            self.cycle_enabled = false;
        }
        self.config.studio.cycle_beats = false;
        self.config.studio.cycle_range = range;
        self.config.studio.timeline_revision += 1;
        self.seek_seconds(seconds, self.clock.is_playing());
        self.needs_redraw = true;
    }

    /// Seeks to `position`, reusing prepared scenes when possible.
    fn seek_to(&mut self, position: u64, playing: bool) {
        self.seek_seconds(position as f64 / self.config.fps as f64, playing);
    }

    fn seek_seconds(&mut self, seconds: f64, playing: bool) {
        self.seek_position(seconds * self.config.fps as f64, playing);
    }

    fn seek_position(&mut self, exact: f64, playing: bool) {
        self.scrub_target = None;
        let cycle = self.active_cycle(playing);
        let fps = self.config.fps as f64;

        self.clear_pending_indicator();
        let cycle = cycle.filter(|&(_, end)| exact < end * fps);
        self.cycle_wrap_active = cycle.is_some();
        let position = exact.floor() as u64;
        let frame_cycle = cycle.map(|(a, b)| crate::scheduler::FrameCycle {
            start: a * fps,
            end: b * fps,
            offset: 0.,
        });
        if self.scheduler.set_cycle(frame_cycle)
            || !self
                .scheduler
                .seek_buffered(position, self.cycle_wrap_active)
        {
            self.scheduler.seek(position, self.cycle_wrap_active);
        }
        self.set_playback(exact, playing);
    }

    fn set_playback(&mut self, position: f64, playing: bool) {
        self.clock.set(position, playing);
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio {
            audio.reset(
                position,
                self.config.fps,
                playing,
                self.cycle_wrap_active,
                self.active_cycle(playing)
                    .filter(|_| self.cycle_wrap_active),
            );
        }
    }

    fn playhead(&self) -> usize {
        self.scrub_target.map_or_else(
            || self.current_frame(),
            |position| position.floor() as usize,
        )
    }

    fn transport_seconds(&self) -> f64 {
        if let Some(frame) = self.scrub_target {
            return frame / self.config.fps as f64;
        }
        self.scheduler.transport_frame(
            self.clock.exact_position(),
            self.cycle_wrap_active && self.clock.is_playing(),
        ) / self.config.fps as f64
    }

    fn seek_to_frame(&mut self, frame: i64) {
        let frame = frame.clamp(0, self.last_frame() as i64) as u64;
        self.seek_to(frame, self.clock.is_playing());
    }

    fn clear_pending_indicator(&mut self) {
        if self.config.studio.pending_launch.take().is_some() {
            self.config.studio.timeline_revision += 1;
            self.needs_redraw = true;
        }
    }

    fn cancel_section_launch(&mut self) {
        if self.config.studio.pending_launch.is_some() {
            // Reset the audio feeder too, including any prefetched destination samples.
            self.seek_seconds(self.transport_seconds(), self.clock.is_playing());
        }
    }

    fn set_launch_quantization(
        &mut self,
        value: crate::SectionLaunchQuantization,
    ) -> Result<(), String> {
        if value != crate::SectionLaunchQuantization::Immediate
            && self.config.studio.arrangement.music.is_none()
        {
            return Err("Set the musical grid first".into());
        }
        if self.config.studio.launch_quantization != value {
            self.cancel_section_launch();
            self.config.studio.launch_quantization = value;
            self.config.studio.timeline_revision += 1;
            self.needs_redraw = true;
        }
        Ok(())
    }

    fn launch_section(&mut self, id: &str) -> Result<(), String> {
        use crate::SectionLaunchQuantization::*;
        let studio = &self.config.studio;
        let destination = studio
            .arrangement
            .sections
            .iter()
            .find(|s| s.id == id)
            .ok_or("Unknown section ID")?
            .start;
        let step = studio
            .arrangement
            .music
            .and_then(|grid| match studio.launch_quantization {
                Beat => Some(grid.beat()),
                Bar => Some(grid.bar()),
                Immediate => None,
            });
        let Some(step) = step.filter(|_| self.clock.is_playing()) else {
            self.seek_seconds(destination, self.clock.is_playing());
            return Ok(());
        };
        let fps = self.clock.fps;
        let now = self.clock.exact_position();
        let here = self.scheduler.transport_frame(now, self.cycle_wrap_active) / fps;
        let wait = ((here / step).floor() + 1.) * step - here;
        let deadline = now / fps + wait;
        let launch = crate::studio::PendingSectionLaunch {
            section_id: id.into(),
            destination,
            deadline,
        };
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio {
            let reachable = self.cycle_wrap_active || deadline <= studio.duration_seconds();
            audio.schedule_launch(
                now / fps,
                reachable.then_some(&launch),
                self.active_cycle(true),
                self.cycle_wrap_active,
                studio.pending_launch.is_some(),
            );
        }
        self.config.studio.pending_launch = Some(launch);
        self.config.studio.timeline_revision += 1;
        self.needs_redraw = true;
        Ok(())
    }

    fn advance_section_launch(&mut self) {
        let Some(p) = self.config.studio.pending_launch.as_ref() else {
            return;
        };
        let now = self.clock.exact_position() / self.clock.fps;
        if !self.cycle_wrap_active && p.deadline > self.config.studio.duration_seconds() {
            if now >= self.config.studio.duration_seconds() {
                self.clear_pending_indicator();
            }
            return;
        }
        if now < p.deadline {
            return;
        }
        let dest = p.destination;
        let position = dest + (now - p.deadline);
        self.clear_pending_indicator();
        let fps = self.clock.fps;
        let cycle = self.active_cycle(true).filter(|&(_, end)| dest < end);
        self.cycle_wrap_active = cycle.is_some();
        self.scheduler
            .set_cycle(cycle.map(|(a, b)| crate::scheduler::FrameCycle {
                start: a * fps,
                end: b * fps,
                offset: 0.,
            }));
        self.scheduler
            .seek((position * fps) as u64, self.cycle_wrap_active);
        // The audio feeder splits at the scheduled sample independently of window ticks.
        self.clock.set(position * fps, true);
    }

    fn seek_cycle_start(&mut self, playing: bool) -> Result<(), String> {
        let start = self
            .config
            .studio
            .cycle_range
            .as_ref()
            .ok_or("No marked Cycle range")?
            .start;
        self.seek_seconds(start, playing);
        Ok(())
    }

    fn toggle_play(&mut self) {
        self.cancel_section_launch();
        let playing = !self.clock.is_playing();
        let seconds = self.transport_seconds();
        let frame_position = seconds * self.config.fps as f64;
        if playing
            && (frame_position >= self.config.duration_in_frames as f64
                || (!self.cycle_enabled && frame_position == self.last_frame() as f64))
        {
            self.seek_to(0, true);
        } else if !self.cycle_enabled && self.scrub_target.is_none() {
            self.set_playback(frame_position, playing);
        } else {
            self.seek_seconds(seconds, playing);
        }
    }

    fn navigate(&mut self, action: &str) -> Result<(), String> {
        let now = self.transport_seconds();
        let fps = self.config.fps as f64;
        let frame = (now * fps).floor() as i64;
        match action {
            "previous_frame" => self.step(frame - 1),
            "next_frame" => self.step(frame + 1),
            "home" => self.seek_to_frame(0),
            "end" => self.seek_to_frame(self.last_frame() as i64),
            "back_second" | "forward_second" => self.seek_seconds(
                (now + if action == "back_second" { -1. } else { 1. })
                    .clamp(0., self.config.studio.duration_seconds()),
                self.clock.is_playing(),
            ),
            "previous" | "next" | "previous_scene" | "next_scene" => {
                let studio = &self.config.studio;
                let next = action.starts_with("next");
                let target = if action.ends_with("_scene") || studio.arrangement.sections.is_empty()
                {
                    studio.adjacent_scene(now, next)
                } else {
                    let starts = studio.arrangement.sections.iter().map(|s| s.start);
                    if next {
                        starts.filter(|&t| t > now).min_by(f64::total_cmp)
                    } else {
                        starts.filter(|&t| t < now).max_by(f64::total_cmp)
                    }
                };
                if let Some(t) = target {
                    self.seek_seconds(t, self.clock.is_playing());
                }
            }
            _ => return Err("Unknown navigation action".into()),
        }
        Ok(())
    }

    /// Advances the clock and picks up the frame that should be on screen now.
    fn tick(&mut self) {
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio {
            let studio = &mut self.config.studio;
            let state = &mut studio.state;
            let show_visualizer = state.mix_visualizer
                && !(self.studio_open
                    && self
                        .presenter
                        .as_ref()
                        .and_then(|p| p.studio_layout.as_ref())
                        .is_some_and(|l| l.sample_editor_expanded));
            let top_strings = show_visualizer && state.string_style;
            let strings = top_strings
                || (self.studio_open
                    && state.overview_visible
                    && state.overview_style == crate::session::OverviewStyle::Strings
                    && self.clock.is_playing());
            if strings || !state.string_levels.is_empty() {
                let owners = studio.string_owners.get_or_init(|| {
                    studio
                        .arrangement
                        .tracks
                        .iter()
                        .enumerate()
                        .flat_map(|(i, t)| t.regions.iter().map(move |r| (r.id.clone(), i)))
                        .collect()
                });
                state.string_levels.resize(
                    if strings {
                        studio.arrangement.tracks.len()
                    } else {
                        0
                    },
                    0.,
                );
                audio.track_string_levels(strings, owners, &mut state.string_levels);
            }
            let levels = audio.visualizer_levels(show_visualizer && !top_strings);
            if show_visualizer && state.mix_levels != levels {
                state.mix_levels = levels;
                self.needs_redraw = true;
            }
        }
        self.needs_redraw |= self.config.studio.poll_energy();
        self.needs_redraw |= self.config.studio.poll_harmony();
        self.needs_redraw |= self.config.studio.report.poll();
        self.finish_ready_roll();
        let success = &mut self.config.studio.roll_success;
        let previous = success.len();
        success.retain(|_, start| start.elapsed() < std::time::Duration::from_millis(550));
        self.needs_redraw |= previous != success.len();
        if self
            .config
            .studio
            .roll_notice
            .as_ref()
            .is_some_and(|(_, start)| start.elapsed().as_secs() >= 6)
        {
            self.config.studio.roll_notice = None;
            self.needs_redraw = true;
        }
        self.needs_redraw |= self.config.studio.sample_stage.poll();
        if self
            .config
            .studio
            .roll_in_progress
            .as_ref()
            .is_some_and(|(_, start)| start.elapsed() >= crate::studio::ROLL_SPINNER_DELAY)
        {
            self.needs_redraw = true;
        }
        if let Some(host) = &self.config.studio.workspace {
            let mut w = host.lock().unwrap();
            w.set_analysis_playback(self.clock.is_playing());
            if w.finish_scans()
                || w.browser.as_ref().is_some_and(|b| {
                    !b.editor
                        && b.entries.iter().any(|e| {
                            e.folder_progress
                                .as_ref()
                                .is_some_and(|p| p.state == "working")
                        })
                })
            {
                self.needs_redraw = true;
            }
            #[cfg(feature = "audio")]
            if w.auditioning.is_some() && !self.audition_output.is_some_and(|a| a.audition_active())
            {
                w.auditioning_default_slice = None;
                w.auditioning = None;
                w.match_audition = serde_json::Value::Null;
                self.needs_redraw = true;
            }
        }
        #[cfg(feature = "audio")]
        if self.config.studio.media_playing.is_some()
            && !self.audition_output.is_some_and(|a| a.audition_active())
        {
            self.config.studio.media_playing = None;
            self.config.studio.media_playing_region = None;
            self.needs_redraw = true;
        }
        self.advance_section_launch();
        let mut position = self.clock.position();

        if !self.cycle_wrap_active && position >= self.last_frame() as u64 {
            position = self.last_frame() as u64;
            if self.clock.is_playing()
                && self.clock.position() >= self.config.duration_in_frames as u64
            {
                self.clock.set(self.config.duration_in_frames as f64, false);
            }
        }

        if let Some(frame) = self.scheduler.take(position) {
            let next_frame = self.scheduler.frame_of(frame.0, self.cycle_wrap_active);
            self.current = Some(frame);
            self.needs_redraw = true;
            self.finish_scrub(next_frame);
        }

        let controls_visible = self.controls_should_be_visible();
        if controls_visible != self.controls_visible {
            self.controls_visible = controls_visible;
            self.needs_redraw = true;
        }
        self.follow_motion();

        if self.needs_redraw {
            self.needs_redraw = false;
            if let Some(window) = &self.window {
                self.redraw_pending = true;
                window.request_redraw();
            }
        }

        self.update_title();
    }

    fn finish_scrub(&mut self, frame: usize) {
        if let Some(target) = self.scrub_target.take() {
            let target_frame = target.floor() as usize;
            if target_frame != frame || self.clock.exact_position() != target {
                self.seek_position(target, false);
                if target_frame != frame {
                    self.scrub_target = Some(target);
                }
            }
            self.needs_redraw = true;
        }
    }

    fn frame_ready(&mut self, event: FrameReady) {
        match event {
            FrameReady::Thumbnail(slot, image) => {
                self.config
                    .studio
                    .set_thumbnail(slot, image, Instant::now());
                self.needs_redraw = true;
            }
            FrameReady::Failed { position, epoch }
                if self.scheduler.is_current_seek(position, epoch) =>
            {
                self.finish_scrub(self.scheduler.frame_of(position, self.cycle_wrap_active));
            }
            FrameReady::Playback | FrameReady::Failed { .. } => {}
        }
    }

    fn update_title(&mut self) {
        let now = Instant::now();
        let stats_elapsed = now.duration_since(self.stats_since).as_secs_f64();
        if stats_elapsed >= 1. {
            self.shown_fps = self.frames_shown as f64 / stats_elapsed;
            self.frames_shown = 0;
            self.stats_since = now;
        }

        if now.duration_since(self.title_updated_at) < Duration::from_millis(250) {
            return;
        }
        self.title_updated_at = now;

        let Some(window) = &self.window else { return };
        let fps = self.config.fps;
        let frame = self.current_frame();
        let mut title = format!(
            "{} | {} / {} | frame {}/{}",
            self.config.title,
            format_time(frame, fps),
            format_time(self.config.duration_in_frames, fps),
            frame,
            self.last_frame(),
        );

        if self.clock.is_playing() {
            let _ = write!(title, " | {:.1}/{fps} fps", self.shown_fps);
        } else {
            title += " | paused";
        }
        if let Some(range) = &self.config.studio.cycle_range {
            let _ = write!(
                title,
                " | Cycle {:.2}–{:.2}s ({})",
                range.start,
                range.end,
                if self.cycle_enabled { "on" } else { "off" }
            );
        }
        if self.presenter.as_ref().is_some_and(|p| !p.is_gpu()) {
            title += " | cpu";
        }

        let selected = self.config.studio.selection.len();
        if selected > 0 {
            let _ = write!(title, " | {selected} selected");
        }
        if let Some(error) = &self.region_save_error {
            let _ = write!(title, " | Edit failed: {error}");
        }
        window.set_title(&title);
    }

    fn handle_key(&mut self, event: KeyEvent) {
        if event.state != ElementState::Pressed
            || (event.repeat && event.logical_key == Key::Named(NamedKey::Escape))
        {
            return;
        }

        if event.logical_key == Key::Named(NamedKey::Escape)
            && (self.config.studio.sample_stage.lane_drag.take().is_some()
                | self.config.studio.sample_stage.selected.take().is_some())
        {
            self.needs_redraw = true;
            return;
        }
        if self.config.studio.report.show && event.logical_key == Key::Named(NamedKey::Escape) {
            self.config.studio.report.cancel();
            self.needs_redraw = true;
            return;
        }
        if self.config.studio.roll_menu.is_some()
            && matches!(event.logical_key.as_ref(), Key::Named(NamedKey::Escape))
        {
            self.config.studio.roll_menu = None;
            self.needs_redraw = true;
            return;
        }
        if self.config.studio.header_sweep.is_some()
            && event.logical_key == Key::Named(NamedKey::Escape)
        {
            self.set_drag(None);
            return;
        }
        if self.config.studio.mixer_drag.is_some()
            && event.logical_key == Key::Named(NamedKey::Escape)
        {
            self.config.studio.mixer_drag = None;
            self.set_drag(None);
            self.publish_mixer();
            return;
        }
        let search = self
            .config
            .studio
            .workspace
            .as_ref()
            .filter(|_| {
                self.config.studio.library_search_focused && self.config.studio.state.media_open
            })
            .and_then(|w| w.lock().unwrap().browser.as_ref().map(|b| b.query.clone()));
        if let Some(mut q) = search {
            match event.logical_key.as_ref() {
                Key::Named(NamedKey::Escape | NamedKey::Enter) => {
                    self.config.studio.library_search_focused = false;
                    self.needs_redraw = true;
                    return;
                }
                Key::Named(NamedKey::Backspace) => {
                    q.pop();
                }
                Key::Character(s) => q.push_str(s),
                Key::Named(NamedKey::Space) => q.push(' '),
                _ => return,
            };
            if let Some(host) = &self.config.studio.workspace {
                self.region_save_error = host.lock().unwrap().type_library_query(q).err();
                self.needs_redraw = true;
            }
            return;
        }
        if let Some((kind, id, input)) = self.config.studio.metadata_input.as_mut() {
            match event.logical_key.as_ref() {
                Key::Named(NamedKey::Escape) => self.config.studio.metadata_input = None,
                Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)
                    if matches!(kind.as_str(), "track_level" | "track_pan" | "master_level") =>
                {
                    let dir = if event.logical_key == Key::Named(NamedKey::ArrowUp) {
                        1.
                    } else {
                        -1.
                    };
                    let base = input.parse::<f32>().ok();
                    let (kind, id) = (kind.clone(), id.clone());
                    if let Some(v) = base.or_else(|| self.mixer_value(&kind, &id)) {
                        let value = if kind == "track_pan" {
                            (v + dir * 0.01).clamp(-1., 1.)
                        } else {
                            (v + dir).clamp(-96., 24.)
                        };
                        self.region_save_error =
                            self.edit_metadata(&kind, &id, &value.to_string()).err();
                        self.config.studio.metadata_input = Some((kind, id, value.to_string()));
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    input.pop();
                }
                Key::Named(NamedKey::Enter) => {
                    let (kind, id, value) = (kind.clone(), id.clone(), input.clone());
                    match self.edit_metadata(&kind, &id, &value) {
                        Ok(()) => self.config.studio.metadata_input = None,
                        Err(e) => self.region_save_error = Some(e),
                    }
                }
                Key::Named(NamedKey::Space) => input.push(' '),
                Key::Character(t) => input.push_str(t),
                _ => {}
            }
            self.config.studio.timeline_revision += 1;
            self.needs_redraw = true;
            return;
        }
        if matches!(self.config.studio.grid_edit, Some(GridEdit::Drag { .. }))
            && event.logical_key == Key::Named(NamedKey::Escape)
        {
            self.config.studio.grid_edit = None;
            self.set_drag(None);
            self.needs_redraw = true;
            return;
        }
        if let Some(GridEdit::Text {
            field,
            text,
            replace,
        }) = &mut self.config.studio.grid_edit
        {
            match event.logical_key.as_ref() {
                Key::Named(NamedKey::Escape) => self.config.studio.grid_edit = None,
                Key::Named(NamedKey::Backspace) => {
                    if *replace {
                        text.clear();
                        *replace = false;
                    } else {
                        text.pop();
                    }
                }
                Key::Named(NamedKey::Enter) => {
                    let parsed = field.parse(
                        self.config.studio.arrangement.music.unwrap_or_default(),
                        text,
                    );
                    match parsed.and_then(|g| self.save_grid(g)) {
                        Ok(()) => self.config.studio.grid_edit = None,
                        Err(e) => {
                            self.region_save_error = Some(e);
                            if let Some(GridEdit::Text { replace, .. }) =
                                &mut self.config.studio.grid_edit
                            {
                                *replace = true;
                            }
                        }
                    }
                }
                Key::Character(t)
                    if t.chars().all(|c| {
                        c.is_ascii_digit()
                            || match field {
                                GridField::Tempo => c == '.',
                                GridField::Meter => c == '/',
                            }
                    }) =>
                {
                    if *replace {
                        text.clear();
                        *replace = false;
                    }
                    if text.len() + t.len() <= 16 {
                        text.push_str(t);
                    }
                }
                _ => {}
            }
            self.needs_redraw = true;
            return;
        }
        if let Some((i, input)) = self.config.studio.property_input.as_mut() {
            match event.logical_key.as_ref() {
                Key::Named(NamedKey::Enter) => {
                    let (index, value) = (*i, input.clone());
                    if self.apply_property(index, &value) {
                        self.config.studio.property_input = None;
                    }
                }
                Key::Named(NamedKey::Escape) => self.config.studio.property_input = None,
                Key::Named(NamedKey::Backspace) => {
                    input.pop();
                }
                Key::Named(NamedKey::Space) => input.push(' '),
                Key::Character(text)
                    if input.len() < 1024
                        && !self.modifiers.super_key()
                        && !self.modifiers.control_key() =>
                {
                    input.push_str(text)
                }
                _ => {}
            }
            self.needs_redraw = true;
            return;
        }
        if let Some(input) = self.config.studio.gain_input.as_mut() {
            match event.logical_key.as_ref() {
                Key::Named(NamedKey::Enter) => {
                    if let Ok(db) = input.parse::<f32>()
                        && db.is_finite()
                    {
                        self.config.studio.gain_input = None;
                        self.edit_region_gain(db, true);
                    }
                }
                Key::Named(NamedKey::Escape) => self.config.studio.gain_input = None,
                Key::Named(NamedKey::Backspace) => {
                    input.pop();
                }
                Key::Character(text)
                    if input.len() < 12
                        && text
                            .chars()
                            .all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.')) =>
                {
                    input.push_str(text)
                }
                _ => {}
            }
            self.needs_redraw = true;
            return;
        }
        if matches!(
            self.drag,
            Some(Control::RegionMarquee | Control::CycleRuler(_))
        ) {
            if event.logical_key == Key::Named(NamedKey::Escape) {
                self.set_drag(None);
                self.needs_redraw = true;
            }
            return;
        }
        if self.studio_open
            && !self.config.studio.file_menu
            && !self.modifiers.alt_key()
            && !self.modifiers.super_key()
            && !self.modifiers.control_key()
        {
            let key = event.logical_key.as_ref();
            if matches!(key, Key::Named(NamedKey::Tab))
                || (self.toolbar_focus.is_some()
                    && matches!(key, Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight)))
            {
                if let Some(layout) = self.studio_layout() {
                    let mut items = layout.toolbar_focus_order(&self.config.studio);
                    if matches!(key, Key::Named(NamedKey::Tab)) {
                        let tab_stop = match self.toolbar_focus {
                            Some(Control::LaneView(mode)) => mode,
                            _ => self.config.studio.view_mode(),
                        };
                        items
                            .retain(|c| !matches!(c, Control::LaneView(mode) if *mode != tab_stop));
                    } else if matches!(self.toolbar_focus, Some(Control::LaneView(_))) {
                        items.retain(|c| matches!(c, Control::LaneView(_)));
                        if let Some(i) = items.iter().position(|c| Some(*c) == self.toolbar_focus) {
                            let step = if matches!(key, Key::Named(NamedKey::ArrowLeft)) {
                                items.len() - 1
                            } else {
                                1
                            };
                            self.toolbar_focus = Some(items[(i + step) % items.len()]);
                            self.needs_redraw = true;
                            return;
                        }
                    }
                    let back = matches!(key, Key::Named(NamedKey::ArrowLeft))
                        || (matches!(key, Key::Named(NamedKey::Tab)) && self.modifiers.shift_key());
                    self.toolbar_focus = match self
                        .toolbar_focus
                        .and_then(|c| items.iter().position(|v| *v == c))
                    {
                        None => if back { items.last() } else { items.first() }.copied(),
                        Some(i) => items
                            .get(if back { i.wrapping_sub(1) } else { i + 1 })
                            .copied(),
                    };
                    self.needs_redraw = true;
                    return;
                }
            }
            if let Some(c) = self.toolbar_focus {
                match key {
                    Key::Named(NamedKey::Enter | NamedKey::Space) => {
                        if !event.repeat {
                            self.toolbar_action(c);
                        }
                        return;
                    }
                    Key::Named(NamedKey::Escape) => {
                        self.toolbar_focus = None;
                        self.needs_redraw = true;
                        return;
                    }
                    _ => (),
                }
            }
        }
        if matches!(self.drag, Some(Control::Region(..))) {
            self.config.studio.preview_move(0.);
            self.set_drag(None);
            if event.logical_key == Key::Named(NamedKey::Escape) {
                self.needs_redraw = true;
                return;
            }
        }
        if matches!(
            event.logical_key.as_ref(),
            Key::Named(NamedKey::Delete | NamedKey::Backspace)
        ) && self.modifiers.is_empty()
            && self.studio_open
            && !self.media_focused
            && self.config.studio.editable_arrangement
            && !self.config.studio.file_menu
            && self.toolbar_focus.is_none()
            && (self.config.studio.headers_focused || !self.config.studio.selection.is_empty())
        {
            if !event.repeat {
                if self.config.studio.headers_focused {
                    self.prompt_delete_tracks();
                } else {
                    self.region_save_error = self.delete_selected_regions().err();
                }
                self.needs_redraw = true;
            }
            return;
        }
        let command = if cfg!(target_os = "macos") {
            self.modifiers.super_key()
        } else {
            self.modifiers.control_key()
        };
        if command && !self.modifiers.alt_key() {
            use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
            if event.key_without_modifiers().as_ref() == Key::Character("a")
                && !self.modifiers.shift_key()
            {
                if !event.repeat && self.can_select_all_regions() {
                    self.region_save_error = self.select_all_regions().err();
                }
                return;
            }
            if event.key_without_modifiers().as_ref() == Key::Character("d") {
                if !event.repeat
                    && self.modifiers
                        == if cfg!(target_os = "macos") {
                            winit::keyboard::ModifiersState::SUPER
                        } else {
                            winit::keyboard::ModifiersState::CONTROL
                        }
                    && self.studio_open
                    && !self.media_focused
                    && !self.config.studio.file_menu
                    && self.config.studio.editable_arrangement
                    && !self.config.studio.selection.is_empty()
                {
                    self.region_save_error = self.duplicate_selection(None).err();
                    self.needs_redraw = true;
                }
                return;
            }
            if !self.modifiers.shift_key()
                && let Key::Character(key @ ("c" | "v")) = event.key_without_modifiers().as_ref()
            {
                if !event.repeat
                    && self.studio_open
                    && !self.media_focused
                    && self.config.studio.workspace.is_some()
                {
                    self.region_save_error = if key == "c" {
                        self.copy_selected_regions()
                    } else {
                        self.paste_at_playhead()
                    }
                    .err();
                    self.needs_redraw = true;
                }
                return;
            }
            let direction = match event.key_without_modifiers().as_ref() {
                Key::Character("z" | "Z") if self.modifiers.shift_key() => Some(Direction::Redo),
                Key::Character("z" | "Z") => Some(Direction::Undo),
                Key::Character("y" | "Y") if !cfg!(target_os = "macos") => Some(Direction::Redo),
                _ => None,
            };
            if let Some(direction) = direction {
                if !event.repeat {
                    self.apply_history(direction);
                }
                return;
            }
        }

        if self.studio_open
            && self.modifiers.alt_key()
            && !self.modifiers.super_key()
            && !self.modifiers.control_key()
            && let Key::Named(
                key @ (NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight),
            ) = event.logical_key.as_ref()
        {
            use crate::studio::ViewportAction::*;
            let action = match key {
                NamedKey::ArrowUp => TallerRows,
                NamedKey::ArrowDown => ShorterRows,
                NamedKey::ArrowLeft => WiderRegions,
                _ => NarrowerRegions,
            };
            if !self.modifiers.shift_key() {
                self.apply_zoom(action);
                return;
            }
            if matches!(key, NamedKey::ArrowUp | NamedKey::ArrowDown) {
                if !self.config.studio.selection.is_empty() {
                    self.edit_region_gain(if key == NamedKey::ArrowUp { 1. } else { -1. }, false);
                }
                return;
            }
        }

        if self.media_focused
            && !self
                .config
                .studio
                .workspace
                .as_ref()
                .is_some_and(|w| w.lock().unwrap().browser.is_some())
            && self.studio_open
            && self.config.studio.state.media_open
            && self.modifiers.is_empty()
            && self.studio_layout().and_then(|l| l.media_panel()).is_some()
        {
            use crate::session::SessionCommand::*;
            let s = &self.config.studio;
            let cmd = match event.logical_key.as_ref() {
                Key::Named(k @ (NamedKey::ArrowUp | NamedKey::ArrowDown)) => {
                    Some(BrowseProjectMedia {
                        direction: if k == NamedKey::ArrowDown {
                            "next"
                        } else {
                            "previous"
                        }
                        .into(),
                    })
                }
                Key::Named(NamedKey::Enter) if s.media_detail.is_none() => s
                    .media_highlight
                    .clone()
                    .map(|key| InspectProjectMedia { key: Some(key) }),
                Key::Named(NamedKey::Escape) if s.media_detail.is_some() => {
                    Some(InspectProjectMedia { key: None })
                }
                _ => None,
            };
            if let Some(cmd) = cmd {
                if let Err(e) = self.session_command(cmd) {
                    self.region_save_error = Some(e);
                }
                return;
            }
        }
        match event.logical_key.as_ref() {
            Key::Named(NamedKey::Space) => self.toggle_play_with_flash(),
            Key::Named(NamedKey::Escape) if self.config.studio.pending_launch.is_some() => {
                self.cancel_section_launch()
            }
            Key::Named(NamedKey::Escape) if self.is_fullscreen() => self.toggle_fullscreen(),
            Key::Named(NamedKey::Escape) if !self.studio_open => self.toggle_studio(),
            Key::Named(NamedKey::ArrowLeft) | Key::Character("h") => {
                let _ = self.navigate("back_second");
            }
            Key::Named(NamedKey::ArrowRight) | Key::Character("l") => {
                let _ = self.navigate("forward_second");
            }
            Key::Named(key @ (NamedKey::ArrowUp | NamedKey::ArrowDown))
                if self.track_list_focused
                    && self.studio_open
                    && self.config.studio.selected_row().is_some() =>
            {
                let row = self.config.studio.selected_row().unwrap();
                let next = if key == NamedKey::ArrowUp {
                    row.saturating_sub(1)
                } else {
                    (row + 1).min(self.config.studio.audio_rows() - 1)
                };
                let headers = self.config.studio.headers_focused;
                self.select_track(next);
                self.config.studio.headers_focused = headers;
            }
            Key::Named(NamedKey::ArrowDown) | Key::Character("j" | ",") => {
                let _ = self.navigate("previous_frame");
            }
            Key::Named(NamedKey::ArrowUp) | Key::Character("k" | ".") => {
                let _ = self.navigate("next_frame");
            }
            Key::Named(NamedKey::Home) | Key::Character("g") => self.seek_to_frame(0),
            Key::Named(NamedKey::End) | Key::Character("G") => {
                self.seek_to_frame(self.last_frame() as i64);
            }
            Key::Character("c") if !command && self.studio_open => {
                self.set_cycle_to_selected_regions()
            }
            Key::Character(key @ ("i" | "o" | "C")) if !command && self.studio_open => {
                if key == "C" {
                    self.mark_cycle_at(None, self.transport_seconds());
                } else {
                    let _ = self.mark_cycle_edge(key == "i");
                }
            }
            Key::Character("r") => self.toggle_cycle(),
            Key::Character("b") => {
                self.controls_enabled = !self.controls_enabled;
                self.needs_redraw = true;
            }
            Key::Character(key @ ("+" | "=" | "-" | "w" | "s" | "a" | "d" | "\\"))
                if self.studio_open && !command =>
            {
                use crate::studio::ViewportAction::*;
                let action = match key {
                    "+" | "=" => WiderRegions,
                    "-" => NarrowerRegions,
                    "w" => TallerRows,
                    "s" => ShorterRows,
                    "a" => PanEarlier,
                    "d" => PanLater,
                    _ => Reset,
                };
                self.apply_zoom(action);
            }
            Key::Character("v") if !event.repeat => {
                self.config.studio.cycle_lane_view();
                self.refresh_lane_view();
            }
            Key::Character("t") => self.toggle_studio(),
            Key::Character("[" | "]") => {
                let next = event.logical_key == Key::Character("]".into());
                let _ = self.navigate(if next { "next" } else { "previous" });
            }
            Key::Character("f") => self.toggle_fullscreen(),
            Key::Character(digit) if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
                let tenth = i64::from(digit.as_bytes()[0] - b'0');
                self.seek_to_frame(self.config.duration_in_frames as i64 * tenth / 10);
            }
            _ => {}
        }
    }

    /// Frame stepping always pauses.
    fn step(&mut self, frame: i64) {
        let frame = frame.clamp(0, self.last_frame() as i64) as u64;
        self.seek_to(frame, false);
    }

    fn select_track_by_id_with_regions(&mut self, id: &str) -> Result<(), String> {
        let s = &mut self.config.studio;
        if !s.arrangement.tracks.iter().any(|t| t.id == id) {
            return Err("Unknown track".into());
        }
        if s.row_for_track(id).is_none() {
            s.select_lane_view(crate::studio::TimelineViewMode::Regions);
            self.refresh_lane_view();
        }
        let row = self
            .config
            .studio
            .row_for_track(id)
            .ok_or("No arrangement row for track")?;
        self.select_track_header(row);
        Ok(())
    }
    fn select_track_header(&mut self, row: usize) {
        self.select_track(row);
        let s = &mut self.config.studio;
        if !s.select_header_regions(row, self.cycle_enabled) {
            return;
        }
        (self.config.on_selection)(&s.arrangement, &s.selection);
    }

    fn select_track(&mut self, row: usize) {
        self.config.studio.select_track(row);
        self.reveal_track_row(row);
    }

    fn reveal_track_row(&mut self, row: usize) {
        if let Some(layout) = self
            .presenter
            .as_ref()
            .and_then(|p| p.studio_layout.as_ref())
        {
            let mut scroll = self.config.studio.state.scroll;
            layout.reveal_row(&self.config.studio, row, &mut scroll);
            self.config.studio.state.scroll = scroll;
        }
        self.needs_redraw = true;
    }

    fn apply_zoom(&mut self, action: crate::studio::ViewportAction) {
        self.apply_viewport_action(action, ZoomInput::Step);
    }

    fn apply_viewport_action(&mut self, action: crate::studio::ViewportAction, input: ZoomInput) {
        if matches!(
            action,
            crate::studio::ViewportAction::PanEarlier | crate::studio::ViewportAction::PanLater
        ) {
            self.config.studio.state.follow_playhead = false;
        }
        let frame = self.playhead() as usize;
        if self.studio_layout().is_some_and(|l| !l.portrait) {
            let state = &mut self.config.studio.state;
            let previous = state.viewport;
            state
                .viewport
                .adjust(action, frame, self.config.duration_in_frames, input);
            if previous == state.viewport {
                return;
            }
            if matches!(input, ZoomInput::Scroll { .. })
                && matches!(
                    action,
                    crate::studio::ViewportAction::WiderRegions
                        | crate::studio::ViewportAction::NarrowerRegions
                )
            {
                state.follow_playhead = false;
            }
            self.refresh_lane_view();
            self.needs_redraw = true;
        }
    }

    fn audition_media(&mut self, key: Option<String>) -> Result<(), String> {
        #[cfg(feature = "audio")]
        {
            let audio = self.audition_output.ok_or("Audio output unavailable")?;
            let sample = match &key {
                Some(k) => match self.config.media.and_then(|m| m.resolve_audio(k)) {
                    Some(fframes::AudioData::Preloaded(s)) => Some(s),
                    _ => return Err("Sample unavailable for audition".into()),
                },
                None => None,
            };
            audio.audition(sample);
            self.config.studio.media_playing = key;
            self.config.studio.media_playing_region = None;
            self.needs_redraw = true;
            Ok(())
        }
        #[cfg(not(feature = "audio"))]
        {
            let _ = key;
            Err("Audio output unavailable".into())
        }
    }
    fn set_snap_playhead(&mut self, enabled: bool) {
        self.config.studio.state.snap_playhead = enabled;
        self.needs_redraw = true;
    }

    fn set_track_headers(&mut self, open: bool) {
        self.config.studio.state.track_headers_open = open;
        self.refresh_lane_view();
    }

    fn set_inspector(&mut self, open: bool) {
        self.config.studio.state.inspector_open = open;
        self.refresh_lane_view();
    }

    fn set_agent_pane(&mut self, open: bool) {
        self.config.studio.state.agent_open = open;
        self.refresh_lane_view();
    }
    fn set_project_media_view(
        &mut self,
        open: Option<bool>,
        grid: Option<bool>,
        scroll: Option<f32>,
    ) {
        if let Some(open) = open
            && self.config.studio.state.media_open != open
        {
            self.config.studio.state.media_open = open;
            if !open {
                self.config.studio.library_search_focused = false;
            }
            self.media_focused = open;
            self.refresh_lane_view();
        }
        if let Some(grid) = grid
            && self.config.studio.media_grid != grid
        {
            self.config.studio.media_grid = grid;
            self.config.studio.media_scroll = 0.;
        }
        if let Some(scroll) = scroll {
            let limit = self
                .studio_layout()
                .map_or(0., |ui| ui.media_scroll_limit(&self.config.studio));
            self.config.studio.media_scroll = scroll.clamp(0., limit);
        }
        self.needs_redraw = true;
    }

    fn refresh_lane_view(&mut self) {
        if let Some(presenter) = &mut self.presenter {
            presenter.refresh_studio_layout(&self.config.studio);
        }
        self.needs_redraw = true;
    }

    fn studio_layout(&self) -> Option<&StudioLayout> {
        self.presenter.as_ref()?.studio_layout.as_ref()
    }

    fn pointer(&self) -> Point {
        let scale = self.window.as_ref().map_or(1., |w| w.scale_factor());
        let pos = self.cursor.to_logical::<f32>(scale);
        Point::new(pos.x, pos.y)
    }

    fn invalidate_view(&mut self) {
        self.needs_redraw = true;
    }

    /// A drag along the timeline or the seek slider turns lookahead off: the workers
    /// prepare only the frame under the pointer until the button is released.
    fn set_drag(&mut self, drag: Option<Control>) {
        if !matches!(drag, Some(Control::CycleRuler(_))) {
            self.config.studio.cycle_drag = None;
        }
        if drag != Some(Control::RegionMarquee) {
            self.config.studio.marquee = None;
        }
        if !matches!(drag, Some(Control::Region(..))) {
            self.config.studio.trim_left = None;
            self.config.studio.duplicate_drag = false;
        }
        if !matches!(drag, Some(Control::TrackButton(..)))
            && self.config.studio.header_sweep.take().is_some()
        {
            self.config.studio.timeline_revision += 1;
            self.needs_redraw = true;
        }
        self.drag = drag;
        self.scheduler
            .set_scrubbing(matches!(drag, Some(Control::Seek | Control::Timeline)));
    }

    fn toggle_studio(&mut self) {
        self.invalidate_view();
        self.studio_open = !self.studio_open;
        self.set_drag(None);
        self.hovered = None;
        self.last_pointer_activity = Instant::now();
        self.needs_redraw = true;
    }

    fn toggle_fullscreen(&mut self) {
        let Some(window) = &self.window else { return };
        let fullscreen = match window.fullscreen() {
            Some(_) => None,
            None => Some(Fullscreen::Borderless(None)),
        };
        window.set_fullscreen(fullscreen);
    }

    fn is_fullscreen(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.fullscreen().is_some())
    }

    /// What the chrome should show; the motion follows it.
    fn intent(&self) -> Intent {
        Intent {
            studio: self.studio_open,
            dock: self.controls_visible && !self.studio_open,
            playing: self.clock.is_playing(),
            cycle_enabled: self.cycle_enabled,
            // A slider drag keeps its thumb lit when the pointer leaves the track
            hovered: if self.drag == Some(Control::Seek) {
                Some(Control::Seek)
            } else {
                self.hovered
            },
            pressed: self.pressed,
        }
    }

    /// Points every motion of the chrome at the current state, hides the pointer with
    /// the dock, and keeps redrawing while something moves.
    fn follow_motion(&mut self) {
        let now = Instant::now();
        self.motion.follow(self.intent(), now);
        let animating = self.is_animating(now);
        if animating || self.was_animating {
            self.needs_redraw = true;
        }
        self.was_animating = animating;

        let hide_cursor = !self.studio_open && !self.controls_visible && self.cursor_inside;
        if hide_cursor != self.cursor_hidden {
            self.cursor_hidden = hide_cursor;
            if let Some(window) = &self.window {
                window.set_cursor_visible(!hide_cursor);
            }
        }
    }

    /// Whether another frame is needed: a motion of the chrome, or a thumbnail that is
    /// still fading in (its fade is kept by the studio, not by the motion).
    fn is_animating(&self, now: Instant) -> bool {
        self.motion.is_moving(now)
            || self
                .config
                .studio
                .is_fading_in(now, self.motion.thumbnail_fade())
    }

    /// Playback toggled on the video itself (a click, the space key): flash the new state
    /// in the middle of the picture, where the eye is.
    fn toggle_play_with_flash(&mut self) {
        self.toggle_play();
        self.motion.flash(self.clock.is_playing(), Instant::now());
        self.needs_redraw = true;
    }

    /// Always shown while paused, while playing only after recent pointer activity.
    fn controls_should_be_visible(&self) -> bool {
        self.controls_enabled
            && (!self.clock.is_playing()
                || self.drag.is_some()
                || (self.cursor_inside && self.hovered.is_some())
                || self.last_pointer_activity.elapsed() < CONTROLS_IDLE_TIMEOUT)
    }

    fn control_under_cursor(&self) -> Option<Control> {
        let point = self.pointer();
        if self.studio_open
            && let Some(layout) = self.studio_layout()
        {
            return layout
                .hit(point, &self.config.studio)
                .or_else(|| self.string_under_cursor());
        }
        if self.controls_visible
            && let Some(control) = self
                .presenter
                .as_ref()?
                .controls_layout()
                .hit(self.cursor.x as f32, self.cursor.y as f32)
        {
            return Some(control);
        }
        let layout = self.studio_layout()?;
        (self.controls_visible && layout.focus_hit(point))
            .then_some(Control::Focus)
            .or_else(|| self.string_under_cursor())
    }

    fn hovered_string_index(&self) -> Option<usize> {
        if self.cursor_inside
            && self.config.studio.state.mix_visualizer
            && self.config.studio.state.string_style
            && !self.config.studio.file_menu
            && let Some(Control::TrackString(i)) = self.hovered
        {
            Some(i)
        } else {
            None
        }
    }
    fn string_under_cursor(&self) -> Option<Control> {
        let s = &self.config.studio;
        if !s.state.mix_visualizer || !s.state.string_style || s.file_menu {
            return None;
        }
        self.presenter
            .as_ref()?
            .string_at(self.cursor.x as f32, self.cursor.y as f32)
            .map(Control::TrackString)
    }
    fn seek_to_cursor(&mut self) {
        let Some(presenter) = &self.presenter else {
            return;
        };
        if self.drag == Some(Control::Timeline) {
            if let Some(ui) = self.studio_layout() {
                let target = ui.scrub_position(self.pointer(), &self.config.studio);
                // Finish the in-flight frame before requesting the newest pointer
                // position. Starting a fresh generation on every move can starve it.
                if self.scrub_target.is_none() {
                    if !self.clock.is_playing()
                        && self.current.is_some()
                        && target.floor() as usize == self.current_frame()
                        && self.clock.exact_position() == target
                    {
                        return;
                    }
                    self.seek_position(target, false);
                }
                self.scrub_target = Some(target);
                self.needs_redraw = true;
            }
            return;
        }
        let progress = f64::from(
            presenter
                .controls_layout()
                .progress_at(self.cursor.x as f32),
        );
        let frame = (progress * self.last_frame() as f64).round() as i64;
        self.seek_to_frame(frame);
    }

    fn on_pointer_moved(&mut self, position: PhysicalPosition<f64>) {
        self.cursor = position;
        let p = self.pointer();
        if let Some(d) = self.config.studio.sample_stage.lane_drag.as_mut() {
            let mut plot = d.plot;
            if if cfg!(target_os = "macos") {
                self.modifiers.super_key()
            } else {
                self.modifiers.control_key()
            } {
                plot.snap_beats = 0.;
            }
            let (mut beat, value) = plot.values(p);
            if d.range {
                let a = d.plot.values(d.down).0;
                self.config.studio.sample_stage.shape_range = Some([a.min(beat), a.max(beat)]);
                self.needs_redraw = true;
                return;
            }
            if d.segment {
                let first = &d.original[d.index];
                let t = first["beat"].as_f64().unwrap_or(0.);
                let next = d
                    .points
                    .iter()
                    .filter(|p| {
                        p["parameter"] == d.param && p["beat"].as_f64().is_some_and(|b| b > t)
                    })
                    .min_by(|a, b| {
                        a["beat"]
                            .as_f64()
                            .unwrap()
                            .total_cmp(&b["beat"].as_f64().unwrap())
                    });
                let direction =
                    if next.is_some_and(|p| p["value"].as_f64() < first["value"].as_f64()) {
                        -1.
                    } else {
                        1.
                    };
                let bend = (d.original[d.index]["bend"].as_f64().unwrap_or(0.)
                    + f64::from((p.y - d.down.y) / d.plot.bounds.height()) * 2. * direction)
                    .clamp(-1., 1.);
                if (p.y - d.down.y).abs() > 2. {
                    if d.points[d.index]["interpolation"] == "step" {
                        d.points[d.index]["interpolation"] = serde_json::json!("linear");
                    }
                    d.points[d.index]["bend"] = serde_json::json!(bend);
                }
                self.needs_redraw = true;
                return;
            }
            if (p.x - d.down.x).abs() < 2. {
                beat = d.start_beat;
            }
            self.config.studio.sample_stage.selected = Some(beat);
            d.move_point(beat, value);
            self.needs_redraw = true;
            return;
        }
        if self.config.studio.state.energy_visible {
            let p = self.pointer();
            let prev = self.config.studio.energy.pointer.take();
            if self
                .studio_layout()
                .is_some_and(|l| l.energy_rect().contains(p))
            {
                self.config.studio.energy.pointer = Some(p);
                self.needs_redraw = true
            } else if prev.is_some() {
                self.needs_redraw = true
            }
        }
        if self.config.studio.state.harmonic_visible {
            let p = self.pointer();
            let prev = self.config.studio.harmony.pointer.take();
            if self.studio_layout().is_some_and(|l| p.y >= l.harmony_top()) {
                self.config.studio.harmony.pointer = Some(p);
                self.needs_redraw = true
            } else if prev.is_some() {
                self.needs_redraw = true
            }
        }
        self.cursor_inside = true;
        self.last_pointer_activity = Instant::now();

        let point = self.pointer();
        if let Some(d) = &self.config.studio.header_sweep {
            if let Some(layout) = self.studio_layout() {
                let crossed = layout.swept_headers(&self.config.studio, d.last_y, point.y);
                let studio = &mut self.config.studio;
                let sweep = studio.header_sweep.as_mut().unwrap();
                sweep.last_y = point.y;
                let count = sweep.ids.len();
                sweep.ids.extend(crossed);
                if count != sweep.ids.len() {
                    studio.timeline_revision += 1;
                    self.needs_redraw = true;
                }
            }
            return;
        }
        if let Some(d) = &mut self.config.studio.mixer_drag {
            let dy = d.origin_y - point.y;
            d.moved |= dy.abs() >= 3.;
            if d.moved {
                d.value = if d.kind == "track_pan" {
                    (d.initial + dy * 0.01).clamp(-1., 1.)
                } else {
                    (d.initial + dy * 0.25).clamp(-96., 24.)
                };
                let (kind, id, value) = (d.kind, d.id.clone(), d.value);
                self.preview_mixer_level(kind, &id, value);
                self.config.studio.timeline_revision += 1;
                self.needs_redraw = true;
            }
        }
        if let Some(GridEdit::Drag {
            field,
            initial,
            pending,
            origin_y,
            fine,
            moved,
        }) = &mut self.config.studio.grid_edit
        {
            let distance = *origin_y - point.y;
            *moved |= distance.abs() >= 4.;
            *pending = field.drag(*initial, distance, *fine);
            self.needs_redraw = true;
        }
        if let Some(drag) = &self.config.studio.cycle_drag
            && let Some(ui) = self.studio_layout()
        {
            if drag.active || (point.x - self.scene_press_axis).abs() >= 3. {
                let studio = &self.config.studio;
                let seconds = ui.pointer_seconds(point, studio);
                let target = if drag.mode == CycleDragMode::Move {
                    studio.cycle_range.as_ref().unwrap().start + seconds - drag.anchor_seconds
                } else {
                    seconds
                };
                let pending = studio.edited_cycle(
                    drag.mode,
                    drag.anchor_seconds,
                    target,
                    ui.effective_snap(studio),
                );
                let drag = self.config.studio.cycle_drag.as_mut().unwrap();
                drag.active = true;
                if pending.is_some() || drag.mode == CycleDragMode::Create {
                    drag.pending = pending;
                }
                self.needs_redraw = true;
            }
        }
        if let Some(gesture) = &mut self.config.studio.marquee {
            gesture.end = point;
            gesture.active |= (point - gesture.origin).length() >= 3.;
            self.needs_redraw = true;
        }
        if let Some(Control::Region(row, col)) = self.drag
            && let Some(layout) = self.studio_layout()
        {
            let dx = self.pointer().x - self.scene_press_axis;
            if let Some(left) = self.config.studio.trim_left {
                let s = &self.config.studio;
                let Some(edge) = s.edge_time(row, col, left) else {
                    return;
                };
                let delta = if dx.abs() < 3. {
                    0.
                } else {
                    let target = edge + layout.seconds_delta(dx, s);
                    s.snap_time(target, layout.effective_snap(s)) - edge
                };
                let bounded = self.bounded_trim(left, delta).unwrap_or(0.);
                self.config.studio.preview_move(bounded);
                self.needs_redraw = true;
                return;
            }
            let delta = if dx.abs() >= 3. {
                self.config.studio.drag_delta(
                    row,
                    col,
                    layout.seconds_delta(dx, &self.config.studio),
                    layout.effective_snap(&self.config.studio),
                )
            } else {
                0.
            };
            let shift = layout.drag_track_shift(&self.config.studio, row, self.pointer());
            let studio = &mut self.config.studio;
            if studio
                .arrangement
                .selection_locked(&studio.selection, shift)
            {
                studio.preview_move(0.);
                self.needs_redraw = true;
                return;
            }
            self.config.studio.preview_move(delta);
            self.config.studio.drag_tracks = shift;
            self.needs_redraw = true;
        }
        if self.drag == Some(Control::InspectorDivider)
            && let Some(layout) = self.studio_layout()
        {
            self.config.studio.state.inspector_width =
                layout.dragged_inspector_width(self.pointer().x);
            self.refresh_lane_view();
        }
        if self.drag == Some(Control::LibraryDivider)
            && let Some(layout) = self.studio_layout()
        {
            self.config.studio.state.library_width = Some(
                self.pointer()
                    .x
                    .clamp(176., (layout.stage.right - 220.).max(176.)),
            );
            self.refresh_lane_view();
            self.needs_redraw = true;
        }
        if self.drag == Some(Control::TrackHeaderDivider) {
            let x = self.pointer().x;
            if let Some(layout) = self.studio_layout() {
                self.config.studio.state.track_header_width = layout.header_width_at(x);
                self.refresh_lane_view();
                self.needs_redraw = true;
            }
        }
        if self.drag == Some(Control::EnergyDivider)
            && let Some(l) = self.studio_layout()
        {
            self.config.studio.state.energy_height =
                (self.pointer().y - l.energy_rect().top).clamp(80., 300.) as u16;
            self.refresh_lane_view();
        }
        if self.drag == Some(Control::HarmonyDivider)
            && let Some(w) = &self.window
        {
            let h = w.inner_size().to_logical::<f32>(w.scale_factor()).height;
            if self.config.studio.sample_stage.open {
                self.config
                    .studio
                    .state
                    .resize_lower_editor((h - self.pointer().y) as u16);
                self.refresh_lane_view();
            } else {
                self.set_harmonic_view(true, Some((h - self.pointer().y) as u16));
            }
        }
        if self.drag == Some(Control::PreviewTimelineDivider) {
            let y = self.pointer().y;
            if let Some(window) = &self.window {
                let height = window
                    .inner_size()
                    .to_logical::<f32>(window.scale_factor())
                    .height
                    .max(1.);
                self.config.studio.state.resize_preview(y / height);
                self.refresh_lane_view();
                self.needs_redraw = true;
            }
        }
        if matches!(self.drag, Some(Control::Scene(_) | Control::Section(_)))
            && self.studio_layout().is_some_and(|ui| {
                (ui.time_axis(self.pointer()) - self.scene_press_axis).abs() >= 3.
            })
        {
            self.set_drag(Some(Control::Timeline));
        }
        if matches!(self.drag, Some(Control::Seek | Control::Timeline)) {
            self.seek_to_cursor();
        }

        let hovered = self.control_under_cursor();
        if hovered == Some(Control::Timeline) && self.studio_layout().is_some_and(|l| l.portrait) {
            self.needs_redraw = true;
        }
        if hovered != self.hovered || matches!(hovered, Some(Control::Region(..))) {
            self.config.studio.dice_hover = match hovered {
                Some(Control::ProjectAction(crate::projects::MenuAction::HeaderDice(i))) => Some(i),
                _ => None,
            };
            self.hovered = hovered;
            self.needs_redraw = true;

            if let Some(window) = &self.window {
                window.set_cursor(match hovered {
                    None | Some(Control::Bar) => CursorIcon::Default,
                    Some(Control::CycleRuler(CycleDragMode::In | CycleDragMode::Out)) => {
                        CursorIcon::EwResize
                    }
                    Some(Control::CycleRuler(CycleDragMode::Move)) => CursorIcon::Grab,
                    Some(Control::CycleRuler(CycleDragMode::Create)) => CursorIcon::Crosshair,
                    Some(Control::ArrangeSeek) => CursorIcon::Crosshair,
                    Some(Control::RegionMarquee) => CursorIcon::Crosshair,
                    Some(
                        Control::LibraryDivider
                        | Control::TrackHeaderDivider
                        | Control::InspectorDivider,
                    ) => CursorIcon::EwResize,
                    Some(
                        Control::EnergyDivider
                        | Control::HarmonyDivider
                        | Control::PreviewTimelineDivider
                        | Control::GridField(_),
                    ) => CursorIcon::NsResize,
                    Some(Control::Timeline)
                        if self.studio_layout().is_some_and(|ui| ui.portrait) =>
                    {
                        CursorIcon::NsResize
                    }
                    Some(Control::Region(row, col))
                        if !self.modifiers.alt_key()
                            && self.studio_layout().is_some_and(|ui| {
                                ui.trim_edge(&self.config.studio, row, col, self.pointer().x)
                                    .is_some()
                            }) =>
                    {
                        CursorIcon::EwResize
                    }
                    Some(Control::Timeline) => CursorIcon::EwResize,
                    Some(_) => CursorIcon::Pointer,
                });
            }
        }

        // Bring the controls back without waiting for the next frame.
        if !self.controls_visible && self.controls_should_be_visible() {
            self.controls_visible = true;
            self.needs_redraw = true;
        }
        self.follow_motion();
        if self.needs_redraw
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }

    fn begin_region_marquee(&mut self, pressed_region: Option<(usize, usize)>) {
        let origin = self.pointer();
        self.config.studio.marquee = Some(crate::studio::RegionMarquee {
            origin,
            end: origin,
            active: false,
            additive: self.modifiers.shift_key(),
            pressed_region,
        });
        self.set_drag(Some(Control::RegionMarquee));
    }

    fn press_sample_lane(&mut self) -> bool {
        use serde_json::json;
        let p = self.pointer();
        let v = &self.config.studio.sample_stage;
        if !self.studio_open
            || !v.open
            || self.config.studio.file_menu
            || self.config.studio.sample_settings_open()
        {
            return false;
        }
        let Some(plot) = v.lane_plot.get().filter(|r| r.bounds.contains(p)) else {
            return false;
        };
        let (Some(stage), Some(param)) = (
            v.lane_recipe["laneStage"].as_u64(),
            v.lane_recipe["laneKey"].as_str(),
        ) else {
            return false;
        };
        let at = plot.duration * f64::from((p.x - plot.bounds.left) / plot.bounds.width());
        if at < plot.start || at > plot.end {
            return true;
        }
        let stage = stage as usize;
        let param = param.to_owned();
        let Some(host) = self.config.studio.workspace.clone() else {
            return false;
        };
        let revise = {
            let mut w = host.lock().unwrap();
            if w.select_editor().is_err() {
                return false;
            }
            let Some(b) = w.browser.as_ref() else {
                return false;
            };
            !b.plugin_draft.is_object() && b.processing_state["result"]["recipe"].is_object()
        };
        if revise {
            self.project_menu_action(crate::projects::MenuAction::ProcessAction(
                "plugin_revise",
                0,
            ));
        }
        let w = host.lock().unwrap();
        let Some(b) = w.sample_editor() else {
            return false;
        };
        let slot = if stage == 0 {
            &b.plugin_draft
        } else {
            &b.plugin_draft["effects"][stage - 1]
        };
        if !slot["plugin"].is_string()
            || slot["plugin"] != self.config.studio.sample_stage.lane_recipe["plugin"]
        {
            return false;
        }
        let original = slot["automation"].clone();
        let mut points = original.as_array().cloned().unwrap_or_default();
        let nearest = plot.nearest(p, &points, &param);
        let mut hit_plot = plot;
        if if cfg!(target_os = "macos") {
            self.modifiers.super_key()
        } else {
            self.modifiers.control_key()
        } {
            hit_plot.snap_beats = 0.;
        }
        let (beat, value) = hit_plot.values(p);
        let range = self.modifiers.shift_key();
        let mut ordered: Vec<_> = points
            .iter()
            .enumerate()
            .filter(|(_, p)| p["parameter"] == param)
            .collect();
        ordered.sort_by(|a, b| {
            a.1["beat"]
                .as_f64()
                .unwrap_or(0.)
                .total_cmp(&b.1["beat"].as_f64().unwrap_or(0.))
        });
        let raw_beat = (plot.duration * f64::from((p.x - plot.bounds.left) / plot.bounds.width())
            - plot.start)
            * plot.tempo
            / 60.;
        let segment = if nearest.is_none() && !range {
            ordered.windows(2).find_map(|pair| {
                let ((i, a), (_, b)) = (pair[0], pair[1]);
                let t = (raw_beat - a["beat"].as_f64()?)
                    / (b["beat"].as_f64()? - a["beat"].as_f64()?);
                if !(0.0..1.).contains(&t) {
                    return None;
                }
                let y = a["value"].as_f64()?
                    + (b["value"].as_f64()? - a["value"].as_f64()?)
                        * crate::studio::automation_curve(
                            t,
                            a["interpolation"].as_str().unwrap_or("step"),
                            a["bend"].as_f64().unwrap_or(0.),
                        );
                ((plot.position(raw_beat, y).y - p.y).abs() < 4.).then_some(i)
            })
        } else {
            None
        };
        let coincident = points
            .iter()
            .position(|p| p["parameter"] == param && p["beat"].as_f64() == Some(beat));
        let index = nearest.or(segment).or(coincident).unwrap_or_else(|| {
            points.push(
                json!({"parameter":param,"beat":beat,"value":value,"interpolation":"linear"}),
            );
            points.len() - 1
        });
        if nearest.is_none() && segment.is_none() && coincident.is_some() && !range {
            points[index]["value"] = json!(value);
        }
        let drag = crate::studio::LaneDrag {
            start_beat: points[index]["beat"].as_f64().unwrap_or(beat),
            input: b.processing_input.clone(),
            plugin: slot["plugin"].clone(),
            stage,
            param,
            down: p,
            range,
            segment: segment.is_some(),
            original,
            points,
            index,
            plot,
        };
        drop(w);
        let remove = self.modifiers.alt_key();
        if remove && nearest.is_none() {
            return true;
        }
        self.config.studio.sample_stage.selected = if range || remove {
            None
        } else {
            drag.points[index]["beat"].as_f64()
        };
        self.config.studio.sample_stage.lane_drag = Some(drag);
        if remove {
            self.config
                .studio
                .sample_stage
                .lane_drag
                .as_mut()
                .unwrap()
                .points
                .remove(index);
            self.finish_sample_lane();
        }
        self.needs_redraw = true;
        true
    }

    fn finish_sample_lane(&mut self) -> bool {
        let Some(d) = self.config.studio.sample_stage.lane_drag.take() else {
            return false;
        };
        self.needs_redraw = true;
        if d.range || d.original == serde_json::json!(d.points) {
            return true;
        }
        if let Some(host) = &self.config.studio.workspace {
            let w = host.lock().unwrap();
            let Some(b) = w.sample_editor() else {
                return true;
            };
            let slot = if d.stage == 0 {
                &b.plugin_draft
            } else {
                &b.plugin_draft["effects"][d.stage - 1]
            };
            if b.processing_input != d.input
                || slot["plugin"] != d.plugin
                || slot["automation"] != d.original
            {
                return true;
            }
        }
        self.region_save_error = self
            .project_command(crate::session::SessionCommand::SetPluginAutomation {
                points: serde_json::Value::Array(d.points).to_string(),
                stage: d.stage,
            })
            .err();
        true
    }

    fn on_pointer_pressed(&mut self) {
        if self.press_sample_lane() {
            return;
        }
        self.toolbar_focus = None;
        if self
            .config
            .studio
            .metadata_input
            .as_ref()
            .is_some_and(|v| v.0 == "roll-tags")
            && self
                .studio_layout()
                .is_some_and(|ui| ui.tag_entry_contains(self.pointer()))
        {
            self.needs_redraw = true;
            return;
        }
        let hit = self.control_under_cursor();
        let control = hit.map(|control| {
            string_press_control(control, self.modifiers, cfg!(target_os = "macos"))
        });
        if self.config.studio.roll_menu.take().is_some() {
            self.needs_redraw = true;
            if !matches!(control, Some(Control::ProjectAction(_))) {
                return;
            }
        }
        if !matches!(control, Some(Control::GridField(_))) {
            self.last_grid_click = None;
        }
        if !matches!(control, Some(Control::MixerField(_))) {
            self.last_mixer_click = None;
        }
        self.config.studio.metadata_input = None;
        if matches!(
            control,
            Some(
                Control::TrackString(_)
                    | Control::TrackHeader(_)
                    | Control::Region(..)
                    | Control::RegionMarquee
            )
        ) {
            self.config.studio.selected_section = None;
        }
        self.config.studio.property_input = None;
        self.config.studio.gain_input = None;
        self.config.studio.grid_edit = None;
        self.media_focused = self.studio_open
            && (self
                .studio_layout()
                .and_then(|l| l.media_panel())
                .is_some_and(|p| p.contains(self.pointer()))
                || (control == Some(Control::ProjectMedia)
                    && !self.config.studio.state.media_open));
        self.config.studio.library_search_focused = matches!(
            control,
            Some(Control::ProjectAction(
                crate::projects::MenuAction::LibrarySearch
            ))
        );
        self.config.studio.headers_focused = false;
        self.track_list_focused = matches!(
            control,
            Some(
                Control::TrackString(_)
                    | Control::TrackHeader(_)
                    | Control::ToggleSelectedTrackHeight
            )
        );
        self.library_drag = match control {
            Some(Control::ProjectAction(crate::projects::MenuAction::LibraryListen(i))) => {
                self.config.studio.workspace.as_ref().and_then(|host| {
                    host.lock()
                        .unwrap()
                        .browser
                        .as_ref()?
                        .entries
                        .get(i)
                        .map(|e| (e.source.clone(), self.pointer()))
                })
            }
            _ => None,
        };
        self.pressed = control.filter(|control| {
            matches!(
                control,
                Control::Back
                    | Control::PlayPause
                    | Control::Forward
                    | Control::Cycle
                    | Control::Fullscreen
                    | Control::FollowPlayhead
                    | Control::ToggleSelectedTrackHeight
                    | Control::ToggleTrackWaveformDisplayNormalization
                    | Control::ArrangeMenu(_)
                    | Control::TimingOption(_)
                    | Control::Ruler
                    | Control::SectionLaunch
                    | Control::Snap
                    | Control::SnapPlayhead
                    | Control::GoToCycleStart
                    | Control::PlayFromCycleStart
                    | Control::SelectedTrackFlag(_)
                    | Control::DeleteSelectedTracks
                    | Control::MoveSelectedTracks(_)
                    | Control::SelectAllRegions
                    | Control::SelectRegionsInCycle
                    | Control::CopySelectedRegions
                    | Control::DuplicateSelectedRegions
                    | Control::DeleteSelectedRegions
                    | Control::CopyCycleRange
                    | Control::PasteAtPlayhead
                    | Control::SetCycleToSelectedRegions
                    | Control::AgentPane
                    | Control::ProjectMedia
                    | Control::ToggleTrackHeaders
                    | Control::ToggleInspector
                    | Control::GainDown
                    | Control::GainUp
                    | Control::History(_)
                    | Control::Zoom(_)
                    | Control::LaneView(_)
                    | Control::Focus
            )
        });
        if control.is_some_and(|c| self.activate_arrange_control(c)) {
            return;
        }
        match control {
            Some(c @ (Control::ArrangeMenu(_) | Control::SnapPlayhead)) => self.toolbar_action(c),
            Some(Control::ProjectAction(action)) => self.project_menu_action(action),
            Some(
                c @ (Control::AgentPane
                | Control::ProjectMedia
                | Control::ToggleTrackHeaders
                | Control::ToggleInspector
                | Control::Cycle
                | Control::Focus
                | Control::Fullscreen
                | Control::LaneView(_)),
            ) => self.toolbar_action(c),
            Some(
                c @ (Control::MediaBack
                | Control::MediaLocate
                | Control::MediaAuto
                | Control::MediaItem(_)
                | Control::MediaAudition(_)
                | Control::MediaGroup(_)
                | Control::MediaPlacement(..)),
            ) => {
                use crate::session::SessionCommand::*;
                if let Control::MediaAudition(i) = c {
                    let s = &mut self.config.studio;
                    if s.media_detail.is_none() {
                        s.media_highlight =
                            Some(s.project_media.visible(&s.arrangement)[i].key.clone());
                    }
                }
                let s = &self.config.studio;
                let entries = s.project_media.visible(&s.arrangement);
                let detail = entries
                    .iter()
                    .find(|e| Some(&e.key) == s.media_detail.as_ref());
                let cmd = match c {
                    Control::MediaBack => InspectProjectMedia { key: None },
                    Control::MediaLocate => SetMediaLocateRegion {
                        enabled: !s.media_locate_region,
                    },
                    Control::MediaAuto => SetMediaAutoPreview {
                        enabled: !s.media_auto_preview,
                    },
                    Control::MediaItem(i) => InspectProjectMedia {
                        key: Some(entries[i].key.clone()),
                    },
                    Control::MediaAudition(i) => AuditionProjectMedia {
                        key: (s.media_playing.as_ref() != Some(&entries[i].key))
                            .then(|| entries[i].key.clone()),
                    },
                    Control::MediaGroup(i) => {
                        let t = &detail.unwrap().tracks[i];
                        SetMediaTrackExpanded {
                            track_id: t.track_id.clone(),
                            expanded: !s.media_expanded.contains(&t.track_id),
                        }
                    }
                    Control::MediaPlacement(i, j) => {
                        use crate::session::RegionSelectionMode::*;
                        let command = if cfg!(target_os = "macos") {
                            self.modifiers.super_key()
                        } else {
                            self.modifiers.control_key()
                        };
                        let selection = match (self.modifiers.shift_key(), command) {
                            (true, true) => AddRange,
                            (true, false) => Range,
                            (false, true) => Toggle,
                            _ => Replace,
                        };
                        RevealRegion {
                            id: detail.unwrap().tracks[i].placements[j].0.clone(),
                            selection,
                            audition: selection == Replace,
                            locate: selection == Replace && s.media_locate_region,
                        }
                    }
                    _ => unreachable!(),
                };
                if let Err(e) = self.session_command(cmd) {
                    self.region_save_error = Some(e);
                }
            }
            Some(Control::MediaGrid(grid)) => self.set_project_media_view(None, Some(grid), None),
            Some(Control::GainDown) => self.edit_region_gain(-1., false),
            Some(Control::GainUp) => self.edit_region_gain(1., false),
            Some(Control::RegionProperty(i)) => {
                if let Some(field) = self
                    .config
                    .studio
                    .property_rows()
                    .get(i)
                    .and_then(|r| r.property)
                {
                    if field == crate::region_inspector::Property::ChooseSource {
                        let studio = &mut self.config.studio;
                        studio.set_choosing_source(!studio.choosing_source);
                    } else if field == crate::region_inspector::Property::UseSource {
                        let source = self.config.studio.property_rows()[i].label.clone();
                        if self.apply_property(i, &source) {
                            let studio = &mut self.config.studio;
                            studio.set_choosing_source(false);
                            studio.inspector_scroll = 0.;
                        }
                    } else if field.takes_input() {
                        self.config.studio.property_input = Some((i, String::new()));
                    } else {
                        self.apply_property(i, "");
                    }
                }
            }
            Some(Control::TimingOption(key)) => {
                let s = &self.config.studio;
                let id = s.selected_section.clone();
                let (_, next) = s.timeline_setting(key);
                self.region_save_error = self.save_timeline(key, next, id.as_deref()).err();
            }
            Some(Control::Ruler) => {
                self.config.studio.beat_ruler = !self.config.studio.beat_ruler;
                self.config.studio.timeline_revision += 1;
            }
            Some(Control::SectionLaunch) => {
                let _ = self.set_launch_quantization(self.config.studio.launch_quantization.next());
            }
            Some(Control::Snap) => {
                let choices = fframes::SnapDivision::ALL;
                let studio = &mut self.config.studio;
                let i = choices.iter().position(|v| *v == studio.snap).unwrap();
                studio.snap = choices[(i + 1) % choices.len()];
                studio.timeline_revision += 1;
            }
            Some(Control::GridField(field)) => {
                let grid = self.config.studio.arrangement.music.unwrap_or_default();
                let point = self.pointer();
                if self.last_grid_click.take().is_some_and(|(old, p, t)| {
                    old == field
                        && t.elapsed() <= Duration::from_millis(500)
                        && (p - point).length() <= 5.
                }) {
                    self.config.studio.grid_edit = Some(GridEdit::Text {
                        field,
                        text: field.value(grid),
                        replace: true,
                    });
                } else {
                    self.config.studio.grid_edit = Some(GridEdit::Drag {
                        field,
                        initial: grid,
                        pending: grid,
                        origin_y: point.y,
                        fine: self.modifiers.shift_key(),
                        moved: false,
                    });
                    self.set_drag(Some(Control::GridField(field)));
                }
                self.needs_redraw = true;
            }
            Some(Control::MixerField(kind)) => self.begin_mixer_edit(kind),
            Some(Control::EnterGain) => self.config.studio.gain_input = Some(String::new()),
            Some(Control::ArrangeSeek) => self.set_drag(Some(Control::ArrangeSeek)),
            Some(Control::RegionMarquee) => self.begin_region_marquee(None),
            Some(Control::Region(row, col)) if self.modifiers.shift_key() => {
                self.begin_region_marquee(Some((row, col)));
            }
            Some(c @ Control::Region(row, col)) => {
                self.config.studio.duplicate_drag = self.modifiers.alt_key();
                self.config.studio.trim_left = if self.modifiers.is_empty() {
                    self.studio_layout().and_then(|ui| {
                        ui.trim_edge(&self.config.studio, row, col, self.pointer().x)
                    })
                } else {
                    None
                };
                let toggle = self.modifiers.shift_key()
                    || self.modifiers.super_key()
                    || self.modifiers.control_key();
                self.config.studio.select_region(row, col, toggle);
                (self.config.on_selection)(
                    &self.config.studio.arrangement,
                    &self.config.studio.selection,
                );
                if !toggle {
                    self.scene_press_axis = self.pointer().x;
                    self.set_drag(Some(c));
                }
            }
            Some(Control::Back) => {
                let _ = self.navigate("back_second");
            }
            Some(Control::Forward) => {
                let _ = self.navigate("forward_second");
            }
            Some(Control::CycleRuler(mode))
                if mode != CycleDragMode::Create
                    && (if cfg!(target_os = "macos") {
                        self.modifiers.super_key()
                    } else {
                        self.modifiers.control_key()
                    }) =>
            {
                let _ = self.seek_cycle_start(self.clock.is_playing());
            }
            Some(control @ Control::CycleRuler(mode)) => {
                if let Some(ui) = self.studio_layout() {
                    let anchor_seconds = ui.pointer_seconds(self.pointer(), &self.config.studio);
                    self.scene_press_axis = self.pointer().x;
                    self.config.studio.cycle_drag = Some(CycleDrag {
                        mode,
                        anchor_seconds,
                        active: false,
                        pending: None,
                    });
                    self.set_drag(Some(control));
                }
            }
            Some(control @ (Control::Seek | Control::Timeline)) => {
                if !self.config.studio.selection.is_empty() {
                    self.config.studio.selection.clear();
                    self.config.studio.preview_move(0.);
                    (self.config.on_selection)(
                        &self.config.studio.arrangement,
                        &self.config.studio.selection,
                    );
                }
                self.set_drag(Some(control));
                self.seek_to_cursor();
            }
            Some(Control::MarkerSource) => {
                let studio = &mut self.config.studio;
                studio.show_video_scenes = !studio.show_video_scenes;
                studio.selected_section = None;
                studio.refresh_metadata();
                studio.timeline_revision += 1;
            }
            Some(Control::TrackName | Control::SectionStart | Control::SectionName) => {
                let studio = &mut self.config.studio;
                let target = if control == Some(Control::TrackName) {
                    studio
                        .active_arrangement_track()
                        .map(|t| ("track", t.id.clone()))
                } else {
                    studio.selected_section.clone().map(|id| {
                        (
                            if control == Some(Control::SectionStart) {
                                "boundary"
                            } else {
                                "section"
                            },
                            id,
                        )
                    })
                };
                studio.metadata_input = target.map(|(kind, id)| (kind.into(), id, String::new()));
                studio.timeline_revision += 1;
            }
            Some(control @ (Control::Scene(_) | Control::Section(_))) => {
                if let Some(ui) = self.studio_layout() {
                    self.scene_press_axis = ui.time_axis(self.pointer());
                }
                self.set_drag(Some(control));
            }
            Some(Control::TrackButton(index, button)) => {
                let track = &self.config.studio.arrangement.tracks[index];
                let id = track.id.clone();
                let targets = self.config.studio.roll_targets(&id);
                let enabled = if targets.len() > 1 {
                    !self.config.studio.all_flagged(button)
                } else {
                    !button.enabled(track.state)
                };
                if matches!(hit, Some(Control::TrackString(_))) {
                    let _ = self
                        .set_track_states(&targets.into_iter().collect(), button.patch(enabled));
                } else {
                    self.config.studio.header_sweep = Some(crate::studio::HeaderSweep {
                        button,
                        enabled,
                        ids: targets.into_iter().collect(),
                        last_y: self.pointer().y,
                    });
                    self.set_drag(control);
                    self.config.studio.timeline_revision += 1;
                    self.needs_redraw = true;
                }
            }
            Some(Control::TrackString(i)) => {
                if let Some(id) = self
                    .config
                    .studio
                    .arrangement
                    .tracks
                    .get(i)
                    .map(|t| t.id.clone())
                {
                    let _ = self.select_track_by_id_with_regions(&id);
                }
            }
            Some(Control::TrackHeader(row)) => {
                let add = if cfg!(target_os = "macos") {
                    self.modifiers.super_key()
                } else {
                    self.modifiers.control_key()
                };
                let range = self.modifiers.shift_key();
                if (range || add)
                    && matches!(
                        self.config.studio.view_mode(),
                        crate::studio::TimelineViewMode::Regions
                            | crate::studio::TimelineViewMode::Tracks
                    )
                {
                    self.config.studio.extend_headers(row, range, add);
                    self.needs_redraw = true;
                } else {
                    self.select_track_header(row);
                    self.config.studio.headers_focused = self.config.studio.view_mode()
                        != crate::studio::TimelineViewMode::PackedLanes;
                }
            }
            Some(Control::MediaHarmony) => {
                let s = &self.config.studio;
                if let Some(key) = &s.media_detail
                    && let Some(id) = s
                        .project_media
                        .entries(&s.arrangement)
                        .iter()
                        .find(|e| &e.key == key)
                        .and_then(|e| e.asset_id.clone())
                {
                    self.inspect_harmony(serde_json::json!({"asset_id":id}))
                }
            }
            Some(
                c @ (Control::ToggleEnergy
                | Control::EnergyScope
                | Control::EnergyMode
                | Control::EnergyRefresh
                | Control::ToggleHarmony
                | Control::ToggleArrangeOverview
                | Control::ArrangeOverviewStyle(_)),
            ) => self.toolbar_action(c),
            Some(
                control @ (Control::EnergyDivider
                | Control::HarmonyDivider
                | Control::PreviewTimelineDivider
                | Control::LibraryDivider
                | Control::TrackHeaderDivider
                | Control::InspectorDivider),
            ) => self.set_drag(Some(control)),
            Some(Control::PlayPause) => self.toggle_play(),
            Some(_) => {}
            // Clicking the video itself toggles playback too
            None => self.toggle_play_with_flash(),
        }
        self.follow_motion();
        self.needs_redraw = true;
    }

    fn activate_arrange_control(&mut self, control: Control) -> bool {
        match control {
            control @ (Control::GoToCycleStart | Control::PlayFromCycleStart) => {
                let _ = self.seek_cycle_start(
                    control == Control::PlayFromCycleStart || self.clock.is_playing(),
                );
            }
            Control::DeleteSelectedTracks => self.prompt_delete_tracks(),
            Control::DeleteSelectedRegions => {
                self.region_save_error = self.delete_selected_regions().err();
                self.needs_redraw = true;
            }
            Control::DuplicateSelectedRegions => {
                self.region_save_error = self.duplicate_selection(None).err();
                self.needs_redraw = true;
            }
            Control::CopySelectedRegions => {
                self.region_save_error = self.copy_selected_regions().err();
                self.needs_redraw = true;
            }
            Control::SelectAllRegions => {
                self.region_save_error = self.select_all_regions().err();
            }
            Control::SelectRegionsInCycle => {
                self.region_save_error = self.select_regions_in_cycle().err();
                self.needs_redraw = true;
            }
            Control::CopyCycleRange => {
                self.region_save_error = self.copy_marked_range().err();
                self.needs_redraw = true;
            }
            Control::PasteAtPlayhead => {
                self.region_save_error = self.paste_at_playhead().err();
                self.needs_redraw = true;
            }
            Control::SetCycleToSelectedRegions => self.set_cycle_to_selected_regions(),
            Control::TrimEdge(left) => {
                let s = &mut self.config.studio;
                if let Some(i) = s
                    .property_rows()
                    .iter()
                    .position(|r| r.property == Some(crate::region_inspector::Property::Trim(left)))
                {
                    s.state.inspector_open = true;
                    s.inspector_scroll = i as f32 * 26.;
                    s.property_input = Some((i, String::new()));
                    self.refresh_lane_view();
                }
            }
            Control::SelectedTrackFlag(button) => {
                let s = &self.config.studio;
                self.region_save_error = self
                    .set_track_states(
                        &s.selected_track_ids(),
                        button.patch(!s.all_flagged(button)),
                    )
                    .err();
            }
            Control::MoveSelectedTracks(direction) => {
                self.region_save_error = self.move_selected_tracks(direction).err();
            }
            Control::MoveTrack | Control::MixerField("track_position") => {
                if let Some(t) = self.config.studio.active_arrangement_track()
                    && !t.state.locked
                {
                    let id = t.id.clone();
                    self.config.studio.state.inspector_open = true;
                    self.config.studio.metadata_input =
                        Some(("track_position".into(), id, String::new()));
                    self.refresh_lane_view();
                }
            }
            Control::FollowPlayhead => {
                self.config.studio.state.follow_playhead = !self.config.studio.state.follow_playhead
            }
            Control::ToggleTrackWaveformDisplayNormalization => {
                let state = &mut self.config.studio.state;
                state.track_waveform_display_normalized = !state.track_waveform_display_normalized;
            }
            Control::ToggleSelectedTrackHeight if self.config.studio.selected_row().is_some() => {
                self.config.studio.state.selected_track_height_expanded =
                    !self.config.studio.state.selected_track_height_expanded;
                self.reveal_track_row(self.config.studio.selected_row().unwrap());
            }
            Control::ToggleSelectedTrackHeight => {}
            Control::History(direction) => self.apply_history(direction),
            Control::Zoom(action) => self.apply_zoom(action),
            _ => return false,
        }
        self.follow_motion();
        self.needs_redraw = true;
        true
    }

    fn bounded_trim(&self, left: bool, delta: f64) -> Result<f64, String> {
        let s = &self.config.studio;
        crate::region_inspector::trim_delta(
            &s.arrangement,
            &s.selection,
            left,
            delta,
            s.duration_seconds(),
            |key| match self.config.media?.resolve_audio(key)? {
                fframes::AudioData::Preloaded(d) => {
                    Some(d.samples.len() as f64 / d.sample_rate as f64)
                }
                _ => None,
            },
        )
    }

    fn apply_property(&mut self, index: usize, input: &str) -> bool {
        let studio = &self.config.studio;
        if studio.arrangement.selection_locked(&studio.selection, 0) {
            self.region_save_error = Some("Selection includes a locked track".into());
            return false;
        }
        let Some(row) = studio.property_rows().get(index) else {
            return false;
        };
        let Some(property) = row.property else {
            return false;
        };
        if matches!(
            property,
            crate::region_inspector::Property::Source
                | crate::region_inspector::Property::UseSource
        ) && !matches!(
            self.config.media.and_then(|m| m.resolve_audio(input)),
            Some(fframes::AudioData::Preloaded(_))
        ) {
            self.region_save_error = Some(format!("Unknown sample: {}", input));
            return false;
        }
        let duration = studio
            .workspace
            .as_ref()
            .and_then(|w| {
                w.lock()
                    .unwrap()
                    .song()
                    .ok()
                    .map(|s| s.doc.duration_seconds)
            })
            .unwrap_or(self.config.duration_in_frames as f64 / self.config.fps as f64);
        let mut project = studio.arrangement.clone();
        let trim = if let crate::region_inspector::Property::Trim(left) = property {
            match input
                .parse()
                .map_err(|_| "Enter a signed delta in seconds".to_owned())
                .and_then(|delta| self.bounded_trim(left, delta))
            {
                Ok(d) => Some((left, d)),
                Err(e) => {
                    self.region_save_error = Some(e);
                    return false;
                }
            }
        } else {
            None
        };
        let mut changes = Vec::new();
        for r in project
            .tracks
            .iter_mut()
            .flat_map(|t| &mut t.regions)
            .filter(|r| studio.selection.contains(&r.id))
        {
            let before = r.clone();
            if let Some((left, delta)) = trim {
                crate::region_inspector::trim(r, left, delta)
            } else if let Err(error) =
                property.apply_grid(r, input, &row.value, duration, project.music)
            {
                self.region_save_error = Some(error);
                return false;
            }
            if before.start != r.start
                || before.duration != r.duration
                || before.sample != r.sample
                || before.mix != r.mix
            {
                changes.push(fframes::RegionPosition {
                    id: r.id.clone(),
                    start: r.start,
                });
            }
        }
        self.region_save_error = None;
        self.record_region_edit(project, changes);
        self.region_save_error.is_none()
    }

    fn edit_region_gain(&mut self, db: f32, absolute: bool) {
        let studio = &self.config.studio;
        let mut project = studio.arrangement.clone();
        let changes = if absolute {
            project.set_selected_gain(&studio.selection, db)
        } else {
            project.adjust_selected_gain(&studio.selection, db)
        };
        self.record_region_edit(project, changes);
    }

    fn prompt_delete_tracks(&mut self) {
        let count = self.config.studio.selected_track_ids().len();
        let tracks = if count == 1 { "track" } else { "tracks" };
        self.region_save_error = self
            .delete_tracks(|n| {
                let regions = if n == 1 { "region" } else { "regions" };
                Ok(rfd::MessageDialog::new()
                    .set_title(format!("Delete {count} {tracks} and {n} {regions}?"))
                    .set_description(
                        "This includes regions outside the cycle. Samples stay in Project Media.",
                    )
                    .set_level(rfd::MessageLevel::Warning)
                    .set_buttons(rfd::MessageButtons::OkCancelCustom(
                        "Delete".into(),
                        "Cancel".into(),
                    ))
                    .show()
                    == rfd::MessageDialogResult::Custom("Delete".into()))
            })
            .err();
        self.needs_redraw = true;
    }

    fn delete_tracks(
        &mut self,
        confirm: impl FnOnce(usize) -> Result<bool, String>,
    ) -> Result<std::collections::BTreeSet<String>, String> {
        let s = &self.config.studio;
        let ids = s.selected_track_ids();
        let mut next = s.arrangement.clone();
        let Some(removed) = ArrangementEdit::delete_tracks(&mut next, &ids, confirm)? else {
            return Ok(Default::default());
        };
        let mut w = s
            .workspace
            .as_ref()
            .ok_or("Open an editable project")?
            .lock()
            .unwrap();
        if w.reload {
            return Err("Project is reloading".into());
        }
        let duration = w.song()?.doc.duration_seconds;
        w.save_structural_edit(&next, duration)?;
        w.restored_region_selection = Some(s.selection.difference(&removed).cloned().collect());
        self.remember_transport(&mut w);
        Ok(removed)
    }

    fn delete_selected_regions(&mut self) -> Result<(), String> {
        let s = &self.config.studio;
        let mut w = s
            .workspace
            .as_ref()
            .ok_or("Open an editable project")?
            .lock()
            .unwrap();
        if w.reload {
            return Err("Project is reloading".into());
        }
        let mut next = s.arrangement.clone();
        next.delete_selected_regions(&s.selection)?;
        let duration = w.song()?.doc.duration_seconds;
        w.save_structural_edit(&next, duration)?;
        w.restored_region_selection = Some(Default::default());
        self.remember_transport(&mut w);
        Ok(())
    }

    fn duplicate_selected(&mut self, delta: f64, shift: isize) -> Result<(), String> {
        self.duplicate_selection(Some((delta, shift)))
    }

    fn duplicate_selection(&mut self, offset: Option<(f64, isize)>) -> Result<(), String> {
        let s = &self.config.studio;
        let mut w = s
            .workspace
            .as_ref()
            .ok_or("Open an editable project")?
            .lock()
            .unwrap();
        if w.reload {
            return Err("Project is reloading".into());
        }
        let mut next = s.arrangement.clone();
        let duration = w.song()?.doc.duration_seconds;
        use crate::time_range::TimeRangeCopy;
        let (copies, end) = match offset {
            Some((delta, shift)) => (
                TimeRangeCopy::duplicate(&mut next, &s.selection, delta, shift, duration)?,
                duration,
            ),
            None => TimeRangeCopy::duplicate_after(&mut next, &s.selection)?,
        };
        w.save_structural_edit(&next, duration.max(end))?;
        w.restored_region_selection = Some(copies.into_iter().collect());
        self.remember_transport(&mut w);
        Ok(())
    }

    fn move_selected_regions(&mut self, delta: f64, shift: isize) {
        let studio = &self.config.studio;
        let mut project = studio.arrangement.clone();
        let moves = project.move_selected_across(
            &studio.selection,
            delta,
            self.config.duration_in_frames as f64 / self.config.fps as f64,
            shift,
        );
        self.record_region_edit(project, moves);
    }

    fn record_region_edit(
        &mut self,
        project: fframes::SampleArrangement,
        moves: Vec<fframes::RegionPosition>,
    ) {
        let studio = &self.config.studio;
        if !moves.is_empty() {
            let edit = ArrangementEdit::capture(&studio.arrangement, &project, &studio.selection);
            if self.commit_arrangement(project, moves) {
                self.config.studio.history.record(edit);
            }
        }
    }

    fn remember_transport(&self, w: &mut crate::projects::Workspace) {
        w.resume_transport = Some((
            self.transport_seconds(),
            self.clock.is_playing(),
            self.config.studio.cycle_range.clone(),
            self.cycle_enabled,
            self.config
                .studio
                .arrangement
                .music
                .filter(|_| self.config.studio.cycle_beats)
                .map(|g| g.bpm),
        ));
    }
    fn can_select_all_regions(&self) -> bool {
        let s = &self.config.studio;
        self.studio_open
            && !self.media_focused
            && !s.file_menu
            && s.editable_arrangement
            && !s.library_search_focused
            && self.drag.is_none()
            && s.metadata_input.is_none()
            && s.property_input.is_none()
            && s.gain_input.is_none()
            && s.grid_edit.is_none()
    }

    fn select_all_regions(&mut self) -> Result<(), String> {
        let s = &mut self.config.studio;
        if !s.editable_arrangement {
            return Err("No editable arrangement".into());
        }
        s.selected_section = None;
        s.set_region_selection(crate::time_range::all_region_ids(&s.arrangement));
        (self.config.on_selection)(&s.arrangement, &s.selection);
        self.needs_redraw = true;
        Ok(())
    }

    fn select_regions_in_cycle(&mut self) -> Result<(), String> {
        let s = &mut self.config.studio;
        let ids = crate::time_range::TimeRangeCopy::intersecting(
            &s.arrangement,
            s.cycle_range.as_ref().ok_or("Mark a Cycle first")?,
        );
        s.selected_section = None;
        s.set_region_selection(ids);
        (self.config.on_selection)(&s.arrangement, &s.selection);
        self.needs_redraw = true;
        Ok(())
    }
    fn copy_selected_regions(&mut self) -> Result<(), String> {
        let s = &self.config.studio;
        let c = crate::time_range::TimeRangeCopy::selected(&s.arrangement, &s.selection)?;
        let mut w = s
            .workspace
            .as_ref()
            .ok_or("Open an editable project")?
            .lock()
            .unwrap();
        w.time_range_clipboard = Some(c);
        self.needs_redraw = true;
        Ok(())
    }
    fn copy_marked_range(&mut self) -> Result<(), String> {
        let s = &self.config.studio;
        let range = s.cycle_range.clone().ok_or("Mark a Cycle range to copy")?;
        let mut w = s
            .workspace
            .as_ref()
            .ok_or("Open an editable project")?
            .lock()
            .unwrap();
        w.time_range_clipboard = Some(crate::time_range::TimeRangeCopy::capture(
            &s.arrangement,
            range,
            w.song()?.doc.duration_seconds,
        )?);
        self.needs_redraw = true;
        Ok(())
    }
    fn paste_at_playhead(&mut self) -> Result<(), String> {
        let s = &self.config.studio;
        let mut w = s
            .workspace
            .as_ref()
            .ok_or("Open an editable project")?
            .lock()
            .unwrap();
        if w.reload {
            return Err("Project is reloading".into());
        }
        let mut next = s.arrangement.clone();
        let duration = w.song()?.doc.duration_seconds;
        let (_, end) = w
            .time_range_clipboard
            .as_ref()
            .ok_or("Copy a time range first")?
            .paste(&mut next, self.transport_seconds())?;
        w.save_structural_edit(&next, duration.max(end))?;
        self.remember_transport(&mut w);
        Ok(())
    }
    fn apply_history(&mut self, direction: Direction) {
        if let Some(w) = self.config.studio.workspace.clone() {
            let result = (|| {
                let mut ws = w.lock().unwrap();
                let redo = matches!(direction, Direction::Redo);
                let turn = if redo {
                    ws.agent_redo()
                } else {
                    ws.agent_undo()
                }
                .map(str::to_owned);
                let mixer = ws.mixer_replay(matches!(direction, Direction::Redo));
                let swapped = ws.replay(redo)?;
                if let Some(id) = turn {
                    drop(ws);
                    self.replay_agent_activity(&id, redo);
                    ws = w.lock().unwrap();
                }
                if mixer {
                    let doc = &ws.song()?.doc;
                    self.config.studio.arrangement = doc.translate(&doc.arrangement, false)?;
                    self.publish_mixer();
                }
                if ws.reload {
                    self.remember_transport(&mut ws);
                }
                if swapped {
                    self.install_source_swap(&ws)?;
                } else {
                    self.needs_redraw = true;
                    self.config.studio.timeline_revision += 1;
                }
                Ok::<(), String>(())
            })();
            self.region_save_error = result.err();
            return;
        }

        if let Some((project, moves)) = self
            .config
            .studio
            .history
            .prepare(&self.config.studio.arrangement, direction)
            && self.commit_arrangement(project, moves)
        {
            self.config.studio.history.did_apply(direction);
        }
    }

    fn create_arrangement_section(
        &mut self,
        name: &str,
        start_bar: Option<u32>,
        start_seconds: Option<f64>,
    ) -> Result<String, String> {
        let studio = &self.config.studio;
        if !studio.editable_arrangement {
            return Err("No editable arrangement".into());
        }
        let mut project = studio.arrangement.clone();
        let before = project.sections.clone();
        let id = ArrangementEdit::create_arrangement_section(
            &mut project,
            name,
            start_bar,
            start_seconds,
            studio.duration_seconds(),
        )?;
        let edit = ArrangementEdit::sections(before, project.sections.clone());
        if !self.commit_arrangement(project, Vec::new()) {
            return Err(self.region_save_error.clone().unwrap_or_default());
        }
        self.config.studio.history.record(edit);
        Ok(id)
    }

    fn begin_mixer_edit(&mut self, kind: &'static str) {
        let id = if kind == "master_level" {
            String::new()
        } else {
            self.config
                .studio
                .active_arrangement_track()
                .map(|t| t.id.clone())
                .unwrap_or_default()
        };
        if self.last_mixer_click.take().is_some_and(|(k, i, time)| {
            k == kind && i == id && time.elapsed() < Duration::from_millis(500)
        }) {
            self.region_save_error = self.edit_metadata(kind, &id, "0").err();
        } else if let Some(initial) = self.mixer_value(kind, &id) {
            self.config.studio.mixer_drag = Some(crate::studio::MixerDrag {
                kind,
                id,
                initial,
                value: initial,
                origin_y: self.pointer().y,
                moved: false,
            });
            self.set_drag(Some(Control::MixerField(kind)));
        }
        self.needs_redraw = true;
    }
    fn mixer_value(&self, kind: &str, id: &str) -> Option<f32> {
        let a = &self.config.studio.arrangement;
        if kind == "master_level" {
            return a.master_gain_db;
        }
        let s = a.tracks.iter().find(|t| t.id == id)?.state;
        Some(if kind == "track_pan" {
            s.pan
        } else {
            s.gain_db
        })
    }
    fn select_tracks(&mut self, ids: &[String]) -> Result<(), String> {
        self.config.studio.set_headers(ids)?;
        if self.config.studio.selected_row().is_none() {
            self.config
                .studio
                .select_lane_view(crate::studio::TimelineViewMode::Regions);
            self.refresh_lane_view();
        }
        if let Some(row) = self.config.studio.selected_row() {
            self.reveal_track_row(row);
        }
        Ok(())
    }

    fn move_selected_tracks(
        &mut self,
        direction: crate::session::TrackDirection,
    ) -> Result<bool, String> {
        let ids = self.config.studio.selected_track_ids();
        self.reorder_tracks(|song| {
            ArrangementEdit::shift_tracks(song, &ids, direction)?;
            Ok(true)
        })
    }
    fn move_track(&mut self, id: &str, position: usize) -> Result<bool, String> {
        self.reorder_tracks(|song| ArrangementEdit::move_track(song, id, position))
    }
    fn reorder_tracks(
        &mut self,
        mutate: impl FnOnce(&mut fframes::SampleArrangement) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let studio = &self.config.studio;
        let mut w = studio
            .workspace
            .as_ref()
            .ok_or("Open an editable project")?
            .lock()
            .unwrap();
        if w.reload {
            return Err("Project is reloading".into());
        }
        let mut next = studio.arrangement.clone();
        if !mutate(&mut next)? {
            return Ok(false);
        }
        let duration = w.song()?.doc.duration_seconds;
        w.save_structural_edit(&next, duration)?;
        self.remember_transport(&mut w);
        Ok(true)
    }
    fn edit_metadata(&mut self, kind: &str, id: &str, value: &str) -> Result<(), String> {
        if matches!(kind, "track_level" | "track_pan" | "master_level") {
            let v = value
                .trim()
                .parse::<f32>()
                .map_err(|_| "Enter a numeric mixer value")?;
            let mut next = self.config.studio.arrangement.clone();
            let changed = if kind == "master_level" {
                if !(-96.0..=24.0).contains(&v) {
                    return Err("Gain must be -96 to +24 dB".into());
                }
                next.master_gain_db.replace(v) != Some(v)
            } else {
                next.tracks
                    .iter_mut()
                    .find(|t| t.id == id)
                    .ok_or("Unknown track")?
                    .state
                    .set_mix(
                        (kind == "track_level").then_some(v),
                        (kind == "track_pan").then_some(v),
                    )?
            };
            if changed {
                self.commit_mixer(next)?;
            }
            return Ok(());
        }
        if kind == "track_position" {
            self.move_track(
                id,
                value
                    .trim()
                    .parse()
                    .map_err(|_| "Enter a whole track position starting at 1")?,
            )?;
            return Ok(());
        }
        if kind == "create_section" {
            self.create_arrangement_section(
                value,
                None,
                Some(id.parse().map_err(|_| "Invalid section start")?),
            )?;
            return Ok(());
        }
        if kind == "audio_track_count" {
            let count = value
                .trim()
                .parse()
                .map_err(|_| "Enter a positive track count")?;
            self.project_command(crate::session::SessionCommand::AddAudioTracks { count })?;
            return Ok(());
        }
        if kind.starts_with("plugin_") {
            let mut w = self
                .config
                .studio
                .workspace
                .as_ref()
                .ok_or("Open a project")?
                .lock()
                .unwrap();
            let b = w.browser.as_mut().ok_or("Open Sample Editor")?;
            let q = &mut b.plugin_draft;
            match kind {
                "plugin_fx_auto" => {
                    let i = id.parse::<usize>().map_err(|_| "Invalid effect")?;
                    crate::projects::processing::plugins::set_points(q, i + 1, value)?;
                }
                "plugin_fx_param" => {
                    let (i, k) = id.split_once('/').ok_or("Invalid effect parameter")?;
                    let stage = q["effects"]
                        .get_mut(i.parse::<usize>().map_err(|_| "Invalid effect")?)
                        .ok_or("Missing effect")?;
                    let v = value
                        .parse::<f64>()
                        .map_err(|_| "Enter a value between 0 and 1")?;
                    if !(0.0..=1.0).contains(&v) {
                        return Err("Enter a value between 0 and 1".into());
                    }
                    stage["parameters"][k] = serde_json::json!(v);
                }
                "plugin_name" => {
                    q["render_name"] = if value.trim().is_empty() {
                        serde_json::json!(
                            b.plugin_info["name"]
                                .as_str()
                                .and_then(
                                    |s| crate::projects::processing::plugins::take_name(s).ok()
                                )
                                .unwrap_or_else(|| "Plug-in take".into())
                        )
                    } else {
                        serde_json::json!(crate::projects::processing::plugins::take_name(value)?)
                    };
                }
                "plugin_search" => {
                    b.plugin_candidates = Some(
                        serde_json::from_value(crate::projects::processing::plugins::list(value))
                            .map_err(|e| e.to_string())?,
                    );
                    b.scroll = 0.;
                }
                "plugin_add" | "plugin_note" => {
                    let v: Vec<_> = value.split_whitespace().collect();
                    if v.len() != 5 {
                        return Err(
                            "Enter pitch, start beat, duration in beats, velocity and channel"
                                .into(),
                        );
                    }
                    let num = |i: usize| v[i].parse::<f64>().map_err(|_| "Invalid beat");
                    let integer = |i: usize| v[i].parse::<u8>().map_err(|_| "Invalid MIDI value");
                    let notes = q["notes"].as_array_mut().ok_or("Missing notes")?;
                    let i = id.parse::<usize>().map_err(|_| "Invalid note")?;
                    let key = if kind == "plugin_add" {
                        crate::projects::document::id()
                    } else {
                        notes
                            .get(i)
                            .and_then(|n| n["id"].as_str())
                            .ok_or("Unknown note")?
                            .to_owned()
                    };
                    let n = serde_json::json!({"id":key,"pitch":integer(0)?,"start":num(1)?,"duration":num(2)?,"velocity":integer(3)?,"channel":integer(4)?});
                    if kind == "plugin_add" {
                        notes.push(n)
                    } else {
                        notes[i] = n
                    }
                }
                "plugin_automation" => {
                    crate::projects::processing::plugins::set_points(q, 0, value)?;
                }
                _ => {
                    let n = value.parse::<f64>().map_err(|_| "Enter a number")?;
                    let n = serde_json::json!(n);
                    match kind {
                        "plugin_param" => q["parameters"][id] = n,
                        "plugin_tempo" => {
                            if !n.as_f64().is_some_and(|v| (1.0..=999.0).contains(&v)) {
                                return Err("Processing tempo must be between 1 and 999 BPM".into());
                            }
                            q["tempo"] = n
                        }
                        _ => q["tail_seconds"] = n,
                    }
                }
            }
            return Ok(());
        }
        if kind == "audio_job" {
            self.project_command(crate::session::SessionCommand::RunAudioProcessing {
                request: value.into(),
            })?;
            return Ok(());
        }
        if kind == "corpus" {
            self.project_command(crate::session::SessionCommand::RunCorpusOperation {
                request: crate::projects::corpus::entered(id, value)?,
            })?;
            return Ok(());
        }
        if kind == "inspection" {
            let v = value
                .split_whitespace()
                .map(str::parse::<f64>)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "Enter start and end seconds")?;
            if v.len() != 2 {
                return Err("Enter start and exclusive end in seconds".into());
            }
            self.project_command(crate::session::SessionCommand::SetLibraryInspectionDetail {
                request: Some(serde_json::json!({"start":v[0],"end":v[1]}).to_string()),
            })?;
            return Ok(());
        }
        if matches!(kind, "tags-term" | "tags-review" | "tags-model") {
            use serde_json::json;
            let req = match kind {
                "tags-term" => {
                    let (name, prompts) = value
                        .split_once('=')
                        .ok_or("Enter ID=prompt|second prompt")?;
                    let name = name.trim();
                    let key = name.to_lowercase().replace(' ', "_");
                    if let Some(key) = key.strip_prefix('-') {
                        json!({"action":"tags","op":"remove_term","id":format!("custom.{key}")})
                    } else {
                        json!({"action":"tags","op":"import","terms":[{"id":format!("custom.{key}"),"display":name,"prompts":prompts.split('|').map(str::trim).collect::<Vec<_>>(),"threshold":0.28}]})
                    }
                }
                "tags-review" => {
                    let source = crate::projects::library::Source::parse(id)?;
                    let (a, term) = value
                        .trim()
                        .split_at_checked(1)
                        .ok_or("Enter +kick, -kick or ~kick")?;
                    let accept = match a {
                        "+" => Some(true),
                        "-" => Some(false),
                        "~" => None,
                        _ => return Err("Use + to confirm, - to reject or ~ to reset".into()),
                    };
                    json!({"action":"tags","op":"correct","source":source,"term":term.trim(),"accept":accept})
                }
                _ => {
                    let v =
                        self.project_command(crate::session::SessionCommand::GetSemanticLibrary)?;
                    let st = &v["tags"]["libraries"][id];
                    json!({"action":"tags","op":"configure","library":id,"config":{"files":st["files"]==true,"hits":st["hits"]==true,"experimental":st["experimental"]==true,"acoustic":st["acoustic"]==true,"models":value.split_whitespace().collect::<Vec<_>>()}})
                }
            };
            self.project_command(crate::session::SessionCommand::SemanticLibrary {
                request: req.to_string(),
            })?;
            return Ok(());
        }
        if matches!(kind, "roll-strength" | "roll-description" | "roll-tags") {
            let result =
                self.project_command(crate::session::SessionCommand::GetTrackRollSource {
                    track: id.into(),
                })?;
            let mut settings = result["semantic"].clone();
            if kind == "roll-tags" {
                settings["required_tags"] = serde_json::json!(value.trim())
            } else if kind == "roll-strength" {
                settings["strength"] =
                    serde_json::json!(value.trim().parse::<u8>().map_err(|_| "Enter 0–100")?);
            } else {
                settings["description"] = serde_json::json!(value.trim());
            }
            self.project_command(crate::session::SessionCommand::SetSemanticRoll {
                track: id.into(),
                settings: settings.to_string(),
            })?;
            return Ok(());
        }
        if kind == "semantic-query" {
            self.project_command(crate::session::SessionCommand::SetLibraryMatchSearch{query:Some(serde_json::json!({"scope":id,"semantic":{"enabled":true,"strength":100,"description":value},"use_analysis":false}).to_string())})?;
            return Ok(());
        }
        if kind == "match" {
            let mut q = {
                let w = self
                    .config
                    .studio
                    .workspace
                    .as_ref()
                    .ok_or("No workspace")?
                    .lock()
                    .unwrap();
                let s = &w
                    .browser
                    .as_ref()
                    .ok_or("Open Libraries first")?
                    .match_search;
                let mut q = s["query"].clone();
                if id == "add" || id.starts_with("rule-") {
                    q["criteria"] = s["criteria"].clone();
                    q["brightness"] = serde_json::Value::Null;
                    q["decay"] = serde_json::Value::Null;
                }
                if id == "timing" || id == "candidate_timing" {
                    let val = if id == "timing" {
                        &s["reference"]
                    } else {
                        &s["results"][w
                            .browser
                            .as_ref()
                            .unwrap()
                            .match_selected
                            .ok_or("Select a result")?]["interval"]
                    };
                    let source: crate::projects::library::Source =
                        serde_json::from_value(val["source"].clone())
                            .map_err(|_| "No reference")?;
                    q["timing_source"] = serde_json::json!(source.spec());
                }
                q
            };
            let v = value.trim();
            match id {
                "strength" => {
                    q["semantic"]["strength"] =
                        serde_json::json!(v.parse::<u8>().map_err(|_| "Enter a percentage")?)
                }
                "property_filter" => q["property_filter"] = serde_json::json!(v),
                "description" => q["semantic"]["description"] = serde_json::json!(v),
                "timing" | "candidate_timing" => {
                    let src = q.as_object_mut().unwrap().remove("timing_source").unwrap();
                    let nums = v
                        .split_whitespace()
                        .map(str::parse::<f64>)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| "Enter BPM and first beat seconds")?;
                    if nums.len() > 2 {
                        return Err("Enter BPM and first beat seconds".into());
                    }
                    self.project_command(crate::session::SessionCommand::SetLibraryRhythmTiming {
                        source: src.as_str().unwrap().into(),
                        bpm: nums.first().copied(),
                        origin: nums.get(1).copied(),
                    })?;
                }
                "slice" | "radius" | "k" => {
                    q[id] = if v.is_empty() {
                        serde_json::Value::Null
                    } else {
                        serde_json::from_str(v).map_err(|_| "Enter a number")?
                    };
                    if id == "slice" && !q["region"].is_null() {
                        return Err("Region hits use the region source offset".into());
                    }
                }
                "name" | "tag" => {
                    q[id] = if v.is_empty() {
                        serde_json::Value::Null
                    } else {
                        serde_json::json!(v)
                    }
                }
                "scope" => {
                    q["all_libraries"] = serde_json::json!(v == "all");
                    q["song_pool"] = serde_json::json!(v == "song");
                    q["track"] = serde_json::Value::Null;
                    q["scope"] = serde_json::Value::Null;
                    if let Some(track) = v.strip_prefix("track ") {
                        q["track"] = serde_json::json!(track)
                    } else if !v.is_empty() && v != "song" && v != "all" {
                        q["scope"] = serde_json::json!(v)
                    }
                }
                _ => {
                    let ix = id
                        .strip_prefix("rule-")
                        .and_then(|i| i.parse::<usize>().ok());
                    let a = q["criteria"].as_array_mut().ok_or("No criteria")?;
                    if v == "remove" {
                        a.remove(ix.ok_or("Select a rule first")?);
                    } else {
                        let parts = v.split_whitespace().collect::<Vec<_>>();
                        if parts.len() < 2 {
                            return Err("Enter: field direction [weight] [required] [threshold or min max], or remove".into());
                        }
                        let num = |s: &&str| s.parse::<f64>().map_err(|_| "Expected a number");
                        let mut r = serde_json::json!({"field":parts[0],"direction":parts[1],"weight":parts.get(2).map(num).transpose()?.unwrap_or(1.),"required":parts.contains(&"required")});
                        let nums = parts
                            .iter()
                            .skip(3)
                            .filter(|s| **s != "required")
                            .map(num)
                            .collect::<Result<Vec<_>, _>>()?;
                        if parts[1] == "range" {
                            r["min"] = serde_json::json!(nums.first());
                            r["max"] = serde_json::json!(nums.get(1))
                        } else {
                            r["threshold"] = serde_json::json!(nums.first())
                        }
                        if let Some(i) = ix {
                            a[i] = r
                        } else {
                            a.push(r)
                        }
                    }
                }
            }
            self.project_command(crate::session::SessionCommand::SetLibraryMatchSearch {
                query: Some(q.to_string()),
            })?;
            return Ok(());
        }
        let studio = &self.config.studio;
        if !studio.editable_arrangement {
            return Err("No editable arrangement".into());
        }
        let mut project = studio.arrangement.clone();
        let before = ArrangementEdit::apply_metadata(&mut project, kind, id, value)?;
        project.validate()?;
        if project
            .sections
            .last()
            .is_some_and(|s| s.start >= studio.duration_seconds())
        {
            return Err("Boundary outside song".into());
        }
        if before == value {
            return Ok(());
        }
        if !self.commit_arrangement(project, Vec::new()) {
            return Err(self.region_save_error.clone().unwrap_or_default());
        }
        self.config.studio.history.record(ArrangementEdit::metadata(
            kind,
            id,
            before,
            value.into(),
        ));
        Ok(())
    }

    fn set_track_state(
        &mut self,
        id: &str,
        patch: crate::session::TrackPatch,
    ) -> Result<bool, String> {
        self.set_track_states(&[id.to_owned()].into(), patch)
    }

    fn set_track_states(
        &mut self,
        ids: &std::collections::BTreeSet<String>,
        patch: crate::session::TrackPatch,
    ) -> Result<bool, String> {
        let mut project = self.config.studio.arrangement.clone();
        let Some(edit) = ArrangementEdit::patch_tracks(&mut project, ids, patch)? else {
            return Ok(false);
        };
        if !self.commit_arrangement(project, Vec::new()) {
            return Err(self
                .region_save_error
                .clone()
                .unwrap_or_else(|| "Save failed".into()));
        }
        self.config.studio.history.record(edit);
        Ok(true)
    }

    fn save_timeline(
        &mut self,
        setting: &str,
        value: &str,
        id: Option<&str>,
    ) -> Result<(), String> {
        let mut next = self.config.studio.arrangement.clone();
        next.set_timeline(setting, value, id)?;
        if next.timing == self.config.studio.arrangement.timing {
            return Ok(());
        }
        let w = self
            .config
            .studio
            .workspace
            .clone()
            .ok_or("Open an editable project")?;
        let mut w = w.lock().unwrap();
        let end = w.song()?.doc.duration_seconds;
        w.save_structural_edit(&next, end)?;
        self.remember_transport(&mut w);
        Ok(())
    }
    fn save_grid(&mut self, grid: fframes::MusicalGrid) -> Result<(), String> {
        match self.change_grid(grid, false) {
            Err(e)
                if e.starts_with("Extend song")
                    && rfd::MessageDialog::new()
                        .set_title("Extend song?")
                        .set_description(&e)
                        .set_buttons(rfd::MessageButtons::OkCancel)
                        .show()
                        == rfd::MessageDialogResult::Ok =>
            {
                self.change_grid(grid, true)
            }
            result => result,
        }
    }
    fn change_grid(&mut self, grid: fframes::MusicalGrid, extend: bool) -> Result<(), String> {
        if !self.config.studio.editable_arrangement {
            return Err("Project has no editable arrangement".into());
        }
        grid.validate()?;
        let before = self.config.studio.arrangement.music;
        if before != Some(grid) {
            if let Some(w) = self.config.studio.workspace.clone() {
                let mut w = w.lock().unwrap();
                let duration = w.song()?.doc.duration_seconds;
                let (project, end) = self
                    .config
                    .studio
                    .arrangement
                    .retime(grid, duration, extend)?;
                w.save_structural_edit(&project, end)?;
                self.remember_transport(&mut w);
                return Ok(());
            }
            let mut project = self.config.studio.arrangement.clone();
            project.music = Some(grid);
            if !self.commit_arrangement(project, Vec::new()) {
                return Err(self.region_save_error.clone().unwrap_or_default());
            }
            self.config
                .studio
                .history
                .record(ArrangementEdit::grid(before, grid));
        }
        Ok(())
    }

    fn preview_mixer_level(&self, kind: &str, id: &str, value: f32) {
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio {
            if kind == "master_level" {
                audio.mix_levels([], Some(value))
            } else if let Some(t) = self
                .config
                .studio
                .arrangement
                .tracks
                .iter()
                .find(|t| t.id == id)
            {
                let g = if kind == "track_level" {
                    value
                } else {
                    t.state.gain_db
                };
                let p = if kind == "track_pan" {
                    value
                } else {
                    t.state.pan
                };
                audio.mix_levels([(id.to_owned(), (g, p))], None)
            }
        }
    }
    fn publish_mixer(&mut self) {
        self.config.studio.invalidate_energy();
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio {
            let a = &self.config.studio.arrangement;
            audio.mix_levels(
                a.tracks
                    .iter()
                    .map(|t| (t.id.clone(), (t.state.gain_db, t.state.pan))),
                a.master_gain_db,
            );
        }
        self.config.studio.timeline_revision += 1;
        self.needs_redraw = true;
    }
    fn commit_mixer(&mut self, next: fframes::SampleArrangement) -> Result<(), String> {
        self.config
            .studio
            .workspace
            .as_ref()
            .ok_or("Open an editable project")?
            .lock()
            .unwrap()
            .save_mixer(&next)?;
        self.config.studio.arrangement = next;
        self.publish_mixer();
        Ok(())
    }
    fn commit_arrangement(
        &mut self,
        mut project: fframes::SampleArrangement,
        moves: Vec<fframes::RegionPosition>,
    ) -> bool {
        self.needs_redraw = true;
        project.sync_positions();
        if let Err(error) = (self.config.save_regions)(&project) {
            eprintln!("could not save arrangement edit: {error}");
            self.region_save_error = Some(error);
            return false;
        }
        self.region_save_error = None;
        if self.config.studio.arrangement.music != project.music
            || self.config.studio.pending_launch.as_ref().is_some_and(|p| {
                !project
                    .sections
                    .iter()
                    .any(|s| s.id == p.section_id && s.start == p.destination)
            })
        {
            self.cancel_section_launch();
        }
        let studio = &mut self.config.studio;
        if moves.is_empty() {
            studio.invalidate_energy();
            studio.arrangement = project;
            studio.refresh_metadata();
            studio.timeline_revision += 1;
        } else {
            studio.install_edit(project, self.config.media);
        }
        (self.config.on_selection)(&studio.arrangement, &studio.selection);
        self.scheduler
            .seek(self.clock.position(), self.cycle_wrap_active);
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio {
            let ids: std::collections::HashSet<_> = moves.iter().map(|p| p.id.as_str()).collect();
            let regions = studio
                .arrangement
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .filter(|r| ids.contains(r.id.as_str()))
                .cloned();
            audio.edit_regions(regions, &studio.arrangement);
        }
        #[cfg(not(feature = "audio"))]
        let _ = moves;
        true
    }

    fn drop_library_region(
        &mut self,
        source: crate::projects::library::Source,
        track_id: String,
        seconds: f64,
    ) {
        use crate::session::SessionCommand::{ImportLibrarySample, PlaceRegion};
        self.region_save_error = self
            .project_command(ImportLibrarySample {
                scope: vec![source.library.clone()],
                library: source.library,
                path: source.path,
                track: None,
            })
            .and_then(|result| {
                let asset_id = result["created_id"]
                    .as_str()
                    .ok_or("Sample import returned no asset")?
                    .to_owned();
                self.project_command(PlaceRegion {
                    asset_id,
                    track_id,
                    seconds,
                    anchor: None,
                })
            })
            .err();
        self.needs_redraw = true;
    }
    fn on_pointer_released(&mut self) {
        if self.finish_sample_lane() {
            return;
        }
        self.pressed = None;
        if self.drag == Some(Control::LibraryDivider)
            && let Some(width) = self.config.studio.state.library_width
            && let Some(host) = &self.config.studio.workspace
        {
            self.region_save_error = host.lock().unwrap().save_library_width(width).err();
        }
        if let Some((source, start)) = self.library_drag.take() {
            let point = self.pointer();
            if self.cursor_inside
                && (point - start).length() >= 5.
                && let Some((track_id, seconds)) = self
                    .studio_layout()
                    .and_then(|l| l.sample_drop_at(point, &self.config.studio))
            {
                self.drop_library_region(source, track_id, seconds);
                self.needs_redraw = true;
                return;
            }
        }
        let drag = self.drag;
        if let Some(d) = self.config.studio.header_sweep.take() {
            self.set_drag(None);
            self.config.studio.timeline_revision += 1;
            self.needs_redraw = true;
            self.region_save_error = self
                .set_track_states(&d.ids, d.button.patch(d.enabled))
                .err();
            return;
        }
        if let Some(d) = self.config.studio.mixer_drag.take() {
            if d.moved {
                self.region_save_error = self
                    .edit_metadata(d.kind, &d.id, &d.value.to_string())
                    .err();
                self.publish_mixer();
            } else {
                self.last_mixer_click = Some((d.kind, d.id.clone(), Instant::now()));
                self.config.studio.metadata_input = Some((d.kind.into(), d.id, String::new()));
            }
            self.needs_redraw = true;
        }
        if matches!(drag, Some(Control::GridField(_)))
            && let Some(GridEdit::Drag {
                field,
                initial,
                pending,
                moved,
                ..
            }) = self.config.studio.grid_edit.take()
        {
            if moved {
                if initial != pending
                    && let Err(e) = self.save_grid(pending)
                {
                    self.region_save_error = Some(e);
                }
            } else {
                self.last_grid_click = Some((field, self.pointer(), Instant::now()));
            }
            self.needs_redraw = true;
        }
        if let Some(edit) = self.config.studio.cycle_drag.take() {
            if edit.active {
                if let Some(range) = edit.pending
                    && ((edit.mode == CycleDragMode::Create && !self.cycle_enabled)
                        || self.config.studio.cycle_range.as_ref() != Some(&range))
                {
                    self.apply_cycle_range(
                        range,
                        (edit.mode == CycleDragMode::Create).then_some(true),
                    );
                    self.config.studio.cycle_beats = self.config.studio.beat_ruler;
                }
            } else if self
                .config
                .studio
                .cycle_range
                .as_ref()
                .is_some_and(|r| (r.start..=r.end).contains(&edit.anchor_seconds))
            {
                self.toggle_cycle();
            }
            self.needs_redraw = true;
        }
        if drag == Some(Control::ArrangeSeek) && self.control_under_cursor() == drag {
            self.config.studio.set_region_selection(Default::default());
            (self.config.on_selection)(
                &self.config.studio.arrangement,
                &self.config.studio.selection,
            );
            if let Some(ui) = self.studio_layout() {
                self.seek_seconds(
                    ui.pointer_seek_seconds(self.pointer(), &self.config.studio),
                    self.clock.is_playing(),
                );
            }
        }
        if let Some(gesture) = self.config.studio.marquee.take() {
            if gesture.active {
                if let Some(layout) = self.studio_layout() {
                    let ids = layout.marquee_selection(&self.config.studio, &gesture);
                    self.config.studio.set_region_selection(ids);
                }
            } else if let Some((row, col)) = gesture.pressed_region {
                self.config.studio.select_region(row, col, gesture.additive);
            } else {
                self.config.studio.set_region_selection(Default::default());
                if let Some(ui) = self.studio_layout() {
                    self.seek_seconds(
                        ui.pointer_seek_seconds(self.pointer(), &self.config.studio),
                        self.clock.is_playing(),
                    );
                }
            }
            (self.config.on_selection)(
                &self.config.studio.arrangement,
                &self.config.studio.selection,
            );
            self.needs_redraw = true;
        }
        if let Some(Control::Region(row, col)) = drag {
            let studio = &mut self.config.studio;
            if studio.drag_seconds == 0. && studio.drag_tracks == 0 {
                // Keep a multiselection intact on mouse-down for group dragging.
                // A plain click on mouse-up selects only that region.
                studio.selection.clear();
                studio.select_region(row, col, false);
                (self.config.on_selection)(&studio.arrangement, &studio.selection);
            } else {
                let delta = studio.drag_seconds;
                let shift = studio.drag_tracks;
                studio.preview_move(0.);
                if let Some(left) = self.config.studio.trim_left {
                    let index = self.config.studio.property_rows().iter().position(|r| {
                        r.property == Some(crate::region_inspector::Property::Trim(left))
                    });
                    if let Some(i) = index {
                        self.apply_property(i, &delta.to_string());
                    }
                } else if self.config.studio.duplicate_drag {
                    self.region_save_error = self.duplicate_selected(delta, shift).err();
                } else {
                    self.move_selected_regions(delta, shift);
                }
            }
            self.needs_redraw = true;
        }
        self.set_drag(None);
        if let Some(control @ Control::Section(i)) = drag
            && self.control_under_cursor() == Some(control)
        {
            let studio = &mut self.config.studio;
            let id = studio.arrangement.sections[i].id.clone();
            if self.modifiers.alt_key() {
                studio.selected_section = Some(studio.arrangement.sections[i].id.clone());
                studio.state.inspector_open = true;
                self.refresh_lane_view();
            } else {
                let _ = self.launch_section(&id);
            }
        }
        if let Some(control @ Control::Scene(start)) = drag
            && self.control_under_cursor() == Some(control)
        {
            if let Some(scene) = self
                .config
                .studio
                .index
                .scenes
                .iter()
                .rev()
                .find(|s| s.frames.start == start)
            {
                let end = scene.frames.end.min(self.last_frame() + 1);
                if end > start {
                    let fps = self.config.fps as f64;
                    self.mark_cycle(Some(start as f64 / fps..end as f64 / fps), start);
                }
            }
        }
        self.follow_motion();
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn set_arrange_overview(
        &mut self,
        visible: Option<bool>,
        style: Option<crate::session::OverviewStyle>,
    ) {
        let state = &mut self.config.studio.state;
        if let Some(v) = visible {
            state.overview_visible = v;
        }
        if let Some(s) = style {
            state.overview_style = s;
        }
        self.refresh_lane_view();
    }
    fn set_harmonic_view(&mut self, visible: bool, height: Option<u16>) {
        let s = &mut self.config.studio;
        if visible {
            s.sample_stage.open = false;
        } else {
            s.harmony.reset();
        }
        s.state.harmonic_visible = visible;
        if let Some(h) = height {
            s.state.resize_lower_editor(h)
        }
        self.refresh_lane_view()
    }
    fn inspect_harmony(&mut self, a: serde_json::Value) {
        self.set_harmonic_view(true, None);
        let s = &mut self.config.studio;
        if let Some(host) = s.workspace.clone() {
            let w = host.lock().unwrap();
            if let Err(e) = s.request_harmony(&w, a) {
                s.harmony.reset();
                s.harmony.failure(e, s.timeline_revision)
            }
        }
    }
    fn toolbar_action(&mut self, c: Control) {
        match c {
            Control::SnapPlayhead => {
                self.set_snap_playhead(!self.config.studio.state.snap_playhead)
            }
            Control::ArrangeMenu(group) => {
                #[cfg(any(target_os = "macos", windows))]
                self.show_arrange_menu(group);
                #[cfg(not(any(target_os = "macos", windows)))]
                let _ = group;
                self.pressed = None;
            }
            Control::ToggleEnergy
            | Control::EnergyScope
            | Control::EnergyMode
            | Control::EnergyRefresh => {
                let s = &mut self.config.studio;
                match c {
                    Control::ToggleEnergy => {
                        s.state.energy_visible = !s.state.energy_visible;
                        s.energy_refresh();
                    }
                    Control::EnergyScope => {
                        s.state.energy_selected = !s.state.energy_selected;
                        s.energy_refresh();
                    }
                    Control::EnergyMode => {
                        s.state.energy_mode = match s.state.energy_mode.as_str() {
                            "loudness" => "bands",
                            "bands" => "activity",
                            _ => "loudness",
                        }
                        .into()
                    }
                    _ if s.energy.job.busy() => s.invalidate_energy(),
                    _ => s.energy_refresh(),
                }
                self.refresh_lane_view()
            }
            Control::ToggleHarmony => {
                self.set_harmonic_view(!self.config.studio.state.harmonic_visible, None)
            }
            Control::ToggleArrangeOverview => {
                self.set_arrange_overview(Some(!self.config.studio.state.overview_visible), None)
            }
            Control::ArrangeOverviewStyle(style) => self.set_arrange_overview(None, Some(style)),
            Control::ProjectMedia => {
                self.set_project_media_view(Some(!self.config.studio.state.media_open), None, None)
            }
            Control::ToggleTrackHeaders => {
                self.set_track_headers(!self.config.studio.state.track_headers_open);
            }
            Control::ToggleInspector => {
                self.set_inspector(!self.config.studio.state.inspector_open);
            }
            Control::AgentPane => self.set_agent_pane(!self.config.studio.state.agent_open),
            Control::Cycle => self.toggle_cycle(),
            Control::Focus => {
                self.toolbar_focus = None;
                self.toggle_studio();
            }
            Control::Fullscreen => self.toggle_fullscreen(),
            Control::LaneView(v) => {
                self.config.studio.select_lane_view(v);
                self.refresh_lane_view();
            }
            _ => unreachable!(),
        }
        self.needs_redraw = true;
    }
    fn redraw(&mut self) -> Result<(), PlayerError> {
        self.sync_live_sample();
        self.redraw_pending = false;
        let mode = self
            .config
            .studio
            .sample_stage
            .open
            .then_some(self.config.studio.sample_stage.expanded);
        if self
            .studio_layout()
            .is_some_and(|layout| layout.sample_editor_mode != mode)
        {
            self.refresh_lane_view();
        }
        self.config.studio.update_sample_stage(self.config.media);
        let tier = self
            .studio_layout()
            .filter(|_| self.studio_open)
            .map_or(0, |layout| {
                layout.thumbnail_tier(
                    &self.config.studio,
                    self.window.as_ref().map_or(1., |w| w.scale_factor() as f32),
                )
            });
        if tier != self.thumbnail_tier {
            self.thumbnail_tier = tier;
            self.scheduler.request_thumbnail_tier(tier);
        }
        #[cfg(any(target_os = "macos", windows))]
        {
            let full = self.is_fullscreen();
            let layout = self
                .presenter
                .as_ref()
                .and_then(|p| p.studio_layout.as_ref());
            let s = &self.config.studio;
            if let Some(menu) = &mut self.native_menu {
                menu.sync_arrange(layout.filter(|_| self.studio_open), s, self.cycle_enabled);
                menu.sync_view(|c| match c {
                    Control::Focus => (!self.studio_open, true),
                    Control::Fullscreen => (full, true),
                    _ => unreachable!(),
                });
            }
        }
        let controls = ControlsState {
            playing: self.clock.is_playing(),
            hovered: self.cursor_inside.then_some(self.hovered).flatten(),
            portrait_pointer: self.cursor_inside.then(|| self.pointer()),
            toolbar_focus: self.toolbar_focus,
            frame: self.playhead(),
            duration_in_frames: self.config.duration_in_frames,
            fps: self.config.fps,
            fullscreen: self.is_fullscreen(),
            motion: self.motion.sample(Instant::now()),
        };

        if self.config.studio.marquee.is_none()
            && self.config.studio.cycle_drag.is_none()
            && self.config.studio.state.follow_playhead
            && self.studio_layout().is_some_and(|layout| !layout.portrait)
            && self
                .config
                .studio
                .state
                .viewport
                .page_to(controls.frame, controls.duration_in_frames)
        {
            self.refresh_lane_view();
        }
        let seconds = self.transport_seconds();
        let displayed_string = self
            .config
            .studio
            .displayed_string_index(self.hovered_string_index())
            .and_then(|i| self.config.studio.string_info(i, seconds));
        if let Some(presenter) = self.presenter.as_mut() {
            presenter.present(
                self.current.as_ref().map(|(_, tree)| tree),
                &controls,
                displayed_string.as_ref(),
                &self.config.studio,
                &self.config.studio.state.scroll,
            )?;

            let position = self.current.as_ref().map(|(position, _)| *position);
            if position.is_some() && position != self.presented {
                self.frames_shown += 1;
            }
            self.presented = position;
        }

        Ok(())
    }

    pub(crate) fn take_edit_surface(&mut self) -> Option<EditSurface> {
        let presenter = self.presenter.take()?;
        let motion = Motion::new(self.intent(), Timing::DEFAULT, Instant::now());
        Some(EditSurface {
            presenter,
            #[cfg(any(target_os = "macos", windows))]
            menu: self.native_menu.take(),
            agent: std::mem::take(&mut self.agent),
            frame: self.current.take(),
            thumbnails: std::mem::take(&mut self.config.studio.thumbnails),
            studio_open: self.studio_open,
            motion: std::mem::replace(&mut self.motion, motion),
        })
    }

    pub(crate) fn restore_edit_surface(
        &mut self,
        window: Rc<Window>,
        surface: EditSurface,
    ) -> crate::PlayerResult<()> {
        let mut presenter = surface.presenter;
        presenter.refresh_document(&self.config);
        self.presenter = Some(presenter);
        self.window = Some(window);
        #[cfg(any(target_os = "macos", windows))]
        {
            self.native_menu = surface.menu;
            self.config.studio.state.native_arrange_menus = self.native_menu.is_some();
            self.refresh_lane_view();
        }
        self.current = surface.frame;
        if self.config.studio.thumbnails.len() == surface.thumbnails.len() {
            self.config.studio.thumbnails = surface.thumbnails;
        }
        self.studio_open = surface.studio_open;
        self.motion = surface.motion;
        self.agent = surface.agent;
        self.resume_agent_view();
        self.needs_redraw = true;
        Ok(())
    }

    pub(crate) fn attach_window(&mut self, window: Rc<Window>) -> crate::PlayerResult<()> {
        window.set_title(self.config.title);
        #[cfg(any(target_os = "macos", windows))]
        if let Some(w) = &self.config.studio.workspace {
            self.native_menu = Some(native_menu::NativeMenu::install(
                &window,
                &w.lock().unwrap(),
            )?);
            self.config.studio.state.native_arrange_menus = true;
        }
        self.presenter = Some(Presenter::new(window.clone(), &self.config)?);
        self.window = Some(window);
        self.needs_redraw = true;
        Ok(())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: PlayerError) {
        self.error = Some(error);
        event_loop.exit();
    }
}

impl ApplicationHandler<PlayerEvent> for App<'_, '_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        if self.config.fit_portrait_to_screen
            && let Some(monitor) = event_loop
                .primary_monitor()
                .or_else(|| event_loop.available_monitors().next())
        {
            let screen = monitor.size().to_logical::<f64>(monitor.scale_factor());
            // Leave room for the window decorations and desktop controls.
            let height = f64::from(self.config.window_size.height)
                .min(screen.height - 72.)
                .max(1.);
            let width = height * f64::from(self.config.studio.video_aspect)
                + f64::from(crate::studio::PORTRAIT_SIDEBAR_WIDTH);
            self.config.window_size = LogicalSize::new(
                width.min(screen.width - 24.).max(1.).round() as u32,
                height.round() as u32,
            );
        }

        let attributes = Window::default_attributes()
            .with_title(self.config.title)
            .with_inner_size(self.config.window_size);

        let window = match event_loop.create_window(attributes) {
            Ok(window) => Rc::new(window),
            Err(err) => return self.fail(event_loop, err.into()),
        };

        if let Err(e) = self.attach_window(window) {
            self.fail(event_loop, e);
        }
    }
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: PlayerEvent) {
        match event {
            PlayerEvent::AgentWake => {}
            #[cfg(any(target_os = "macos", windows))]
            PlayerEvent::NativeMenu(id) => {
                #[cfg(target_os = "macos")]
                if id.0 == "project-quit" {
                    _event_loop.exit();
                    return;
                }
                #[cfg(target_os = "macos")]
                if matches!(
                    id.0.as_str(),
                    "edit-copy" | "edit-paste" | "edit-select-all"
                ) {
                    let copy = id.0 == "edit-copy";
                    let app = objc2_app_kit::NSApplication::sharedApplication(
                        objc2::MainThreadMarker::new().unwrap(),
                    );
                    let select_all = id.0 == "edit-select-all";
                    let selector = if select_all {
                        objc2::sel!(selectAll:)
                    } else if copy {
                        objc2::sel!(copy:)
                    } else {
                        objc2::sel!(paste:)
                    };
                    // Give the focused WebKit or native text responder its normal Edit action.
                    if !unsafe { app.sendAction_to_from(selector, None, None) }
                        && self.studio_open
                        && !self.media_focused
                        && self.config.studio.workspace.is_some()
                        && self.config.studio.metadata_input.is_none()
                        && self.config.studio.property_input.is_none()
                        && self.config.studio.gain_input.is_none()
                        && self.config.studio.grid_edit.is_none()
                    {
                        self.region_save_error = if select_all {
                            if !self.can_select_all_regions() {
                                return;
                            }
                            self.select_all_regions()
                        } else if copy {
                            self.copy_selected_regions()
                        } else {
                            self.paste_at_playhead()
                        }
                        .err();
                        self.needs_redraw = true;
                    }
                    return;
                }
                if let Some(cmd) = self
                    .native_menu
                    .as_mut()
                    .and_then(|m| m.take_folder_command(&id))
                {
                    let cmd = self.header_roll_command(cmd);
                    self.region_save_error = self.session_command(cmd).err();
                    self.needs_redraw = true;
                } else if let Some(cmd) =
                    self.native_menu.as_ref().and_then(|m| m.agent_command(&id))
                {
                    self.region_save_error = self.session_command(cmd).err();
                    self.needs_redraw = true;
                } else if let Some(c) = self.native_menu.as_mut().and_then(|m| m.view_action(&id)) {
                    self.toolbar_action(c);
                } else if let Some(action) = self
                    .native_menu
                    .as_mut()
                    .and_then(|m| m.arrange_action(&id))
                {
                    self.activate_native_arrange_action(action);
                } else if let Some(a) = self.native_menu.as_ref().and_then(|m| m.action(&id)) {
                    self.project_menu_action(a);
                }
            }
            PlayerEvent::Frame(g, frame) if g == self.generation => self.frame_ready(frame),
            PlayerEvent::Frame(..) => return,
            PlayerEvent::Session(g, session, command, reply) => {
                let res = if g != self.generation {
                    Err("Stale preview generation".into())
                } else if let Err(e) = self.check_project_request(session.as_deref(), &command) {
                    Err(e)
                } else {
                    if matches!(
                        command,
                        crate::session::SessionCommand::RollRegions { .. }
                            | crate::session::SessionCommand::RollTracks { .. }
                    ) {
                        match self.start_roll(command, Some(reply.clone())) {
                            Ok(()) => return,
                            Err(e) => Err(e),
                        }
                    } else {
                        self.session_command(command)
                    }
                };
                let _ = reply.send(res);
            }
        }
        self.tick();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        self.advance_section_launch();
        match event {
            WindowEvent::DroppedFile(path)
                if path.is_dir() && self.config.studio.workspace.is_some() =>
            {
                if let Err(e) =
                    self.project_command(crate::session::SessionCommand::RegisterLibrary { path })
                {
                    self.region_save_error = Some(e);
                }
            }
            WindowEvent::DroppedFile(path)
                if self.config.studio.workspace.is_some()
                    && crate::projects::document::supported(&path) =>
            {
                self.region_save_error = self
                    .project_command(crate::session::SessionCommand::ImportAudio {
                        path,
                        as_wav: false,
                    })
                    .err();
                self.needs_redraw = true;
            }
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.config.studio.property_input = None;
                self.config.studio.gain_input = None;
                if self.config.studio.marquee.is_some() {
                    self.set_drag(None);
                }
                if let Some(Err(err)) = self
                    .presenter
                    .as_mut()
                    .map(|p| p.resize(&self.config.studio))
                {
                    return self.fail(event_loop, err);
                }
                self.invalidate_view();
            }
            WindowEvent::RedrawRequested => {
                if let Err(err) = self.redraw() {
                    self.fail(event_loop, err);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => self.handle_key(event),
            WindowEvent::CursorMoved { position, .. } => self.on_pointer_moved(position),
            WindowEvent::MouseWheel { delta, .. }
                if self.studio_open
                    && self.cursor_inside
                    && self.config.studio.marquee.is_none() =>
            {
                let point = self.pointer();
                if let Some(ui) = self
                    .presenter
                    .as_ref()
                    .and_then(|p| p.studio_layout.as_ref())
                {
                    if ui.media_panel().is_some_and(|p| p.contains(point)) {
                        let delta = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y * 32.,
                            MouseScrollDelta::PixelDelta(d) => {
                                (d.y / self.window.as_ref().map_or(1., |w| w.scale_factor())) as f32
                            }
                        };
                        if let Some(host) = &self.config.studio.workspace
                            && let Some(b) = host.lock().unwrap().browser.as_mut()
                        {
                            let limit = ui.library_scroll_limit(b);
                            b.scroll = (b.scroll.min(limit) - delta).clamp(0., limit);
                            self.needs_redraw = true;
                            return;
                        }
                        let current = self
                            .config
                            .studio
                            .media_scroll
                            .min(ui.media_scroll_limit(&self.config.studio));
                        self.set_project_media_view(None, None, Some(current - delta));
                        return;
                    }
                    if ui.inspector().is_some_and(|p| p.contains(point)) {
                        let limit = ui.inspector_scroll_limit(&self.config.studio);
                        let distance = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y * 26.,
                            MouseScrollDelta::PixelDelta(d) => {
                                d.y as f32
                                    / self.window.as_ref().map_or(1., |w| w.scale_factor() as f32)
                            }
                        };
                        let studio = &mut self.config.studio;
                        studio.inspector_scroll =
                            (studio.inspector_scroll.min(limit) - distance).clamp(0., limit);
                        studio.timeline_revision += 1;
                        studio.gain_input = None;
                        studio.property_input = None;
                        self.needs_redraw = true;
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                        return;
                    }
                    if self.modifiers.alt_key()
                        && let Some(anchor) = ui.scroll_zoom_anchor(point)
                    {
                        if self.drag.is_none() {
                            // Four wheel notches or 160 logical trackpad pixels double the scale.
                            let (x, y) = scroll_zoom_delta(
                                delta,
                                self.window.as_ref().map_or(1., |w| w.scale_factor()),
                            );
                            use crate::studio::ViewportAction::*;
                            let (action, amount) = if x.abs() > y.abs() {
                                (
                                    if x > 0. {
                                        WiderRegions
                                    } else {
                                        NarrowerRegions
                                    },
                                    x,
                                )
                            } else {
                                (if y > 0. { TallerRows } else { ShorterRows }, y)
                            };
                            self.apply_viewport_action(
                                action,
                                ZoomInput::Scroll {
                                    anchor,
                                    magnitude: amount.abs().min(7.).exp2(),
                                },
                            );
                        }
                        return;
                    }
                    let (dx, dy, lines) = match delta {
                        MouseScrollDelta::LineDelta(x, y) => (x, y, true),
                        MouseScrollDelta::PixelDelta(p) => {
                            let scale = self.window.as_ref().map_or(1., |w| w.scale_factor());
                            ((p.x / scale) as f32, (p.y / scale) as f32, false)
                        }
                    };
                    let (scroll, viewport) = ui.scroll(&self.config.studio, point, dx, dy, lines);
                    self.config.studio.state.scroll = scroll;
                    if viewport != self.config.studio.state.viewport {
                        self.config.studio.state.viewport = viewport;
                        self.config.studio.state.follow_playhead = false;
                        self.refresh_lane_view();
                    }
                    self.hovered = self.control_under_cursor();
                    self.needs_redraw = true;
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::Focused(false) => {
                self.config.studio.sample_stage.lane_drag = None;
                self.library_drag = None;
                if self.config.studio.mixer_drag.take().is_some() {
                    self.publish_mixer();
                }
                self.toolbar_focus = None;
                self.config.studio.metadata_input = None;
                self.config.studio.grid_edit = None;
                self.config.studio.property_input = None;
                self.config.studio.gain_input = None;
                self.config.studio.preview_move(0.);
                self.modifiers = Default::default();
                self.set_drag(None);
                self.needs_redraw = true;
            }
            WindowEvent::CursorLeft { .. } => {
                self.config.studio.dice_hover = None;
                self.cursor_inside = false;
                if self.hovered.take().is_some() {
                    self.needs_redraw = true;
                }
                self.follow_motion();
            }
            #[cfg(any(target_os = "macos", windows))]
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if self.native_menu.is_some() && self.studio_open && self.drag.is_none() => {
                if let Some(Control::Region(row, col)) = self.control_under_cursor() {
                    let point = self.pointer();
                    self.config.studio.select_region(row, col, false);
                    (self.config.on_selection)(
                        &self.config.studio.arrangement,
                        &self.config.studio.selection,
                    );
                    self.needs_redraw = true;
                    self.show_arrange_popup(
                        crate::controls::ArrangeGroup::Region,
                        point.x,
                        point.y,
                    );
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => self.on_pointer_pressed(),
                ElementState::Released => self.on_pointer_released(),
            },
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // AppKit can terminate the process after this notification (e.g. Dock Quit)
        // without returning control to the Rust main function.
        if let Some(host) = &self.config.studio.workspace {
            let mut workspace = host.lock().unwrap();
            workspace.shutdown_analysis();
            workspace.close_roll_files();
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "macos")]
        if let Some(result) = self
            .tag_editor
            .as_ref()
            .and_then(required_tags::Editor::response)
        {
            let editor = self.tag_editor.take().unwrap();
            if let Some(text) = result
                && self
                    .config
                    .studio
                    .workspace
                    .as_ref()
                    .is_some_and(|w| w.lock().unwrap().session == editor.session)
            {
                let error = self.edit_metadata("roll-tags", &editor.track, &text).err();
                if let Some(message) = &error
                    && let Some(window) = &self.window
                {
                    self.tag_editor = required_tags::Editor::open(
                        window.clone(),
                        editor.track,
                        editor.session,
                        &text,
                        Some(message),
                    );
                }
                self.region_save_error = error;
            }
            self.needs_redraw = true;
        }
        self.present_library_request();
        #[cfg(any(target_os = "macos", windows))]
        if let Some(i) = self.config.studio.roll_menu.take() {
            self.show_track_header_popup(i);
        }
        #[cfg(any(target_os = "macos", windows))]
        if std::mem::take(&mut self.pool_popup_pending) {
            self.show_pool_popup();
        }
        self.tick();
        self.tick_agent();
        #[cfg(any(target_os = "macos", windows))]
        {
            self.tick_library_web(library_web::MediaPane::Libraries);
            self.tick_library_web(library_web::MediaPane::Chain);
            self.tick_library_web(library_web::MediaPane::Controls);
            self.tick_library_web(library_web::MediaPane::Toolbar);
            self.tick_lower_editor_tabs();
            self.tick_inspector_web();
        }

        let now = Instant::now();
        let next_motion_frame = if self.is_animating(now)
            || self.pending_roll.is_some()
            || self.config.studio.energy.job.busy()
            || self.config.studio.harmony.busy()
            || self.config.studio.report.busy()
            || self.config.studio.sample_stage.pending()
        {
            Some(now + MOTION_FRAME)
        } else {
            self.config
                .studio
                .media_playing
                .is_some()
                .then(|| now + Duration::from_millis(40))
        };
        let next_motion_frame = next_motion_frame.or_else(|| {
            self.agent
                .polling()
                .then(|| now + Duration::from_millis(40))
        });
        let next_motion_frame = next_motion_frame.or_else(|| {
            self.config
                .studio
                .workspace
                .as_ref()
                .filter(|w| {
                    let w = w.lock().unwrap();
                    w.library_work_pending() || w.auditioning.is_some()
                })
                .map(|_| now + Duration::from_millis(80))
        });
        event_loop.set_control_flow(match (self.clock.next_frame_at(), next_motion_frame) {
            (Some(next_frame), Some(motion)) => ControlFlow::WaitUntil(next_frame.min(motion)),
            (Some(next_frame), None) => ControlFlow::WaitUntil(next_frame),
            (None, Some(motion)) => ControlFlow::WaitUntil(motion),
            // Paused: sleep until input or a worker delivers the requested frame.
            (None, None) => ControlFlow::Wait,
        });
    }
}

/// Route string shortcuts through the header buttons without selecting the string.
fn string_press_control(
    control: Control,
    modifiers: winit::keyboard::ModifiersState,
    mac: bool,
) -> Control {
    use crate::controls::TrackButton;
    use winit::keyboard::ModifiersState as M;
    let Control::TrackString(i) = control else {
        return control;
    };
    let primary = if mac { M::SUPER } else { M::CONTROL };
    if modifiers == primary {
        Control::TrackButton(i, TrackButton::Solo)
    } else if modifiers == M::ALT {
        Control::TrackButton(i, TrackButton::Mute)
    } else if modifiers.intersects(primary | M::ALT) {
        Control::Bar
    } else {
        control
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "audio")]
    #[test]
    #[ignore = "requires an automated render, installed plug-in and an audio output"]
    fn audition_lane_selector() {
        use crate::projects::{
            MenuAction::{LaneMode, ProcessAction},
            Workspace, document,
        };
        use crate::session::SessionCommand;
        let temp = tempfile::tempdir().unwrap();
        let path = std::env::var("FFRAMES_PLUGIN_TEST_PROJECT").unwrap();
        let original = document::Loaded::open(std::path::Path::new(&path)).unwrap();
        let copy = document::save_as(&original, &temp.path().join("Copy")).unwrap();
        let asset = copy
            .doc
            .assets
            .iter()
            .find(|a| {
                a.processing.as_ref().is_some_and(|p| {
                    p["recipe"]["automation"]
                        .as_array()
                        .is_some_and(|points| points.len() > 1)
                })
            })
            .unwrap();
        let id = asset.id.clone();
        let baseline = std::fs::read(&copy.path).unwrap();
        let path = copy.path.clone();
        let mut workspace = Workspace::new(temp.path().join("prefs")).unwrap();
        workspace.open(copy).unwrap();
        workspace.reload = false;
        let shared = std::sync::Arc::new(std::sync::Mutex::new(workspace));
        let audio = crate::audio::AudioOutput::new().unwrap();
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.audition_output = Some(&audio);
        app.config.studio.workspace = Some(shared.clone());
        app.session_command(SessionCommand::SetAudioProcessingBrowser {
            open: true,
            input: Some(serde_json::json!({"asset":id}).to_string()),
            other: None,
        })
        .unwrap();
        app.project_menu_action(ProcessAction("plugin_saved", 0));
        let points = || {
            shared
                .lock()
                .unwrap()
                .browser
                .as_ref()
                .unwrap()
                .plugin_draft["automation"]
                .clone()
        };
        let mut expected = points();
        let lanes = app
            .session_command(SessionCommand::GetSessionState)
            .unwrap()["plugin_automation_lanes"]
            .clone();
        let index = lanes.as_array().unwrap().len() - 1;
        let key = lanes[index]["parameter"].as_str().unwrap();
        for point in expected
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .filter(|p| p["parameter"] == key)
        {
            point["interpolation"] = serde_json::json!("smooth");
        }
        app.project_menu_action(LaneMode(index, "smooth", false));
        assert_eq!(points(), expected);
        assert_eq!(
            app.session_command(SessionCommand::GetSessionState)
                .unwrap()["plugin_automation_lanes"][index]["mode"],
            "smooth"
        );
        app.project_menu_action(ProcessAction("plugin_render", 0));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !shared.lock().unwrap().processing.poll() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let job = shared.lock().unwrap().processing.info();
        assert_eq!(job["result"]["recipe"]["automation"], expected, "{job}");
        app.project_menu_action(ProcessAction("play", 0));
        assert!(audio.audition_active());
        app.project_menu_action(ProcessAction("stop", 0));
        assert_eq!(std::fs::read(path).unwrap(), baseline);
    }

    #[cfg(feature = "audio")]
    #[test]
    #[ignore = "requires installed plug-ins and a working audio output"]
    fn offline_plugins_from_sample_editor_controls() {
        use crate::projects::{MenuAction::ProcessAction, Workspace, document};
        let fixture = std::env::var("FFRAMES_PLUGIN_TEST_PROJECT").unwrap();
        let temp = tempfile::tempdir().unwrap();
        let original = document::Loaded::open(std::path::Path::new(&fixture)).unwrap();
        let copy = document::save_as(&original, &temp.path().join("Copy")).unwrap();
        let source = copy.doc.assets[0].id.clone();
        let baseline = std::fs::read(&copy.path).unwrap();
        let path = copy.path.clone();
        let mut workspace = Workspace::new(temp.path().join("prefs")).unwrap();
        workspace.open(copy).unwrap();
        // This fixture drives controls directly, without the project-open event loop.
        workspace.reload = false;
        workspace.select_editor().unwrap();
        let shared = std::sync::Arc::new(std::sync::Mutex::new(workspace));
        let audio = crate::audio::AudioOutput::new().unwrap();
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.audition_output = Some(&audio);
        app.config.studio.workspace = Some(shared.clone());
        for (name, is_synth) in [("AngleEQ.component", false), ("Absynth 6.component", true)] {
            shared
                .lock()
                .unwrap()
                .browser
                .as_mut()
                .unwrap()
                .processing_input = if is_synth {
                serde_json::Value::Null
            } else {
                serde_json::json!({"asset":source})
            };
            app.project_menu_action(ProcessAction("plugins", 0));
            app.edit_metadata("plugin_search", "", name).unwrap();
            let index = shared
                .lock()
                .unwrap()
                .browser
                .as_ref()
                .unwrap()
                .plugin_candidates
                .as_ref()
                .unwrap()
                .iter()
                .position(|p| p.ends_with(&format!("/{name}")))
                .unwrap();
            app.project_menu_action(ProcessAction("plugin_pick", index));
            if is_synth {
                for key in ["AngleEQ.component", "builtin/Reverb"] {
                    app.project_menu_action(ProcessAction("plugin_add_effect", 0));
                    app.edit_metadata("plugin_search", "", key).unwrap();
                    let index = shared
                        .lock()
                        .unwrap()
                        .browser
                        .as_ref()
                        .unwrap()
                        .plugin_candidates
                        .as_ref()
                        .unwrap()
                        .iter()
                        .position(|p| p.ends_with(key))
                        .unwrap();
                    app.project_menu_action(ProcessAction("plugin_pick", index));
                }
                app.edit_metadata("plugin_fx_param", "1/wet_level", "0.35")
                    .unwrap();
                app.project_menu_action(ProcessAction("plugin_note", 0));
                app.edit_metadata("plugin_note", "0", "72 0 1 96 1")
                    .unwrap();
            } else {
                app.edit_metadata("plugin_param", "high", "0.8").unwrap();
            }
            app.project_menu_action(ProcessAction("plugin_render", 0));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
            while !shared.lock().unwrap().processing.poll() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let job = shared.lock().unwrap().processing.info();
            assert_eq!(job["status"], "ready", "{job}");
            if is_synth {
                assert_eq!(
                    job["result"]["recipe"]["effects"][1]["parameters"]["wet_level"],
                    0.35
                );
                assert_eq!(job["result"]["effects"].as_array().unwrap().len(), 2);
                assert_eq!(job["result"]["recipe"]["notes"][0]["pitch"], 72);
            }
            app.project_menu_action(ProcessAction("play", 0));
            assert!(audio.audition_active());
            app.project_menu_action(ProcessAction("stop", 0));
            assert!(!audio.audition_active());
            if is_synth {
                let media =
                    crate::projects::agent_media::MediaDraft::new(shared.clone(), vec![]).unwrap();
                let before = {
                    let mut w = shared.lock().unwrap();
                    let b = w.browser.as_mut().unwrap();
                    b.scroll = 139.;
                    b.plugin_draft = serde_json::json!({"notes":[],"tail_seconds":2});
                    serde_json::to_value(b).unwrap()
                };
                let result = media
                    .render_plugin(
                        serde_json::from_value(serde_json::json!({
                            "from_job":job["id"],"tail_seconds":0.75
                        }))
                        .unwrap(),
                    )
                    .unwrap();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
                loop {
                    let mut w = shared.lock().unwrap();
                    w.finish_scans();
                    assert_eq!(
                        serde_json::to_value(w.browser.as_ref().unwrap()).unwrap(),
                        before
                    );
                    if !w.processing.busy() {
                        break;
                    }
                    assert!(std::time::Instant::now() < deadline);
                    drop(w);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                // The editor was displaying the older take while chat rendered the revision.
                app.project_menu_action(ProcessAction("play", 0));
                let old_id = job["id"].as_str().unwrap();
                assert_eq!(
                    shared.lock().unwrap().processing.status(old_id).unwrap()["last_audition_output"],
                    0
                );
                app.project_menu_action(ProcessAction("stop", 0));
                let id = result["id"].as_str().unwrap().to_owned();
                // Finish the inline text edit before explicitly switching previews.
                app.config.studio.metadata_input = None;
                app.session_command(crate::session::SessionCommand::ShowAudioProcessingResult {
                    id: id.clone(),
                })
                .unwrap();
                assert!(!audio.audition_active());
                app.project_menu_action(ProcessAction("play", 0));
                assert!(audio.audition_active());
                assert_eq!(
                    shared.lock().unwrap().processing.status(&id).unwrap()["last_audition_output"],
                    0
                );
                app.project_menu_action(ProcessAction("stop", 0));
            }
            assert_eq!(std::fs::read(&path).unwrap(), baseline);
        }
    }

    #[test]
    fn modified_string_click_uses_existing_track_button() {
        use crate::controls::TrackButton;
        use winit::keyboard::ModifiersState as M;
        let string = Control::TrackString(13);
        for (mac, primary) in [(true, M::SUPER), (false, M::CONTROL)] {
            assert_eq!(string_press_control(string, M::empty(), mac), string);
            assert_eq!(
                string_press_control(string, primary, mac),
                Control::TrackButton(13, TrackButton::Solo)
            );
            assert_eq!(
                string_press_control(string, M::ALT, mac),
                Control::TrackButton(13, TrackButton::Mute)
            );
            assert_eq!(
                string_press_control(string, primary | M::ALT, mac),
                Control::Bar
            );
            assert_eq!(
                string_press_control(Control::TrackHeader(2), primary, mac),
                Control::TrackHeader(2)
            );
        }
    }

    #[test]
    fn scroll_zoom_direction_distinguishes_precise_input_from_wheel_notches() {
        assert_eq!(
            scroll_zoom_delta(MouseScrollDelta::LineDelta(4., -4.), 2.),
            (1., -1.)
        );
        let pixels = MouseScrollDelta::PixelDelta(PhysicalPosition::new(-320., 160.));
        let expected = if cfg!(target_os = "macos") {
            (1., -0.5)
        } else {
            (-1., 0.5)
        };
        assert_eq!(scroll_zoom_delta(pixels, 2.), expected);
    }

    fn paused_app(scheduler: &Scheduler) -> App<'_, '_> {
        let timeline = fframes::ResolvedRenderingTimeline {
            audio_map: None,
            scenes: None,
            duration_in_frames: 100,
        };
        let time = fframes::TimeBase {
            fps: 30,
            sample_rate: 44100,
        };
        App::new(
            AppConfig {
                media: None,
                on_selection: &|_, _| {},
                save_regions: &|_| Ok(()),
                studio: Studio::new(time, &timeline, None, 0, 1.),
                title: "test",
                window_size: LogicalSize::new(640, 480),
                fit_portrait_to_screen: false,
                backend: PlayerBackend::Cpu,
                vsync: false,
                fps: time.fps,
                duration_in_frames: timeline.duration_in_frames,
                background: fframes::Color::BLACK,
                cycle_enabled: false,
                autoplay: false,
                start_frame: 0,
            },
            scheduler,
            #[cfg(feature = "audio")]
            None,
        )
    }

    #[test]
    fn cycle_is_addressable_when_disabled_and_wraps_only_during_playback() {
        use crate::session::SessionCommand::GetSessionState;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        assert!(app.session_command(GetSessionState).unwrap()["cycle"].is_null());
        app.mark_cycle(Some(1.0..2.0), 75);
        let cycle = app.session_command(GetSessionState).unwrap()["cycle"].clone();
        assert_eq!(
            cycle,
            serde_json::json!({"start_frame":30,"end_frame":60,
            "start_musical":null,"end_musical":null,"start_seconds":1.0,"end_seconds":2.0,"enabled":false})
        );
        app.toggle_cycle();
        app.toggle_play();
        assert_eq!(app.clock.position(), 75);
        assert!(!app.cycle_wrap_active);
        app.seek_to(20, true);
        assert_eq!(app.clock.position(), 20);
        for (position, frame) in [(59, 59), (60, 30), (61, 31), (90, 30)] {
            assert_eq!(scheduler.frame_of(position, true), frame);
        }
        app.seek_to(75, false);
        assert_eq!(app.playhead(), 75);
        assert_eq!(
            app.session_command(GetSessionState).unwrap()["cycle"]["enabled"],
            true
        );
        app.mark_cycle(None, 75);
        assert!(!app.cycle_enabled);
        app.toggle_cycle();
        assert!(app.cycle_enabled);
        assert_eq!(app.config.studio.cycle_range, Some(0.0..100. / 30.));
        app.mark_cycle(Some(0.7..1.2), 25);
        app.toggle_cycle();
        assert!(!app.cycle_enabled);
        assert_eq!(app.config.studio.cycle_range, Some(0.7..1.2));
        app.mark_cycle(None, 25);
        assert!(app.session_command(GetSessionState).unwrap()["cycle"].is_null());
    }

    #[test]
    fn session_musical_controls_use_saved_grid_and_preserve_exact_ranges() {
        use crate::session::SessionCommand::*;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.config.studio.editable_arrangement = true;
        assert!(
            app.session_command(SetRuler {
                ruler: "bars_beats".into()
            })
            .is_err()
        );
        app.session_command(SetGrid {
            extend: false,
            bpm: 120.,
            numerator: 3,
            denominator: 4,
        })
        .unwrap();
        app.session_command(SetRuler {
            ruler: "bars_beats".into(),
        })
        .unwrap();
        app.session_command(SetSnap {
            division: "1/16".into(),
        })
        .unwrap();
        let result = app
            .session_command(SetCycleBars { first: 2, last: 2 })
            .unwrap();
        assert_eq!(result["cycle"]["start_seconds"], 1.5);
        assert_eq!(result["cycle"]["end_seconds"], 3.);
        assert!(
            app.session_command(SetCycleRange {
                start: 2.,
                end: 1.,
                enabled: Some(true)
            })
            .is_err()
        );
        app.session_command(SetCycleRange {
            start: 0.01,
            end: 0.135,
            enabled: None,
        })
        .unwrap();
        let result = app
            .session_command(SetRuler {
                ruler: "time".into(),
            })
            .unwrap();
        assert_eq!(result["cycle"]["start_seconds"], 0.01);
        assert_eq!(result["snap"], "1/16");
    }

    #[test]
    fn grid_history_preserves_precision_and_skips_unchanged_or_invalid_edits() {
        use crate::session::SessionCommand::*;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.config.studio.editable_arrangement = true;
        app.session_command(SetGrid {
            extend: false,
            bpm: 119.875,
            numerator: 6,
            denominator: 8,
        })
        .unwrap();
        app.session_command(SetTempo { bpm: 137.25 }).unwrap();
        app.session_command(SetMeter {
            numerator: 7,
            denominator: 16,
        })
        .unwrap();
        app.session_command(SetTempo { bpm: 137.25 }).unwrap();
        assert!(app.session_command(SetTempo { bpm: 0. }).is_err());
        let values = |g: fframes::MusicalGrid| (g.bpm, g.numerator, g.denominator);
        for (cmd, expected) in [
            (Undo, Some((137.25, 6, 8))),
            (Undo, Some((119.875, 6, 8))),
            (Undo, None),
            (Redo, Some((119.875, 6, 8))),
            (Redo, Some((137.25, 6, 8))),
            (Redo, Some((137.25, 7, 16))),
        ] {
            app.session_command(cmd).unwrap();
            assert_eq!(app.config.studio.arrangement.music.map(values), expected);
        }
    }

    #[test]
    fn track_menu_deletes_empty_last_track_and_undo_restores_it() {
        use crate::projects::{Workspace, document};

        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::for_export(dir.path().join("prefs")).unwrap();
        let loaded = document::new_project(&dir.path().join("Song")).unwrap();
        let a = loaded
            .doc
            .translate(&loaded.doc.arrangement, false)
            .unwrap();
        let id = a.tracks[0].id.clone();
        w.open(loaded).unwrap();
        w.reload = false;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.config.studio.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(w)));
        app.config.studio.arrangement = a;
        app.config.studio.state.selected_track_id = Some(fframes::PreviewTrackId(id.clone()));
        app.project_menu_action(crate::projects::MenuAction::DeleteSelectedTracks);
        assert_eq!(app.region_save_error, None);
        let mut w = app
            .config
            .studio
            .workspace
            .as_ref()
            .unwrap()
            .lock()
            .unwrap();
        assert!(w.song().unwrap().doc.arrangement.tracks.is_empty());
        w.replay(false).unwrap();
        assert_eq!(w.song().unwrap().doc.arrangement.tracks[0].id, id);
        assert!(!w.history().0);
    }

    #[test]
    fn inspector_mixer_drag_has_one_commit_and_numeric_edit_roundtrips() {
        use crate::projects::{Workspace, document};
        use crate::session::SessionCommand::*;
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::for_export(dir.path().join("prefs")).unwrap();
        let loaded = document::new_project(&dir.path().join("Song")).unwrap();
        let a = loaded
            .doc
            .translate(&loaded.doc.arrangement, false)
            .unwrap();
        let id = a.tracks[0].id.clone();
        w.open(loaded).unwrap();
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.config.studio.workspace = Some(std::sync::Arc::new(std::sync::Mutex::new(w)));
        app.config.studio.arrangement = a;
        app.config.studio.state.selected_track_id = Some(fframes::PreviewTrackId(id.clone()));
        app.begin_mixer_edit("track_level");
        app.on_pointer_moved(PhysicalPosition::new(0., 24.));
        assert_eq!(app.config.studio.mixer_drag.as_ref().unwrap().value, -6.);
        assert_eq!(app.mixer_value("track_level", &id), Some(0.));
        app.on_pointer_released();
        assert_eq!(app.mixer_value("track_level", &id), Some(-6.));
        app.session_command(Undo).unwrap();
        assert_eq!(app.mixer_value("track_level", &id), Some(0.));
        assert_eq!(
            app.session_command(GetSessionState).unwrap()["can_undo"],
            false
        );
        app.session_command(Redo).unwrap();
        app.begin_mixer_edit("track_level");
        app.on_pointer_released();
        assert_eq!(
            app.config.studio.metadata_input.as_ref().unwrap().0,
            "track_level"
        );
        app.begin_mixer_edit("track_level");
        assert_eq!(app.mixer_value("track_level", &id), Some(0.));
    }

    #[test]
    fn header_sweep_releases_once_and_restores_mixed_states() {
        use crate::controls::TrackButton::*;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        for id in ["kick", "snare", "hat"] {
            app.config
                .studio
                .arrangement
                .tracks
                .push(fframes::SampleLane {
                    id: id.into(),
                    name: id.into(),
                    regions: vec![],
                    state: fframes::SampleTrackState {
                        muted: id == "snare",
                        ..Default::default()
                    },
                });
        }
        for button in [Mute, Solo, Lock] {
            let before = app.config.studio.arrangement.clone();
            app.config.studio.header_sweep = Some(crate::studio::HeaderSweep {
                button,
                enabled: true,
                ids: before.tracks.iter().map(|t| t.id.clone()).collect(),
                last_y: 0.,
            });
            app.on_pointer_released();
            let after = app.config.studio.arrangement.clone();
            assert!(after.tracks.iter().all(|t| match button {
                Mute => t.state.muted,
                Solo => t.state.solo,
                Lock => t.state.locked,
            }));
            app.apply_history(Direction::Undo);
            assert_eq!(
                serde_json::json!(app.config.studio.arrangement),
                serde_json::json!(before)
            );
            assert!(!app.config.studio.history.available(Direction::Undo));
        }
    }

    #[test]
    fn session_track_patch_is_atomic_and_idempotent() {
        use crate::session::TrackPatch;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let fail = std::cell::Cell::new(false);
        let save = |_: &fframes::SampleArrangement| {
            if fail.get() {
                Err("project changed".into())
            } else {
                Ok(())
            }
        };
        let mut app = paused_app(&scheduler);
        app.config.save_regions = &save;
        app.config
            .studio
            .arrangement
            .tracks
            .push(fframes::SampleLane {
                id: "kick".into(),
                name: "Kick".into(),
                regions: vec![],
                state: Default::default(),
            });
        let patch = TrackPatch {
            muted: Some(true),
            locked: Some(true),
            solo: None,
        };
        fail.set(true);
        assert_eq!(
            app.set_track_state("kick", patch),
            Err("project changed".into())
        );
        assert_eq!(
            app.config.studio.arrangement.tracks[0].state,
            Default::default()
        );
        assert!(!app.config.studio.history.available(Direction::Undo));
        fail.set(false);
        assert_eq!(app.set_track_state("kick", patch), Ok(true));
        assert_eq!(app.set_track_state("kick", patch), Ok(false));
        assert!(app.set_track_state("absent", patch).is_err());
        app.apply_history(Direction::Undo);
        assert_eq!(
            app.config.studio.arrangement.tracks[0].state,
            Default::default()
        );
        assert!(!app.config.studio.history.available(Direction::Undo));
    }

    #[test]
    fn history_survives_failed_saves_and_branches_only_on_committed_changes() {
        use fframes::{SampleLane, SampleRegion};
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let fail = std::cell::Cell::new(false);
        let save = |_: &fframes::SampleArrangement| {
            if fail.get() {
                Err("conflict".into())
            } else {
                Ok(())
            }
        };
        let mut app = paused_app(&scheduler);
        app.config.save_regions = &save;
        app.config.studio.arrangement.tracks.push(SampleLane {
            id: "kick".into(),
            name: "Kick".into(),
            state: Default::default(),
            regions: vec![SampleRegion {
                id: "a".into(),
                start: 0.25,
                duration: 0.1,
                sample: "kick.wav".into(),
                mix: Default::default(),
            }],
        });
        app.config.studio.selection.insert("a".into());
        let start = |app: &App<'_, '_>| app.config.studio.arrangement.tracks[0].regions[0].start;
        app.move_selected_regions(0.5, 0);
        fail.set(true);
        app.apply_history(Direction::Undo);
        assert_eq!(start(&app), 0.75);
        fail.set(false);
        app.apply_history(Direction::Undo);
        assert_eq!(start(&app), 0.25);
        fail.set(true);
        app.move_selected_regions(0.125, 0);
        fail.set(false);
        app.move_selected_regions(0., 0);
        app.config.studio.selection.clear();
        app.apply_history(Direction::Redo);
        assert_eq!(start(&app), 0.75);
        app.apply_history(Direction::Undo);
        app.config.studio.selection.insert("a".into());
        app.move_selected_regions(0.125, 0);
        app.apply_history(Direction::Redo);
        assert_eq!(start(&app), 0.375);
    }

    #[test]
    fn session_edits_song_sections_independently_of_picture_and_cycle() {
        use crate::session::SessionCommand::*;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        let studio = &mut app.config.studio;
        studio.video_scenes = vec![fframes::TimelineScene {
            index: 0,
            name: "Shot".into(),
            full_name: "Shot".into(),
            frames: 5..27,
        }];
        studio.index.scenes.clone_from(&studio.video_scenes);
        let picture = app
            .session_command(SetCycleSection {
                name: "Shot".into(),
            })
            .unwrap()["cycle"]
            .clone();
        let project:fframes::SampleArrangement=serde_json::from_value(serde_json::json!({"tracks":[],"sections":[{"id":"a","name":"Intro","start":0.},{"id":"b","name":"Beat","start":1.}]})).unwrap();
        app.config.studio.editable_arrangement = true;
        app.commit_arrangement(project, Vec::new());
        let change = || MoveSectionBoundary {
            id: "b".into(),
            seconds: 1.234,
        };
        let state = app.session_command(change()).unwrap();
        assert_eq!(state["cycle"], picture);
        assert_eq!(state["arrangement_sections"][0]["end_seconds"], 1.234);
        assert_eq!(
            app.session_command(Undo).unwrap()["arrangement_sections"][1]["start_seconds"],
            1.
        );
        assert_eq!(
            app.session_command(Redo).unwrap()["arrangement_sections"][1]["start_seconds"],
            1.234
        );
        app.session_command(SetCycleSection { name: "b".into() })
            .unwrap();
        assert_eq!(app.config.studio.cycle_range.as_ref().unwrap().start, 1.234);
        assert_eq!(
            app.session_command(SetCycleScene {
                name: "Shot".into()
            })
            .unwrap()["cycle"],
            picture
        );
        app.config.studio.metadata_input = Some(("section".into(), "b".into(), "Draft".into()));
        assert_eq!(
            app.session_command(GetInteraction).unwrap()["text"],
            "Draft"
        );
        assert!(
            app.session_command(change())
                .unwrap_err()
                .starts_with("busy")
        );
        assert_eq!(
            app.session_command(GetSessionState).unwrap()["arrangement_sections"][1]["name"],
            "Beat"
        );
    }

    #[test]
    fn queued_launch_uses_denominator_beats_across_short_cycles() {
        use crate::session::SessionCommand::*;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        let grid = fframes::MusicalGrid {
            bpm: 123.5,
            numerator: 6,
            denominator: 8,
        };
        app.config.studio.arrangement.music = Some(grid);
        app.config
            .studio
            .arrangement
            .sections
            .push(fframes::ArrangementSection {
                id: "b".into(),
                name: "B".into(),
                start: 1.013,
            });
        app.mark_cycle_at(Some(0.01..0.035), 0.012);
        app.toggle_cycle();
        app.toggle_play();
        for (quant, length) in [
            (crate::SectionLaunchQuantization::Bar, grid.bar()),
            (crate::SectionLaunchQuantization::Beat, grid.beat()),
        ] {
            app.set_launch_quantization(quant).unwrap();
            app.launch_section("b").unwrap();
            let pending = app.config.studio.pending_launch.as_ref().unwrap();
            assert!((pending.deadline - length).abs() < 0.001);
        }
        let boundary = app.config.studio.pending_launch.as_ref().unwrap().deadline;
        app.clock.set((boundary + 0.004) * 30., true);
        app.advance_section_launch();
        assert!((app.transport_seconds() - 1.017).abs() < 0.001);
        assert!(
            app.cycle_enabled
                && !app.cycle_wrap_active
                && app.config.studio.pending_launch.is_none()
        );
        app.launch_section("b").unwrap();
        app.session_command(Seek {
            seconds: None,
            bar: Some(2),
            beat: Some(2),
            section: None,
            cycle_start: false,
        })
        .unwrap();
        assert!(app.config.studio.pending_launch.is_none());
        assert!((app.transport_seconds() - grid.bar() - grid.beat()).abs() < 0.001);
        app.toggle_play();
        app.launch_section("b").unwrap();
        assert_eq!(app.transport_seconds(), 1.013);
        assert!(!app.clock.is_playing());
    }

    #[test]
    fn launch_replacement_pause_grid_change_and_song_end() {
        use crate::session::SessionCommand::*;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        let studio = &mut app.config.studio;
        studio.arrangement.music = Some(Default::default());
        studio.editable_arrangement = true;
        studio.arrangement.sections = vec![
            fframes::ArrangementSection {
                id: "a".into(),
                name: "A".into(),
                start: 0.,
            },
            fframes::ArrangementSection {
                id: "b".into(),
                name: "B".into(),
                start: 1.,
            },
        ];
        app.set_launch_quantization(crate::SectionLaunchQuantization::Bar)
            .unwrap();
        app.seek_seconds(0.2, true);
        app.launch_section("a").unwrap();
        app.launch_section("b").unwrap();
        assert_eq!(
            app.config
                .studio
                .pending_launch
                .as_ref()
                .unwrap()
                .section_id,
            "b"
        );
        app.toggle_play();
        assert!(app.config.studio.pending_launch.is_none());
        app.toggle_play();
        app.launch_section("a").unwrap();
        app.session_command(SetGrid {
            extend: false,
            bpm: 121.,
            numerator: 4,
            denominator: 4,
        })
        .unwrap();
        assert!(app.config.studio.pending_launch.is_none());
        app.seek_seconds(3.1, true);
        app.launch_section("a").unwrap();
        app.clock.set(101., true);
        app.tick();
        assert!(app.config.studio.pending_launch.is_none());
        assert!(!app.clock.is_playing());
        assert_eq!(app.transport_seconds(), 100. / 30.);
    }

    #[test]
    fn cycle_strip_click_toggles_only_inside_marks_and_drag_commits_on_release() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.mark_cycle_at(Some(1.0..2.0), 0.25);
        for playing in [false, true] {
            app.seek_seconds(0.25, playing);
            for (time, enabled) in [(2.5, false), (1.5, true), (1.5, false)] {
                app.config.studio.cycle_drag = Some(CycleDrag {
                    mode: CycleDragMode::Create,
                    anchor_seconds: time,
                    active: false,
                    pending: None,
                });
                app.on_pointer_released();
                assert_eq!(app.cycle_enabled, enabled);
                assert_eq!(app.clock.is_playing(), playing);
                assert!((app.transport_seconds() - 0.25).abs() < 0.05);
                assert_eq!(app.config.studio.cycle_range, Some(1.0..2.0));
            }
        }
        app.config.studio.cycle_drag = Some(CycleDrag {
            mode: CycleDragMode::Create,
            anchor_seconds: 1.,
            active: true,
            pending: Some(1.0..2.0),
        });
        app.on_pointer_released();
        assert!(app.cycle_enabled);
    }

    #[test]
    fn cycle_start_navigation_preserves_transport_and_play_starts_it() {
        use crate::session::SessionCommand::*;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        let locate = || Seek {
            seconds: None,
            bar: None,
            beat: None,
            section: None,
            cycle_start: true,
        };
        assert!(app.session_command(locate()).is_err());
        assert!(app.session_command(PlayFromCycleStart).is_err());
        for enabled in [false, true] {
            app.apply_cycle_range(0.125..2., Some(enabled));
            for playing in [false, true] {
                app.seek_seconds(0.75, playing);
                app.session_command(locate()).unwrap();
                assert_eq!(app.clock.is_playing(), playing);
                assert_eq!(app.clock.anchor_position, 0.125 * 30.);
                app.seek_seconds(0.75, playing);
                app.session_command(PlayFromCycleStart).unwrap();
                assert!(app.clock.is_playing());
                assert_eq!(app.clock.anchor_position, 0.125 * 30.);
                assert_eq!(app.cycle_enabled, enabled);
                assert_eq!(app.config.studio.cycle_range, Some(0.125..2.));
            }
        }
    }

    #[test]
    fn disabled_cycle_can_be_moved_and_resized_without_enabling() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.mark_cycle_at(Some(1.0..2.0), 0.);
        for (mode, range) in [
            (CycleDragMode::Move, 1.25..2.25),
            (CycleDragMode::In, 0.75..2.25),
            (CycleDragMode::Out, 0.75..2.5),
        ] {
            app.config.studio.cycle_drag = Some(CycleDrag {
                mode,
                anchor_seconds: 1.5,
                active: true,
                pending: Some(range.clone()),
            });
            app.on_pointer_released();
            assert_eq!(app.config.studio.cycle_range, Some(range));
            assert!(!app.cycle_enabled);
        }
    }

    #[test]
    fn paused_seek_and_cycle_mark_keep_subframe_time() {
        use crate::session::SessionCommand::*;
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.session_command(Seek {
            seconds: Some(1.01),
            bar: None,
            beat: None,
            section: None,
            cycle_start: false,
        })
        .unwrap();
        assert_eq!(app.clock.position(), 30);
        assert_eq!(app.transport_seconds(), 1.01);
        app.session_command(MarkIn).unwrap();
        assert_eq!(app.config.studio.cycle_range.as_ref().unwrap().start, 1.01);
        app.toggle_play();
        assert_eq!(app.clock.anchor_position, 1.01 * 30.);
    }

    #[test]
    fn manual_pan_disengages_follow_without_seeking() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.seek_to(32, false);
        app.config.studio.state.follow_playhead = true;
        app.apply_zoom(crate::studio::ViewportAction::PanEarlier);
        assert!(!app.config.studio.state.follow_playhead);
        assert_eq!(app.clock.position(), 32);
        assert!(!app.clock.is_playing());
    }

    #[test]
    fn resuming_keeps_prefetched_frames_unless_playback_restarts() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.seek_to(10, false);
        app.toggle_play();
        assert!(app.clock.is_playing());
        assert!(scheduler.is_current_seek(10, 2));

        app.seek_to(99, false);
        app.toggle_play();
        assert!(scheduler.is_current_seek(0, 4));
    }

    #[test]
    fn failed_scrub_continues_at_the_latest_pointer_position() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.seek_to(10, false);
        app.scrub_target = Some(20.);
        // A stale completion (even at the same position) and a failed lookahead
        // frame must not advance the pending scrub.
        for (position, epoch) in [(10, 1), (11, 2)] {
            app.frame_ready(FrameReady::Failed { position, epoch });
            assert_eq!(app.clock.position(), 10);
            assert_eq!(app.scrub_target, Some(20.));
        }
        app.frame_ready(FrameReady::Failed {
            position: 10,
            epoch: 2,
        });
        assert_eq!(app.clock.position(), 20);
        assert_eq!(app.scrub_target, Some(20.));
        app.frame_ready(FrameReady::Failed {
            position: 20,
            epoch: 3,
        });
        assert_eq!(app.scrub_target, None);
        assert!(scheduler.is_current_seek(20, 3));
    }

    #[test]
    fn a_pending_scrub_preserves_fractional_frame_position() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.seek_position(18.25, false);
        app.scrub_target = Some(18.75);
        app.finish_scrub(18);
        assert_eq!(app.clock.exact_position(), 18.75);
        assert_eq!(app.scrub_target, None);
    }

    #[test]
    fn a_timeline_drag_turns_lookahead_off_until_the_button_is_released() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.set_drag(Some(Control::Scene(0)));
        assert!(!scheduler.is_scrubbing());
        app.set_drag(Some(Control::Timeline));
        assert!(scheduler.is_scrubbing());
        app.on_pointer_released();
        assert!(!scheduler.is_scrubbing());
        assert_eq!(app.drag, None);
    }
}
