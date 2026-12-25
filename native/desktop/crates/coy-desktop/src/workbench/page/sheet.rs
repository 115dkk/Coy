//! The page itself as an element: it says how large it is, and paints the last frame of the engine as it came. A pixel of the frame is a
//! pixel of the screen at every scale, so nothing is blurred. While a new size is on its way the old frame stays as it is, and is never
//! drawn out to fit.

use std::sync::Arc;

use coy_frame_channel::InputEvent;
use gpui_kit::*;

use super::PageDocument;

/// The size of a page as the engine is told of it, in pixels of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Room {
    width: u32,
    height: u32,
    scale_milli: u32,
}

impl Room {
    /// No larger than the engine paints.
    fn new(room: gpui_kit::Size<Pixels>, scale: f32) -> Room {
        let pixels = |length: Pixels| (f32::from(length) * scale).round().max(1.) as u32;
        Room { width: pixels(room.width), height: pixels(room.height), scale_milli: (scale * 1000.).round() as u32 }
    }

    pub fn within(self, (width, height): (u32, u32)) -> Room {
        Room { width: self.width.min(width.max(1)), height: self.height.min(height.max(1)), ..self }
    }

    /// In the window's own pixels.
    pub fn logical(self) -> gpui_kit::Size<f32> {
        let pixels = |length: u32| length as f32 * 1000. / self.scale_milli.max(1) as f32;
        size(pixels(self.width), pixels(self.height))
    }

    pub fn event(self) -> InputEvent {
        InputEvent::Resize { width: self.width, height: self.height, scale_milli: self.scale_milli }
    }
}

/// The nearest place where a pixel of the screen begins.
fn on_a_pixel(at: Point<Pixels>, scale: f32) -> Point<Pixels> {
    at.map(|length| px((f32::from(length) * scale).round() / scale))
}

/// What of the room a frame leaves free, at its right and below it.
fn beside(room: Bounds<Pixels>, frame: Bounds<Pixels>) -> [Bounds<Pixels>; 2] {
    let right = Bounds::from_corners(point(frame.right(), room.top()), room.bottom_right());
    let below = Bounds::from_corners(point(room.left(), frame.bottom()), point(frame.right(), room.bottom()));
    [right, below]
}

pub(super) struct Sheet(pub Entity<PageDocument>);

impl Element for Sheet {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = Style { size: gpui_kit::Size { width: relative(1.).into(), height: relative(1.).into() }, ..Style::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        let scale = window.scale_factor();
        self.0.update(cx, |page, cx| {
            page.origin = on_a_pixel(bounds.origin, scale);
            let before = page.room.replace(Room::new(bounds.size, scale));
            // The page lays itself out anew, and the field is not where the list stands.
            if before != page.room {
                page.leave_list(cx);
            }
            page.tell_room(cx);
            page.bars.has_room(Bounds::new(page.origin, bounds.size));
            page.tell_place();
        });
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (origin, picture, shape) = self.0.update(cx, |page, cx| {
            // The one before is still on the screen, and goes once this one is there.
            if let Some(before) = page.take_picture(cx)
                && let Err(error) = window.drop_image(before)
            {
                log::warn!("a frame was not given back: {error:#}");
            }
            page.hear_the_pointer(hitbox, window, cx);
            let picture = page.picture.as_ref().map(|picture| (picture.image.clone(), (picture.width, picture.height), picture.edge));
            (page.origin, picture, page.cursor)
        });
        window.set_cursor_style(shape, hitbox);
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let Some((image, (width, height), edge)) = picture else { return };
        let scale = window.scale_factor();
        let frame = Bounds::new(origin, size(px(width as f32 / scale), px(height as f32 / scale)));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for free in beside(bounds, frame).into_iter().filter(|free| !free.is_empty()) {
                window.paint_quad(fill(free, edge));
            }
            if let Err(error) = window.paint_image(frame, frame, Corners::default(), Arc::clone(&image), 0, false) {
                log::warn!("a frame was not drawn: {error:#}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_page_is_as_large_as_its_place_on_the_screen() {
        let room = |width: f32, height: f32, scale| Room::new(size(px(width), px(height)), scale);
        assert_eq!(room(700., 500., 1.), Room { width: 700, height: 500, scale_milli: 1000 });
        assert_eq!(room(700.4, 500., 1.25), Room { width: 876, height: 625, scale_milli: 1250 });
        assert_eq!(room(0., 0., 2.), Room { width: 1, height: 1, scale_milli: 2000 });
        assert_eq!(room(3000., 500., 2.).within((3840, 2400)), Room { width: 3840, height: 1000, scale_milli: 2000 });
        assert_eq!(room(700., 500., 1.25).logical(), size(700., 500.));
    }

    #[test]
    fn a_frame_begins_where_a_pixel_does() {
        assert_eq!(on_a_pixel(point(px(10.3), px(20.7)), 1.), point(px(10.), px(21.)));
        assert_eq!(on_a_pixel(point(px(10.3), px(20.7)), 2.), point(px(10.5), px(20.5)));
    }

    #[test]
    fn what_an_old_frame_leaves_free_is_filled_and_nothing_twice() {
        let at = |x: f32, y: f32, width: f32, height: f32| Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
        let [right, below] = beside(at(10., 10., 100., 80.), at(10., 10., 60., 50.));
        assert_eq!((right, below), (at(70., 10., 40., 80.), at(10., 60., 60., 30.)));
        let [right, below] = beside(at(0., 0., 100., 80.), at(0., 0., 120., 90.));
        assert!(right.is_empty() && below.is_empty());
    }
}
