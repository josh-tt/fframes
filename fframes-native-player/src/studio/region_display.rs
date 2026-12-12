//! Read-only representation of the region mix, before track and master controls.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct RegionDisplay {
    gain: f32,
    pan: f32,
    attack: f32,
    release: f32,
    curve: fframes::FadeCurve,
}

#[derive(Clone, Copy)]
pub(super) struct RegionPalette {
    pub(super) fill: Color,
    outline: Color,
    waveform: Color,
}

impl RegionPalette {
    pub(super) fn for_view(view: TimelineViewMode, selected: bool) -> Option<Self> {
        match view {
            TimelineViewMode::Tracks => Some(Self {
                fill: Color::from_rgb(48, 53, 60),
                outline: Color::from_rgb(94, 103, 115),
                waveform: Color::from_rgb(171, 184, 198),
            }),
            TimelineViewMode::Regions if selected => Some(Self {
                fill: Color::from_rgb(87, 49, 28),
                outline: ORANGE,
                waveform: Color::from_rgb(255, 161, 88),
            }),
            TimelineViewMode::Regions => Some(Self {
                fill: Color::from_rgb(39, 61, 48),
                outline: Color::from_rgb(91, 140, 110),
                waveform: Color::from_rgb(133, 203, 155),
            }),
            _ => None,
        }
    }

    pub(super) fn draw_outline(self, ui: &Ink<'_>, r: Rect) {
        if r.is_empty() {
            return;
        }
        let width = r.width().min(r.height()).min(1.);
        let mut paint = Ink::paint(self.outline);
        paint
            .set_style(fframes_skia_renderer::skia_safe::PaintStyle::Stroke)
            .set_stroke_width(width)
            .set_anti_alias(true);
        let inner = r.with_inset((width / 2., width / 2.));
        ui.canvas.draw_round_rect(inner, 3.5, 3.5, &paint);
    }
}

// One surface per lane, including silence. Only the waveform uses clip bounds.
pub(super) fn draw_track(
    ui: &Ink<'_>,
    lane: Rect,
    portrait: bool,
    clips: &[Clip],
    bounds: impl Fn(&Clip) -> Range<f32>,
    normalized: bool,
) {
    let palette = RegionPalette::for_view(TimelineViewMode::Tracks, false).unwrap();
    let c = ui.canvas;
    ui.round(lane, palette.fill, 4.);
    c.save();
    c.clip_rrect(RRect::new_rect_xy(lane, 4., 4.), None, true);
    let (start, end, height) = if portrait {
        c.translate((lane.right, 0.));
        c.rotate(90., None);
        (lane.top, lane.bottom, lane.width())
    } else {
        c.translate((0., lane.top));
        (lane.left, lane.right, lane.height())
    };
    for clip in clips {
        let x = bounds(clip);
        if x.end <= start || x.start >= end || x.is_empty() {
            continue;
        }
        let mix = clip
            .region
            .as_ref()
            .map_or_else(RegionDisplay::default, |r| r.mix);
        mix.draw_waveform(
            ui,
            Rect::from_ltrb(x.start, 0., x.end, height),
            clip,
            normalized,
            palette,
        );
    }
    c.restore();
    palette.draw_outline(ui, lane);
}

impl RegionDisplay {
    pub(super) fn new(m: &fframes::TrackMix, duration: f64) -> Self {
        Self {
            gain: m.gain_db,
            pan: m.pan,
            attack: m.fade_in / duration as f32,
            release: m.fade_out / duration as f32,
            curve: m.fade_curve,
        }
    }
    // Use a dB scale for the guide so quiet regions remain legible. The waveform
    // itself keeps the audio engine's linear amplitude scale.
    fn guide_y(self, r: Rect, t: f32) -> f32 {
        let height = ((self.gain + 96.) / 120.).clamp(0., 1.);
        r.bottom - 1. - (r.height() - 3.) * height * self.amplitude(t)
    }
    fn amplitude(self, t: f32) -> f32 {
        let a = if self.attack > 0. {
            self.curve.gain(t / self.attack)
        } else {
            1.
        };
        let b = if self.release > 0. {
            self.curve.gain((1. - t) / self.release)
        } else {
            1.
        };
        a * b
    }
    pub(super) fn shaped(self, wave: Option<&Waveform>) -> Option<Path> {
        if self.attack <= 0. && self.release <= 0. {
            return None;
        }
        let peaks = &wave?.relative_peaks;
        let mut path = PathBuilder::new();
        path.move_to((0., 0.));
        for (i, &peak) in peaks.iter().enumerate() {
            let t = (i as f32 + 0.5) / peaks.len() as f32;
            path.line_to((t, -peak * self.amplitude(t)));
        }
        path.line_to((1., 0.)).close();
        Some(path.detach())
    }
    fn draw_waveform(
        self,
        ui: &Ink<'_>,
        r: Rect,
        clip: &Clip,
        normalized: bool,
        palette: RegionPalette,
    ) {
        let c = ui.canvas;
        if let Some(w) = &clip.waveform {
            let level = 10f32.powf(self.gain / 20.) * if normalized { 1. } else { w.peak };
            c.save();
            c.translate((r.left, r.bottom - 1.));
            c.scale((r.width(), (r.height() - 3.) * level));
            let shape = clip
                .region
                .as_ref()
                .and_then(|v| v.faded_shape.as_ref())
                .unwrap_or(&w.shape);
            c.draw_path(shape, &Ink::paint(palette.waveform));
            c.restore();
        }
    }

