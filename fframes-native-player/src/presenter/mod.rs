//! Draws the frames into the window. The GPU backends render into the images the window
//! shows (a `CAMetalLayer` drawable or a Vulkan swapchain image) and the CPU backend into
//! the pixel buffer of the window, so no frame is read back from the GPU.

mod cpu;
#[cfg(feature = "metal")]
mod metal;
#[cfg(feature = "vulkan")]
mod vulkan;

use std::rc::Rc;

use fframes::usvgr;
use fframes_skia_renderer::render::RenderCache;
use fframes_skia_renderer::skia_safe::{Canvas, Color, Rect};
use winit::window::Window;

use crate::controls::{Control, Controls, ControlsLayout, ControlsState, mix};
use crate::error::PlayerResult;
use crate::options::PlayerBackend;
use crate::studio::{Studio, StudioLayout, StudioScroll};

/// The images of the window that Skia draws into.
trait WindowTarget {
    fn is_gpu(&self) -> bool;

    /// An empty cache for the canvas of this target. A target on a GPU that the backend
    /// shares with wgpu samples the wgpu layers of the frames in place.
    fn render_cache(&self) -> RenderCache {
        RenderCache::new()
    }

    /// The window has a new size in physical pixels, neither is zero.
    fn resize(&mut self, width: u32, height: u32) -> PlayerResult<()>;

    /// Draws the next image of the window with `draw` and shows it. The GPU backends
    /// return before the GPU is done: Skia copies video frame pixels into its staging
    /// memory during the flush, so the tree can be dropped once this returns.
    fn present(&mut self, draw: &mut dyn FnMut(&Canvas)) -> PlayerResult<()>;
}

// Fields drop in declaration order: the cached Skia objects before the target that owns
// the context and the device.
pub(crate) struct Presenter {
    pub studio_layout: Option<StudioLayout>,
    string_hits: StringHits,
    mix_shader: Option<fframes_skia_renderer::skia_safe::RuntimeEffect>,
    render_cache: RenderCache,
    target: Box<dyn WindowTarget>,
    window: Rc<Window>,
    background: Color,
    controls: Controls,
    layout: ControlsLayout,
    /// The longest time label, sizes the time slots of the control bar.
    duration_label: String,
    audio_rows: usize,
    video_aspect: f32,
}

impl Presenter {
    pub(crate) fn new(
        window: Rc<Window>,
        config: &crate::app::AppConfig<'_, '_>,
    ) -> PlayerResult<Self> {
        let target = create_target(&window, config.backend, config.vsync)?;
        let duration_label = crate::controls::format_time(config.duration_in_frames, config.fps);
        let background = config.background;
        let model = &config.studio;
        let controls = Controls::new();
        let size = window.inner_size();
        let layout = ControlsLayout::new(
            &controls,
            &duration_label,
            size.width as f32,
            size.height as f32,
            window.scale_factor() as f32,
        );

        let mut presenter = Self {
            string_hits: Default::default(),
            mix_shader: None,
            render_cache: target.render_cache(),
            target,
            window,
            background: Color::from_argb(background.a, background.r, background.g, background.b),
            controls,
            layout,
            duration_label,
            studio_layout: None,
            audio_rows: model.audio_rows(),
            video_aspect: model.video_aspect,
        };

        presenter.resize(model)?;
        Ok(presenter)
    }

    /// Keep the drawable and its last picture while updating document geometry.
    pub(crate) fn refresh_document(&mut self, config: &crate::app::AppConfig<'_, '_>) {
        self.render_cache = self.target.render_cache();
        self.string_hits = Default::default();
        self.duration_label = crate::controls::format_time(config.duration_in_frames, config.fps);
        let bg = config.background;
        self.background = Color::from_argb(bg.a, bg.r, bg.g, bg.b);
        self.video_aspect = config.studio.video_aspect;
        let size = self.window.inner_size();
        self.layout = ControlsLayout::new(
            &self.controls,
            &self.duration_label,
            size.width as f32,
            size.height as f32,
            self.window.scale_factor() as f32,
        );
        self.refresh_studio_layout(&config.studio);
    }

