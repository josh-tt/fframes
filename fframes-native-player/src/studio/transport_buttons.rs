//! Small native buttons use the Rhea sm/icon-sm metrics. Lucide geometry is vendored alongside its license.
use super::*;
use fframes_skia_renderer::skia_safe::{PaintCap, PaintJoin, PaintStyle};
use std::cell::LazyCell;
pub(crate) const IDLE_FILL: Color = SURFACE;
thread_local! {
    static ICONS: LazyCell<[Path;11]> = LazyCell::new(|| [
        include_str!("lucide/folder.path"),include_str!("lucide/panel-right.path"),
        include_str!("lucide/message-square.path"),include_str!("lucide/repeat-2.path"),
        include_str!("lucide/expand.path"),include_str!("lucide/maximize.path"),include_str!("lucide/minimize.path"),
        include_str!("lucide/layout-panel-top.path"),include_str!("lucide/rows-3.path"),include_str!("lucide/chart-no-axes-gantt.path"),include_str!("lucide/audio-lines.path"),
    ].map(|d|Path::from_svg(d).expect("valid Lucide geometry")));
}
pub(crate) fn icon(
    canvas: &Canvas,
    c: Control,
    r: Rect,
    on: bool,
    disabled: bool,
    state: &ControlsState,
    opacity: f32,
) {
    let hover = state.motion.hover(c);
    let bg = if on {
        Color::from_rgb(41, 41, 41)
    } else {
        crate::controls::mix(IDLE_FILL, LINE, hover)
    };
    let paint = |color| Ink::paint(crate::controls::fade(color, opacity));
    canvas.save();
    crate::controls::press_into(canvas, r, state.motion.press(c));
    canvas.draw_round_rect(r, 8., 8., &paint(bg));
    let mut border = paint(Color::from_argb(38, 255, 255, 255));
    border.set_style(PaintStyle::Stroke).set_stroke_width(1.);
    canvas.draw_rrect(
        RRect::new_rect_xy(r.with_inset((0.5, 0.5)), 7.5, 7.5),
        &border,
    );
    let color = if disabled {
        QUIET.with_a(120)
    } else if on {
        TEXT
    } else {
        Color::from_rgb(200, 200, 200)
    };
    glyph(canvas, c, on, r, 14., crate::controls::fade(color, opacity));
    canvas.restore();
}
pub(crate) fn glyph(canvas: &Canvas, c: Control, on: bool, r: Rect, size: f32, color: Color) {
    let index = match c {
        Control::ProjectMedia => 0,
        Control::ToggleTrackHeaders | Control::ToggleInspector => 1,
        Control::AgentPane => 2,
        Control::Cycle => 3,
        Control::Focus => 4,
        Control::Fullscreen if on => 6,
        Control::Fullscreen => 5,
        Control::LaneView(mode) => match mode {
            TimelineViewMode::Regions => 7,
            TimelineViewMode::Tracks => 8,
            TimelineViewMode::PackedLanes => 9,
            TimelineViewMode::Stems => 10,
        },
        _ => return,
    };
    canvas.save();
    let mut p = Ink::paint(color);
    p.set_style(PaintStyle::Stroke)
        .set_stroke_width(2.)
        .set_stroke_cap(PaintCap::Round)
        .set_stroke_join(PaintJoin::Round);
    canvas.translate((r.center_x() - size / 2., r.center_y() - size / 2.));
    canvas.scale((size / 24., size / 24.));
    if c == Control::ToggleTrackHeaders {
        canvas.translate((24., 0.));
        canvas.scale((-1., 1.));
    }
    ICONS.with(|icons| canvas.draw_path(&icons[index], &p));
    canvas.restore();
}
pub(crate) fn label(c: Control) -> Option<&'static str> {
    Some(match c {
        Control::ProjectMedia => "Media",
        Control::ToggleTrackHeaders => "Track Headers",
        Control::ToggleInspector => "Inspector",
        Control::AgentPane => "Agent",
        Control::Cycle => "Cycle",
        Control::Focus => "Expand preview",
        Control::Fullscreen => "Full screen",
        Control::LaneView(TimelineViewMode::Regions) => "Regions",
        Control::LaneView(TimelineViewMode::Tracks) => "Tracks",
        Control::LaneView(TimelineViewMode::PackedLanes) => "Lanes",
        Control::LaneView(TimelineViewMode::Stems) => "Stems",
        _ => return None,
    })
}

pub(super) const VIEW_TAB_WIDTH: f32 = 28.;
