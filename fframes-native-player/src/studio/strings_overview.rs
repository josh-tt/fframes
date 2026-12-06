//! Track activity for each eight-bar span, drawn into the existing timeline cache.
use super::*;
use crate::presenter::{StringHits, draw_track_strings};

impl StudioLayout {
    /// Paint over just the current snapshot. The cached strip (including its static hit
    /// targets) is untouched, so crossing a boundary or pausing restores it immediately.
    pub(super) fn draw_live_strings(
        &mut self,
        ui: &Ink<'_>,
        model: &Studio,
        seconds: f64,
        playing: bool,
    ) {
        self.live_overview_tile = None;
        let tracks = &model.arrangement.tracks;
        if !playing
            || !self.overview_visible
            || model.state.overview_style != crate::session::OverviewStyle::Strings
            || tracks.is_empty()
            || model.state.string_levels.len() != tracks.len()
        {
            return;
        }
        let pos = self.seconds_position(seconds, model);
        let (origin, length) = self.time_bounds();
        let Some(tile) = self
            .overview_strings
            .get_mut()
            .iter()
            .map(|(rect, _)| *rect)
            .find(|r| {
                let (a, b) = if self.portrait {
                    (r.top, r.bottom)
                } else {
                    (r.left, r.right)
                };
                (a..b).contains(&pos) && a < origin + length && b > origin
            })
        else {
            return;
        };
        let strip = if self.portrait {
            self.portrait_columns().0
        } else {
            let t = self.tracks();
            Rect::from_ltrb(t.left, tile.top, t.right, tile.bottom)
        };
        ui.canvas.save();
        ui.canvas.clip_rect(strip, None, false);
        draw_track_strings(
            ui.canvas,
            tile,
            &model.state.string_levels,
            tracks.iter().map(|t| (t.state.muted, t.state.solo)),
            model.active_track_index(),
            &mut self.live_overview_hits,
            1.,
            seconds as f32,
        );
        let seam = if self.portrait {
            Rect::from_xywh(tile.left, tile.top, tile.width(), 1.)
        } else {
            Rect::from_xywh(tile.left, tile.top, 1., tile.height())
        };
        ui.fill(seam, LINE);
        ui.canvas.restore();
        self.live_overview_tile = Some(tile);
    }

    pub(super) fn draw_strings_overview(&self, ui: &Ink<'_>, model: &Studio, strip: Rect) {
        let mut hits = self.overview_strings.borrow_mut();
        hits.clear();
        ui.fill(strip, CANVAS);
        let Some(grid) = model.arrangement.music else {
            ui.clipped_text(
                "Strings requires a musical grid",
                strip,
                strip.center_y(),
                11.,
                QUIET,
                false,
            );
            return;
        };
        let step = grid.bar() * 8.;
        let duration = model.duration_seconds();
        let tracks = &model.arrangement.tracks;
        if step <= 0. || duration <= 0. || tracks.is_empty() {
            return;
        }
        let first = (duration * f64::from(self.zoom.start) / step).floor() as usize;
        let end = ((duration * f64::from((self.zoom.start + self.zoom.span).min(1.))) / step).ceil()
            as usize;
        if end <= first {
            return;
        }
        // At extreme overview scales several spans can occupy one physical column.
        let stride = (end - first).div_ceil(
            (if self.portrait {
                strip.height()
            } else {
                strip.width()
            })
            .ceil()
            .max(1.) as usize,
        );
        let mut levels = vec![vec![0f32; tracks.len()]; (end - first).div_ceil(stride)];
        let any_solo = tracks.iter().any(|t| t.state.solo);
        for (i, t) in tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.state.audible(any_solo))
        {
            for r in t.regions.iter().filter(|r| !r.mix.muted && r.duration > 0.) {
                let a = ((r.start / step + 1e-9).floor() as usize).max(first);
                let b = (((r.start + r.duration) / step - 1e-9).ceil() as usize).min(end);
                if a >= b {
                    continue;
                }
                let level = 10f32.powf((t.state.gain_db + r.mix.gain_db) / 20.).min(1.);
                for group in &mut levels[(a - first) / stride..=(b - 1 - first) / stride] {
                    group[i] = group[i].max(level);
                }
            }
        }
        ui.canvas.save();
        ui.canvas.clip_rect(strip, None, false);
        for (n, level) in levels.iter().enumerate() {
            let start = (first + n * stride) as f64 * step;
            let a = self.seconds_position(start, model);
            let b = self.seconds_position((start + stride as f64 * step).min(duration), model);
            let tile = if self.portrait {
                Rect::from_ltrb(strip.left, a, strip.right, b)
            } else {
                Rect::from_ltrb(a, strip.top, b, strip.bottom)
            };
            let mut geometry = StringHits::default();
            draw_track_strings(
                ui.canvas,
                tile,
                level,
                tracks.iter().map(|t| (t.state.muted, t.state.solo)),
                model.active_track_index(),
                &mut geometry,
                1.,
                start as f32,
            );
            let seam = if self.portrait {
                Rect::from_xywh(tile.left, a, tile.width(), 1.)
            } else {
                Rect::from_xywh(a, tile.top, 1., tile.height())
            };
            ui.fill(seam, LINE);
            hits.push((tile, geometry));
        }
        ui.canvas.restore();
    }
}