    pub(crate) fn is_gpu(&self) -> bool {
        self.target.is_gpu()
    }

    /// Where the control bar is for the current window size, in physical pixels.
    pub(crate) fn controls_layout(&self) -> &ControlsLayout {
        &self.layout
    }

    pub(crate) fn refresh_studio_layout(&mut self, model: &crate::studio::Studio) {
        let rows = model.audio_rows();
        self.audio_rows = rows;
        let size = self.window.inner_size();
        let logical = size.to_logical::<f32>(self.window.scale_factor());
        self.studio_layout = StudioLayout::new(
            logical.width,
            logical.height,
            self.audio_rows,
            self.video_aspect,
        );
        if let Some(layout) = &mut self.studio_layout {
            layout.apply_view_state(&model.state, logical.height, rows);
            layout.apply_sample_editor_layout(model);
        }
    }

    /// Resizes the window images to the current window size.
    pub(crate) fn resize(&mut self, model: &crate::studio::Studio) -> PlayerResult<()> {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            // Minimized, keep the old images around until the window is visible again.
            return Ok(());
        }

        self.target.resize(size.width, size.height)?;
        self.refresh_studio_layout(model);
        self.layout = ControlsLayout::new(
            &self.controls,
            &self.duration_label,
            size.width as f32,
            size.height as f32,
            self.window.scale_factor() as f32,
        );

        Ok(())
    }

    /// Draws the current frame and the chrome around it before presenting the window.
    /// `controls.motion.studio` places the view between focus (0) and studio (1): the
    /// video grows or shrinks into place while the panel slides off its edge.
    pub(crate) fn present(
        &mut self,
        frame: Option<&usvgr::Tree>,
        controls: &ControlsState,
        displayed_string: Option<&crate::studio::StringInfo>,
        model: &Studio,
        scroll: &StudioScroll,
    ) -> PlayerResult<()> {
        use fframes_skia_renderer::skia_safe::{Data, Paint, RuntimeEffect};
        if model.state.mix_visualizer && !model.state.string_style && self.mix_shader.is_none() {
            self.mix_shader = Some(
                RuntimeEffect::make_for_shader(include_str!("mix_visualizer.sksl"), None)
                    .map_err(crate::PlayerError::Window)?,
            );
        }
        let pixel_scale = self.window.scale_factor() as f32;
        let Self {
            string_hits,
            mix_shader,
            render_cache,
            target,
            background,
            controls: bar,
            layout,
            studio_layout,
            ..
        } = self;

        target.present(&mut |canvas| {
            string_hits.lines.clear();
            let studio = controls.motion.studio;
            let view = studio_layout.as_ref();
            canvas.clear(mix(Color::BLACK, STUDIO_MATTE, studio));
            let size = canvas.base_layer_size();
            let window = Rect::from_iwh(size.width, size.height);
            let sample_editor =
                studio > 0. && view.is_some_and(|layout| layout.sample_editor_expanded);
            let strings = model.state.mix_visualizer && model.state.string_style;
            let picture = preview_rect(
                frame.map(usvgr::Tree::size),
                window,
                view,
                model.workspace.is_some(),
                strings,
                studio,
                pixel_scale,
            );
            if !sample_editor && let (Some(tree), Some(picture)) = (frame, picture) {
                if strings {
                    draw_track_strings(
                        canvas,
                        picture,
                        &model.state.string_levels,
                        model
                            .arrangement
                            .tracks
                            .iter()
                            .map(|t| (t.state.muted, t.state.solo)),
                        model.active_track_index(),
                        string_hits,
                        pixel_scale,
                        controls.frame as f32 / controls.fps.max(1) as f32,
                    );
                    if let Some(info) = displayed_string {
                        draw_string_labels(canvas, picture, bar, info, pixel_scale);
                    }
                } else if model.state.mix_visualizer
                    && let Some(effect) = mix_shader.as_ref()
                {
                    let [a, b, c] = model.state.mix_levels;
                    let values = [
                        a,
                        b,
                        c,
                        0.,
                        controls.frame as f32 / controls.fps.max(1) as f32,
                    ];
                    let mut uniforms = [0; 20];
                    for (bytes, value) in uniforms.chunks_exact_mut(4).zip(values) {
                        bytes.copy_from_slice(&value.to_ne_bytes());
                    }
                    if let Some(shader) = effect.make_shader(Data::new_copy(&uniforms), &[], None) {
                        canvas.save();
                        canvas.clip_rect(picture, None, false);
                        canvas.translate((picture.center_x(), picture.center_y()));
                        let scale = picture.height().min(picture.width()) * 0.5;
                        canvas.scale((scale, scale));
                        let mut paint = Paint::default();
                        paint.set_shader(shader);
                        canvas.draw_paint(&paint);
                        canvas.restore();
                    }
                } else {
                    draw_video(canvas, tree, picture, *background, render_cache);
                }
            }
            if !sample_editor && let Some((progress, playing)) = controls.motion.flash {
                let center = picture.unwrap_or(window).center();
                bar.flash(canvas, center, pixel_scale, progress, playing);
            }

            if let Some(ui) = studio_layout.as_mut() {
                canvas.save();
                canvas.scale((pixel_scale, pixel_scale));
                if studio > 0. {
                    let (dx, dy) = ui.closed_offset();
                    canvas.save();
                    canvas.translate((dx * (1. - studio), dy * (1. - studio)));
                    ui.draw(canvas, bar, controls, model, scroll);
                    canvas.restore();
                }
                ui.draw_restore(
                    canvas,
                    bar,
                    controls.motion.hover(Control::Focus),
                    controls.motion.dock * (1. - studio),
                );
                canvas.restore();
            }
            bar.draw(canvas, layout, controls);
        })
    }
}

