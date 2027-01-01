//! How loud it is and for how long somebody speaks. It is a view of its own: it changes twenty times a second, and the button around it does not.

use std::time::Duration;

use gpui_kit::component::h_flex;
use gpui_kit::*;

use super::stage::{Bars, time};
use crate::fonts;
use crate::theme::AppTheme;

/// How many looks one bar stands for.
const LOOKS: u8 = 2;
const HEIGHT: Pixels = px(16.);
const BAR: Pixels = px(2.);
/// From one bar to the next.
const PITCH: Pixels = px(4.);

#[derive(Default)]
pub struct Meter {
    bars: Bars,
    looks: u8,
    length: Duration,
}

impl Meter {
    pub fn hears(&mut self, level: f32, length: Duration, cx: &mut Context<Self>) {
        self.bars.stands(level);
        self.length = length;
        self.looks += 1;
        if self.looks == LOOKS {
            self.looks = 0;
            self.bars.moves_on();
        }
        cx.notify();
    }
}

impl Render for Meter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let (bars, ink) = (self.bars.0, app.danger);
        // The newest is at the right, and as many are drawn as there is room for.
        let paint = move |place: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            for (back, level) in bars.iter().rev().enumerate() {
                let left = place.right() - BAR - PITCH * back as f32;
                if left < place.left() {
                    break;
                }
                let height = BAR + (place.size.height - BAR) * *level;
                let bar = Bounds::new(point(left, place.center().y - height / 2.), size(BAR, height));
                window.paint_quad(fill(bar, ink).corner_radii(BAR / 2.));
            }
        };
        let time = div().flex_none().text_size(app.font_meta).text_color(app.text).font_features(fonts::figures()).child(time(self.length));
        h_flex().size_full().gap(px(6.)).child(canvas(|_, _, _| (), paint).flex_1().min_w_0().h(HEIGHT)).child(time)
    }
}
