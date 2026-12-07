use bitflags::bitflags;
use thiserror::Error;

use crate::{AnyWindowHandle, Bounds, Pixels, Point};

/// Options for a parent-anchored popup window such as a menu, dropdown, context menu or tooltip.
///
/// A popup is placed relative to an anchor rectangle on its parent window rather than at an
/// absolute screen position. The platform resolves the final position, so this works both on
/// systems where the compositor owns window placement (Wayland) and on platforms with absolute
/// coordinates.
///
/// The popup's size comes from [`WindowOptions::window_bounds`](crate::WindowOptions), whose
/// origin is ignored. All coordinates are in logical pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PopupOptions {
    /// The window the popup is anchored to.
    pub parent: AnyWindowHandle,

    /// The rectangle the popup is positioned relative to, in the parent window's coordinate
    /// space (the same space element bounds are in). For example, a dropdown menu uses the
    /// bounds of the button that opened it.
    pub anchor_rect: Bounds<Pixels>,

    /// Which point of [`Self::anchor_rect`] the popup is anchored to.
    pub anchor: PopupAnchor,

    /// The direction in which the popup extends away from the anchor point. A dropdown that
    /// drops below its button anchors to [`PopupAnchor::BottomLeft`] with a gravity of
    /// [`PopupGravity::BottomRight`] so it grows down and to the right.
    pub gravity: PopupGravity,

    /// How the platform may adjust the popup if the requested placement would put it off-screen.
    pub constraint_adjustment: PopupConstraintAdjustment,

    /// An additional offset applied to the popup after anchoring.
    pub offset: Point<Pixels>,

    /// Whether the popup should take an explicit input grab.
    ///
    /// Grabbing popups behave like menus: they take keyboard focus and are dismissed when the
    /// user clicks outside of them or presses a dismissing key. Use it for menus and comboboxes,
    /// not for tooltips or other passive popups.
    ///
    /// A grab must be requested while the triggering input is still active, in practice the
    /// press of the mouse button that opens the popup. Open grabbing popups from a mouse-down
    /// handler rather than a click handler, otherwise the grab is refused.
    ///
    /// Automatic dismissal only covers input aimed at other applications. A click elsewhere in
    /// your own application still reaches it as usual, so closing the popup in that case is up
    /// to you. Nested grabbing popups must be closed in the reverse order they were opened.
    pub grab: bool,
}

/// The point of the anchor rectangle that a popup is anchored to.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PopupAnchor {
    /// Anchor to the center of the anchor rectangle.
    #[default]
    Center,
    /// Anchor to the center of the top edge.
    Top,
    /// Anchor to the center of the bottom edge.
    Bottom,
    /// Anchor to the center of the left edge.
    Left,
    /// Anchor to the center of the right edge.
    Right,
    /// Anchor to the top-left corner.
    TopLeft,
    /// Anchor to the bottom-left corner.
    BottomLeft,
    /// Anchor to the top-right corner.
    TopRight,
    /// Anchor to the bottom-right corner.
    BottomRight,
}

/// The direction in which a popup extends away from its anchor point.
///
/// For instance, a gravity of [`PopupGravity::BottomRight`] places the popup below and to the
/// right of the anchor point.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PopupGravity {
    /// The popup is centered over the anchor point.
    #[default]
    Center,
    /// The popup extends upwards from the anchor point.
    Top,
    /// The popup extends downwards from the anchor point.
    Bottom,
    /// The popup extends to the left of the anchor point.
    Left,
    /// The popup extends to the right of the anchor point.
    Right,
    /// The popup extends up and to the left of the anchor point.
    TopLeft,
    /// The popup extends down and to the left of the anchor point.
    BottomLeft,
    /// The popup extends up and to the right of the anchor point.
    TopRight,
    /// The popup extends down and to the right of the anchor point.
    BottomRight,
}

bitflags! {
    /// How a popup may be adjusted by the platform if the requested placement would put it
    /// off-screen. If no flags are set, the popup is placed exactly as requested and may be
    /// clipped.
    #[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
    pub struct PopupConstraintAdjustment: u32 {
        /// The popup may be slid horizontally to stay on-screen.
        const SLIDE_X = 1;
        /// The popup may be slid vertically to stay on-screen.
        const SLIDE_Y = 2;
        /// The popup's anchor and gravity may be flipped horizontally to stay on-screen.
        const FLIP_X = 4;
        /// The popup's anchor and gravity may be flipped vertically to stay on-screen.
        const FLIP_Y = 8;
        /// The popup may be shrunk horizontally to stay on-screen.
        const RESIZE_X = 16;
        /// The popup may be shrunk vertically to stay on-screen.
        const RESIZE_Y = 32;
    }
}

/// Returned when the current platform has no native popup implementation yet.
///
/// Native popups are separate from gpui's in-window popovers, which are drawn as elements inside
/// an existing window. A caller that wants a popup on every platform should treat this error as
/// a cue to fall back to that in-window rendering.
#[derive(Debug, Error)]
#[error("popups are not supported on this platform")]
pub struct PopupNotSupportedError;