const STUDIO_MATTE: Color = Color::from_rgb(14, 14, 14);

/// Physical preview bounds. Strings use the whole stage so moving the Arrange
/// divider changes their length without shifting tracks or their hit targets.
fn preview_rect(
    video: Option<fframes::usvgr::Size>,
    window: Rect,
    view: Option<&StudioLayout>,
    has_tabs: bool,
    strings: bool,
    studio: f32,
    pixel_scale: f32,
) -> Option<Rect> {
    let video = video?;
    let fit = |viewport: Rect, top: bool| {
        let scale = (viewport.width() / video.width()).min(viewport.height() / video.height());
        let width = video.width() * scale;
        let height = video.height() * scale;
        let x = viewport.center_x() - width / 2.;
        let y = if top {
            viewport.top
        } else {
            viewport.center_y() - height / 2.
        };
        Rect::from_xywh(x, y, width, height)
    };
    let focus = fit(window, false);
    let Some(ui) = view else {
        return Some(focus);
    };
    let stage = if has_tabs {
        ui.stage_content()
    } else {
        ui.stage
    };
    let viewport = Rect::from_ltrb(
        stage.left * pixel_scale,
        stage.top * pixel_scale,
        stage.right * pixel_scale,
        stage.bottom * pixel_scale,
    );
    let staged = if strings {
        viewport
    } else {
        fit(viewport, ui.portrait)
    };
    let lerp = |a: f32, b: f32| a + (b - a) * studio;
    Some(Rect::from_ltrb(
        lerp(focus.left, staged.left),
        lerp(focus.top, staged.top),
        lerp(focus.right, staged.right),
        lerp(focus.bottom, staged.bottom),
    ))
}

fn draw_video(
    canvas: &Canvas,
    tree: &usvgr::Tree,
    picture: Rect,
    background: Color,
    cache: &mut RenderCache,
) {
    let video = tree.size();
    let scale = picture.width() / video.width();
    canvas.save();
    canvas.translate((picture.left, picture.top));
    canvas.scale((scale, scale));
    canvas.clip_rect(
        Rect::from_wh(video.width(), video.height()),
        None,
        Some(true),
    );
    canvas.draw_color(background, None);
    fframes_skia_renderer::render::render_tree(tree, canvas, cache);
    canvas.restore();
}