    // Coordinates run left to right in playback time, also for portrait's rotated canvas.
    pub(super) fn draw(
        self,
        ui: &Ink<'_>,
        r: Rect,
        clip: &Clip,
        normalized: bool,
        palette: RegionPalette,
    ) {
        if r.width() <= 0. || r.height() < 3. {
            return;
        }
        let c = ui.canvas;
        c.save();
        c.clip_rrect(RRect::new_rect_xy(r, 3., 3.), None, true);
        self.draw_waveform(ui, r, clip, normalized, palette);
        // Trace just the fades. Subdivide each interval separately so short fades
        // keep their exact endpoints even on a long region.
        let mut cuts = [0., self.attack.min(1.), (1. - self.release).max(0.), 1.];
        cuts.sort_by(f32::total_cmp);
        let mut path = PathBuilder::new();
        let mut visible = false;
        for pair in cuts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if b <= a || (a >= self.attack && b <= 1. - self.release) || (b - a) * r.width() < 0.6 {
                continue;
            }
            visible = true;
            let steps = (((b - a) * r.width() / 2.).ceil() as usize).clamp(1, 48);
            for i in 0..=steps {
                let t = a + (b - a) * i as f32 / steps as f32;
                let p = (r.left + r.width() * t, self.guide_y(r, t));
                if i == 0 {
                    path.move_to(p);
                } else {
                    path.line_to(p);
                }
            }
        }
        if visible {
            let mut paint = Ink::paint(Color::from_argb(200, 245, 250, 247));
            paint
                .set_style(fframes_skia_renderer::skia_safe::PaintStyle::Stroke)
                .set_stroke_width(1.);
            c.draw_path(&path.detach(), &paint);
        }
        c.restore();
    }
    pub(super) fn readout(self, ui: &Ink<'_>, full: Rect, r: Rect, portrait: bool) {
        if r.height() < 31. || r.width() < 55. {
            return;
        }
        let gain = format!("{:.1} dB", self.gain);
        let pan = match (self.pan * 100.).round() as i32 {
            0 => "C".into(),
            v if v < 0 => format!("L{}", -v),
            v => format!("R{v}"),
        };
        let font = ui.medium.with_size(10.).unwrap();
        let (left, right) = (
            font.measure_str(&gain, None).0,
            font.measure_str(&pan, None).0,
        );
        if r.width() < left + right + 18. {
            return;
        }
        // Only the sustain portion is added on hover/selection. Its endpoints
        // belong to the full clip, even when the viewport cuts through a fade.
        if self.attack + self.release < 1. {
            let c = ui.canvas;
            c.save();
            c.clip_rect(r, None, false);
            c.clip_rrect(RRect::new_rect_xy(full, 3., 3.), None, true);
            let axis = if portrait {
                c.translate((full.right, full.top));
                c.rotate(90., None);
                Rect::from_wh(full.height(), full.width())
            } else {
                full
            };
            let y = self.guide_y(axis, self.attack);
            let mut paint = Ink::paint(Color::from_argb(185, 245, 250, 247));
            paint.set_stroke_width(1.);
            c.draw_line(
                (axis.left + axis.width() * self.attack, y),
                (axis.right - axis.width() * self.release, y),
                &paint,
            );
            c.restore();
        }
        let y = r.bottom - 4.;
        for (label, x, width) in [
            (&gain, r.left + 5., left),
            (&pan, r.right - 5. - right, right),
        ] {
            ui.round(
                Rect::from_xywh(x - 2., y - 10., width + 4., 12.),
                Color::from_argb(158, 20, 25, 23),
                2.,
            );
            ui.text(label, x, y, 10., TEXT, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracks_keep_a_neutral_palette_for_the_regions_selection() {
        use TimelineViewMode::{Regions, Tracks};

        let colors = |view, selected| {
            let p = RegionPalette::for_view(view, selected).unwrap();
            (p.fill, p.outline, p.waveform)
        };
        assert_eq!(colors(Tracks, true), colors(Tracks, false));
        assert_ne!(colors(Tracks, false), colors(Regions, false));
        assert_eq!(colors(Regions, true).1, ORANGE);
        assert!(RegionPalette::for_view(TimelineViewMode::PackedLanes, false).is_none());
    }

    #[test]
    fn tracks_have_one_outline_across_clips_and_silence() {
        let controls = Controls::new();
        let clips = [10..30, 60..85].map(|frames| Clip {
            frames,
            region: None,
            waveform: None,
            name: "Clip".into(),
        });
        for portrait in [false, true] {
            let (w, h) = if portrait { (24, 100) } else { (100, 24) };
            let info = ImageInfo::new_n32_premul((w, h), None);
            let mut s = surfaces::raster(&info, None, None).unwrap();
            s.canvas().clear(Color::TRANSPARENT);
            draw_track(
                &Ink::new(s.canvas(), &controls),
                Rect::from_wh(w as f32, h as f32),
                portrait,
                &clips,
                |c| c.frames.start as f32..c.frames.end as f32,
                false,
            );
            let mut buf = vec![0u8; (w * h * 4) as usize];
            assert!(s.read_pixels(&info, &mut buf, w as usize * 4, (0, 0)));
            let pixel = |t: usize| {
                let (x, y) = if portrait { (12, t) } else { (t, 12) };
                let i = (y * w as usize + x) * 4;
                &buf[i..i + 4]
            };
            assert_eq!(pixel(45)[3], 255);
            assert_ne!(pixel(0), pixel(45));
            assert_ne!(pixel(99), pixel(45));
            assert!((2..98).all(|t| pixel(t) == pixel(45)));
        }
    }

    #[test]
    fn readouts_fit_in_both_bottom_corners_or_stay_hidden() {
        let controls = Controls::new();
        let info = ImageInfo::new_n32_premul((160, 60), None);
        let pixels = |width, height| {
            let mut s = surfaces::raster(&info, None, None).unwrap();
            s.canvas().clear(Color::TRANSPARENT);
            RegionDisplay {
                gain: -12.5,
                pan: 0.25,
                ..Default::default()
            }
            .readout(
                &Ink::new(s.canvas(), &controls),
                Rect::from_wh(width, height),
                Rect::from_wh(width, height),
                false,
            );
            let mut buf = vec![0u8; 160 * 60 * 4];
            assert!(s.read_pixels(&info, &mut buf, 160 * 4, (0, 0)));
            buf
        };
        for (w, h) in [(35., 50.), (150., 20.)] {
            assert!(pixels(w, h).iter().all(|p| *p == 0));
        }
        let image = pixels(150., 50.);
        let painted = |x: usize, y: usize| image[(160 * y + x) * 4 + 3] > 0;
        for xs in [0..55, 110..150] {
            assert!((35..50).any(|y| xs.clone().any(|x| painted(x, y))));
        }
        // The thin gain guide crosses the space between the two labels.
        let ink_rows: Vec<_> = (0..35).filter(|y| painted(75, *y)).collect();
        assert!((1..=2).contains(&ink_rows.len()));
    }
    #[test]
    fn gain_guide_has_headroom_and_meets_both_fades() {
        let r = Rect::from_wh(200., 60.);
        let d = RegionDisplay {
            gain: -21.,
            attack: 0.25,
            release: 0.125,
            ..Default::default()
        };
        assert_eq!(d.guide_y(r, 0.25), d.guide_y(r, 0.5));
        assert_eq!(d.guide_y(r, 0.5), d.guide_y(r, 0.875));
        assert!(d.guide_y(r, 0.125) > d.guide_y(r, 0.25));
        let unity = RegionDisplay { gain: 0., ..d }.guide_y(r, 0.5);
        assert!(unity < d.guide_y(r, 0.5));
        assert!(RegionDisplay { gain: 6., ..d }.guide_y(r, 0.5) < unity);
    }
    #[test]
    fn fades_follow_audio_curve_in_placement_time() {
        for curve in [
            fframes::FadeCurve::Linear,
            fframes::FadeCurve::EqualPower,
            fframes::FadeCurve::SCurve,
            fframes::FadeCurve::Exponential,
        ] {
            let m = fframes::TrackMix {
                fade_in: 1.,
                fade_out: 2.,
                fade_curve: curve,
                ..Default::default()
            };
            let d = RegionDisplay::new(&m, 4.);
            assert_eq!(d.amplitude(0.0625), curve.gain(0.25));
            assert_eq!(d.amplitude(0.875), curve.gain(0.25));
            assert_eq!(d.amplitude(0.5), 1.);
            let d = RegionDisplay::new(&m, 1.);
            assert_eq!(d.amplitude(0.5), curve.gain(0.5) * curve.gain(0.25));
        }
    }
}