impl PopupAnchor {
    /// Horizontal (-1 left, 0 center, 1 right) and vertical (-1 top, 0 center, 1 bottom) sides.
    fn sides(self) -> (i8, i8) {
        match self {
            Self::Center => (0, 0),
            Self::Top => (0, -1),
            Self::Bottom => (0, 1),
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::TopLeft => (-1, -1),
            Self::BottomLeft => (-1, 1),
            Self::TopRight => (1, -1),
            Self::BottomRight => (1, 1),
        }
    }
}

impl PopupGravity {
    fn sides(self) -> (i8, i8) {
        match self {
            Self::Center => (0, 0),
            Self::Top => (0, -1),
            Self::Bottom => (0, 1),
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::TopLeft => (-1, -1),
            Self::BottomLeft => (-1, 1),
            Self::TopRight => (1, -1),
            Self::BottomRight => (1, 1),
        }
    }
}

/// Places a popup for platforms that position windows themselves (everything but Wayland).
///
/// `anchor_rect` and `area` are in one top-down space (screen coordinates on macOS); `area` is
/// where the popup must fit, typically the visible frame of the parent's screen.
// ponytail: RESIZE_X/RESIZE_Y are ignored (the popup keeps its size), add them when a popup
// taller than a screen shows up.
pub fn place_popup(
    options: &PopupOptions,
    anchor_rect: Bounds<f32>,
    size: crate::Size<f32>,
    area: Bounds<f32>,
) -> Bounds<f32> {
    let (ax, ay) = options.anchor.sides();
    let (gx, gy) = options.gravity.sides();
    let adjust = options.constraint_adjustment;
    let x = place_axis(
        anchor_rect.origin.x,
        anchor_rect.size.width,
        size.width,
        options.offset.x.as_f32(),
        (ax, gx),
        (area.origin.x, area.origin.x + area.size.width),
        adjust.contains(PopupConstraintAdjustment::FLIP_X),
        adjust.contains(PopupConstraintAdjustment::SLIDE_X),
    );
    let y = place_axis(
        anchor_rect.origin.y,
        anchor_rect.size.height,
        size.height,
        options.offset.y.as_f32(),
        (ay, gy),
        (area.origin.y, area.origin.y + area.size.height),
        adjust.contains(PopupConstraintAdjustment::FLIP_Y),
        adjust.contains(PopupConstraintAdjustment::SLIDE_Y),
    );
    Bounds::new(crate::point(x, y), size)
}

#[allow(clippy::too_many_arguments)]
fn place_axis(
    start: f32,
    len: f32,
    size: f32,
    offset: f32,
    (anchor, gravity): (i8, i8),
    (min, max): (f32, f32),
    flip: bool,
    slide: bool,
) -> f32 {
    let at = |anchor: i8, gravity: i8, offset: f32| {
        let point = start + len * (anchor as f32 + 1.) / 2.;
        point + size * (gravity as f32 - 1.) / 2. + offset
    };
    let fits = |pos: f32| pos >= min && pos + size <= max;
    let mut pos = at(anchor, gravity, offset);
    if flip && !fits(pos) {
        let flipped = at(-anchor, -gravity, -offset);
        if fits(flipped) {
            pos = flipped;
        }
    }
    if slide {
        pos = pos.min(max - size).max(min);
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EmptyView, WindowHandle, WindowId, px, size};

    fn options(constraint_adjustment: PopupConstraintAdjustment) -> PopupOptions {
        PopupOptions {
            parent: WindowHandle::<EmptyView>::new(WindowId::from(1u64)).into(),
            anchor_rect: Bounds::default(),
            anchor: PopupAnchor::BottomLeft,
            gravity: PopupGravity::BottomRight,
            constraint_adjustment,
            offset: crate::point(px(0.), px(4.)),
            grab: true,
        }
    }

    #[test]
    fn drops_below_flips_above_and_slides() {
        let area = Bounds::new(crate::point(0., 0.), size(1000., 800.));
        let button = Bounds::new(crate::point(100., 100.), size(80., 20.));
        let menu = size(200., 300.);
        let all = PopupConstraintAdjustment::all();

        // Below the button, left edges aligned, 4px gap.
        let placed = place_popup(&options(all), button, menu, area);
        assert_eq!(placed.origin, crate::point(100., 124.));

        // No room below: flips above, the gap mirrored.
        let low = Bounds::new(crate::point(100., 700.), size(80., 20.));
        assert_eq!(place_popup(&options(all), low, menu, area).origin.y, 396.);

        // Off the right edge: flips to align right edges.
        let right = Bounds::new(crate::point(950., 100.), size(40., 20.));
        assert_eq!(place_popup(&options(all), right, menu, area).origin.x, 790.);

        // Flipping doesn't fit either: slides back in.
        let slide = PopupConstraintAdjustment::SLIDE_X;
        assert_eq!(place_popup(&options(slide), right, menu, area).origin.x, 800.);

        // No adjustment: placed as asked, off-screen.
        assert_eq!(
            place_popup(&options(PopupConstraintAdjustment::empty()), low, menu, area).origin.y,
            724.
        );
    }
}