fn create_target(
    window: &Rc<Window>,
    backend: PlayerBackend,
    vsync: bool,
) -> PlayerResult<Box<dyn WindowTarget>> {
    match backend {
        PlayerBackend::Auto => {
            #[cfg(feature = "metal")]
            match metal::MetalTarget::new(window, vsync) {
                Ok(target) => return Ok(Box::new(target)),
                Err(err) => eprintln!("fframes player: metal is not available ({err})"),
            }

            #[cfg(feature = "vulkan")]
            match create_target(window, PlayerBackend::Vulkan, vsync) {
                Ok(target) => return Ok(target),
                Err(err) => eprintln!("fframes player: vulkan is not available ({err})"),
            }

            eprintln!("fframes player: falling back to the Skia CPU renderer");
            create_target(window, PlayerBackend::Cpu, vsync)
        }
        #[cfg(feature = "metal")]
        PlayerBackend::Metal => Ok(Box::new(metal::MetalTarget::new(window, vsync)?)),
        #[cfg(feature = "vulkan")]
        PlayerBackend::Vulkan => Ok(Box::new(vulkan::VulkanTarget::new(window.clone(), vsync)?)),
        PlayerBackend::Cpu => Ok(Box::new(cpu::CpuTarget::new(window.clone())?)),
    }
}

#[cfg(test)]
mod visualizer_tests {
    use fframes_skia_renderer::skia_safe::{Data, RuntimeEffect};
    #[test]
    fn shader_accepts_the_playback_uniforms() {
        let shader =
            RuntimeEffect::make_for_shader(include_str!("mix_visualizer.sksl"), None).unwrap();
        assert!(
            shader
                .make_shader(Data::new_copy(&[0u8; 20]), &[], None)
                .is_some()
        );
    }
}

const STRING_MARGIN: f32 = 0.12;

