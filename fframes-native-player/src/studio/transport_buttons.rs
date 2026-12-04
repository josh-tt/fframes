//! Small native buttons use the Rhea sm/icon-sm metrics. Lucide geometry is vendored alongside its license.
use super::*;
use fframes_skia_renderer::skia_safe::{PaintCap, PaintJoin, PaintStyle};
use std::cell::LazyCell;
pub(crate) const IDLE_FILL: Color = SURFACE;
thread_local! {
    static ICONS: LazyCell<[Path;7]> = LazyCell::new(|| [
        include_str!("lucide/folder.path"),include_str!("lucide/panel-right.path"),
        include_str!("lucide/message-square.path"),include_str!("lucide/repeat-2.path"),
        include_str!("lucide/expand.path"),include_str!("lucide/maximize.path"),include_str!("lucide/minimize.path"),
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
        Control::ToggleInspector => 1,
        Control::AgentPane => 2,
        Control::Cycle => 3,
        Control::Focus => 4,
        Control::Fullscreen if on => 6,
        Control::Fullscreen => 5,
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
    ICONS.with(|icons| canvas.draw_path(&icons[index], &p));
    canvas.restore();
}
pub(crate) fn label(c: Control) -> Option<&'static str> {
    Some(match c {
        Control::ProjectMedia => "Media",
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

// Default horizontal Tabs trigger: text-sm, px-1.5 and a transparent border.
// Measure each static label once so rendering and hit testing use identical bounds.
pub(super) const VIEW_LABEL_SIZE: f32 = 14.;
const VIEW_MODES: [TimelineViewMode; 4] = [
    TimelineViewMode::Regions,
    TimelineViewMode::Tracks,
    TimelineViewMode::Stems,
    TimelineViewMode::PackedLanes,
];
pub(super) fn view_width(mode: TimelineViewMode) -> f32 {
    thread_local! {
        static WIDTHS: [f32;4] = {
            let font = Controls::new().font(true, 1.).with_size(VIEW_LABEL_SIZE).unwrap();
            VIEW_MODES.map(|m| font.measure_str(label(Control::LaneView(m)).unwrap(), None).0.ceil() + 14.)
        };
    }
    WIDTHS.with(|w| w[VIEW_MODES.iter().position(|v| *v == mode).unwrap()])
}