/// One fixed-end string per arrangement track in header order, left to right.
pub(crate) fn draw_track_strings(
    canvas: &Canvas,
    area: Rect,
    levels: &[f32],
    flags: impl IntoIterator<Item = (bool, bool)>,
    selected: Option<usize>,
    hits: &mut StringHits,
    pixel_scale: f32,
    seconds: f32,
) {
    use fframes_skia_renderer::skia_safe::{Paint, PathBuilder, paint::Style};
    canvas.save();
    canvas.clip_rect(area, None, false);
    hits.lines.clear();
    let mut ink = Paint::default();
    ink.set_color(Color::from_rgb(5, 9, 12));
    canvas.draw_rect(area, &ink);
    let n = levels.len().max(1) as f32;
    let pitch = area.width() * 0.92 / n;
    let top = area.top + area.height() * STRING_MARGIN;
    let margin = area.height() * STRING_MARGIN;
    let length = area.height() - 2. * margin;
    hits.top = top;
    hits.length = length;
    let footer_center = area.bottom - margin * 0.5;
    let marker_step = (9. * pixel_scale).min(margin * 0.32);
    hits.dot_y = footer_center - marker_step;
    hits.reach = (pitch * 0.5).min(pixel_scale * 10.).max(pixel_scale * 3.);
    ink.set_anti_alias(true);
    ink.set_style(Style::Stroke);
    for (i, &peak) in levels.iter().enumerate() {
        let v = peak.clamp(0., 1.).sqrt();
        let x = area.left + area.width() * 0.04 + (i as f32 + 0.5) * pitch;
        let t = i as f32 / (n - 1.).max(1.);
        // Use the same teal and amber endpoints as the Rings shader.
        let rgb = [(23., 252.), (191., 107.), (179., 48.)].map(|(a, b)| (a + (b - a) * t) as u8);
        ink.set_color(Color::from_argb(
            (85. + 170. * v) as u8,
            rgb[0],
            rgb[1],
            rgb[2],
        ));
        let width = (area.height() * 0.003).clamp(1., 4.) * (1. + v * 0.8);
        ink.set_stroke_width(width);
        hits.lines.push([x; 33]);
        if v < 0.005 {
            canvas.draw_line((x, top), (x, top + length), &ink);
            continue;
        }
        let phase = seconds * (17. + (i % 7) as f32) + i as f32;
        let amp = (pitch * 1.4).min(length * 0.12) * v;
        let mut path = PathBuilder::new();
        path.move_to((x, top));
        for j in 1..=32 {
            let u = j as f32 / 32.;
            let a = u * std::f32::consts::PI;
            let dx = amp * (a.sin() * phase.sin() + 0.38 * (2. * a).sin() * (phase * 1.53).sin());
            hits.lines[i][j] = x + dx;
            path.line_to((x + dx, top + length * u));
        }
        let path = path.detach();
        let core = ink.color();
        for (scale, alpha) in [(8., 12.), (5., 21.), (2.5, 43.)] {
            ink.set_color(Color::from_argb((alpha * v) as u8, rgb[0], rgb[1], rgb[2]));
            ink.set_stroke_width(width * scale);
            canvas.draw_path(&path, &ink);
        }
        ink.set_color(core);
        ink.set_stroke_width(width);
        canvas.draw_path(&path, &ink);
    }
    // Separate rows keep simultaneous mute and solo readable even on a dense song.
    ink.set_style(Style::Fill);
    let radius = (pitch * 0.39)
        .min(3.6 * pixel_scale)
        .min(area.height() * 0.018);
    let mute_y = footer_center;
    let solo_y = footer_center + marker_step;
    hits.marker_bottom = solo_y + radius;
    for (line, (muted, solo)) in hits.lines.iter().zip(flags) {
        let x = line[0];
        if muted {
            ink.set_color(Color::from_rgb(248, 91, 94));
            canvas.draw_rect(
                Rect::from_ltrb(x - radius, mute_y - radius, x + radius, mute_y + radius),
                &ink,
            );
        }
        if solo {
            ink.set_color(Color::from_rgb(255, 207, 76));
            let mut triangle = PathBuilder::new();
            triangle.move_to((x, solo_y - radius));
            triangle.line_to((x + radius, solo_y + radius));
            triangle.line_to((x - radius, solo_y + radius));
            triangle.close();
            canvas.draw_path(&triangle.detach(), &ink);
        }
    }
    if let Some(i) = selected.and_then(|i| hits.lines.get(i)) {
        ink.set_style(Style::Fill);
        ink.set_color(Color::from_rgb(248, 244, 225));
        canvas.draw_circle(
            (i[0], hits.dot_y),
            (pitch * 0.32)
                .clamp(1.5 * pixel_scale, 3.3 * pixel_scale)
                .min(marker_step * 0.42),
            &ink,
        );
    }
    canvas.restore();
}

fn draw_string_labels(
    canvas: &Canvas,
    area: Rect,
    controls: &Controls,
    info: &crate::studio::StringInfo,
    scale: f32,
) {
    use fframes_skia_renderer::skia_safe::Paint;
    let pad = area.width() * 0.04;
    let size = (12. * scale).min(area.height() * 0.08);
    let mut font = controls.font(false, scale);
    font.set_size(size);
    let mut ink = Paint::default();
    ink.set_anti_alias(true);
    ink.set_color(Color::from_rgb(231, 230, 224));
    let y = area.top + (area.height() * STRING_MARGIN + size * 0.65) * 0.5;
    let left = area.left + pad;
    let right = area.right - pad;
    let name = format!("A{}  {}", info.track_number, info.track_name);
    let region = info.display_sample_name.unwrap_or("");
    let region = if info.region_count > 1 {
        format!("{region}  +{}", info.region_count - 1)
    } else {
        region.to_owned()
    };
    let rw = font.measure_str(&region, None).0;
    let split = if region.is_empty() {
        right
    } else {
        (right - rw - size).clamp(left + (right - left) * 0.35, right)
    };
    canvas.save();
    canvas.clip_rect(
        Rect::from_ltrb(
            left,
            area.top,
            split,
            area.top + area.height() * STRING_MARGIN,
        ),
        None,
        false,
    );
    canvas.draw_str(name, (left, y), &font, &ink);
    canvas.restore();
    if !region.is_empty() {
        canvas.save();
        canvas.clip_rect(
            Rect::from_ltrb(
                split + size * 0.5,
                area.top,
                right,
                area.top + area.height() * STRING_MARGIN,
            ),
            None,
            false,
        );
        canvas.draw_str(region, (right - rw, y), &font, &ink);
        canvas.restore();
    }
}

/// Geometry of the presented frame in device pixels, including vibrating strings.
#[derive(Default)]
pub(crate) struct StringHits {
    lines: Vec<[f32; 33]>,
    top: f32,
    length: f32,
    dot_y: f32,
    marker_bottom: f32,
    reach: f32,
}
impl StringHits {
    pub(crate) fn nearest(&self, x: f32, y: f32) -> Option<usize> {
        if self.length <= 0. || y < self.top - self.reach || y > self.marker_bottom + self.reach {
            return None;
        }
        let u = ((y - self.top) / self.length).clamp(0., 1.) * 32.;
        let j = (u as usize).min(31);
        self.lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let center = line[j] + (line[j + 1] - line[j]) * (u - j as f32);
                (i, (x - center).abs())
            })
            .filter(|(_, d)| *d <= self.reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}
impl Presenter {
    pub(crate) fn string_at(&self, x: f32, y: f32) -> Option<usize> {
        self.string_hits.nearest(x, y)
    }
}

#[cfg(test)]
mod string_selection_tests {
    use super::*;
    use fframes_skia_renderer::skia_safe::surfaces;
    #[test]
    fn strings_keep_the_workspace_width_when_arrange_moves_up() {
        let mut ui = StudioLayout::new(1400., 900., 6, 16. / 9.).unwrap();
        ui.stage.left = 210.;
        ui.stage.right = 1120.;
        let video = usvgr::Size::from_wh(1920., 1080.).unwrap();
        let window = Rect::from_wh(2800., 1800.);
        for height in [360., 120.] {
            ui.stage.bottom = height;
            let rect = |strings| {
                preview_rect(Some(video), window, Some(&ui), true, strings, 1., 2.).unwrap()
            };
            let area = rect(true);
            assert_eq!(
                area,
                Rect::from_ltrb(420., ui.stage_content().top * 2., 2240., height * 2.)
            );
            assert!(rect(false).width() < area.width());
        }
    }

    #[test]
    fn dot_and_hit_targets_follow_the_rendered_picture() {
        let mut surface = surfaces::raster_n32_premul((640, 320)).unwrap();
        let area = Rect::from_xywh(80., 16., 480., 280.);
        let mut hits = StringHits::default();
        for selected in [1, 0] {
            hits.lines.clear();
            draw_track_strings(
                surface.canvas(),
                area,
                &[0., 0.9, 0.],
                [(true, true), (true, false), (false, true)],
                Some(selected),
                &mut hits,
                1.,
                0.8,
            );
            let pixels = surface.peek_pixels().unwrap();
            for (i, line) in hits.lines.iter().enumerate() {
                let x = line[0];
                let y = hits.dot_y;
                assert_eq!(hits.nearest(x, y), Some(i));
                let footer_center = area.bottom - (hits.top - area.top) * 0.5;
                assert!(
                    ((hits.top - area.top) - (area.bottom - hits.top - hits.length)).abs() < 0.001
                );
                for (marker_y, expected, color) in [
                    (footer_center, i != 2, Color::from_rgb(248, 91, 94)),
                    (
                        2. * footer_center - hits.dot_y,
                        i != 1,
                        Color::from_rgb(255, 207, 76),
                    ),
                ] {
                    assert_eq!(
                        pixels.get_color((x as i32, marker_y as i32)) == color,
                        expected
                    );
                    assert_eq!(hits.nearest(x, marker_y), Some(i));
                }
                assert_eq!(
                    pixels.get_color((x as i32, y as i32)) == Color::from_rgb(248, 244, 225),
                    i == selected
                );
                assert_eq!(
                    hits.nearest(line[16], hits.top + hits.length * 0.5),
                    Some(i)
                );
            }
            assert_eq!(hits.nearest(area.left, 0.), None);
        }
    }
}
