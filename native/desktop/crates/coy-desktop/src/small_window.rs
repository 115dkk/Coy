//! A window for a few words and one or two buttons, for when there is no other one to ask the person in: the program that runs does not answer
//! (`silent.rs`), or Coy is to quit while it waits in the tray (`leaving.rs`). It is as large as its words need, by the size of the letters,
//! which the person can change.

use gpui_kit::component::{TitleBar, h_flex, v_flex};
use gpui_kit::*;

use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::{APP_ID, fonts, windows};

/// `lines` is how high it is, in letters.
pub fn options(lines: f32, cx: &App) -> WindowOptions {
    let letter = AppTheme::global(cx).font_ui;
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(letter * 33., letter * lines), cx))),
        titlebar: Some(TitlebarOptions { title: Some("Coy".into()), ..TitleBar::title_bar_options() }),
        window_decorations: Some(WindowDecorations::Client),
        // A window manager puts it into the middle then.
        kind: WindowKind::Dialog,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some(APP_ID.into()),
        ..TitleBar::window_options()
    }
}

pub fn frame(title: SharedString, about: impl IntoElement, buttons: Vec<AnyElement>, app: &AppTheme) -> Div {
    v_flex()
        .size_full()
        .bg(app.window_band)
        .text_color(app.text)
        .text_size(app.font_ui)
        .line_height(app.line_ui)
        .child(TitleBar::new().h(app.titlebar_height).bg(app.window_band).border_color(app.border_structure))
        .child(
            v_flex()
                .flex_1()
                .w_full()
                .px(px(20.))
                .pt(px(16.))
                .pb(px(16.))
                .gap(px(6.))
                .child(div().text_size(app.font_body).font_weight(fonts::TITLE).child(title))
                .child(about)
                .child(div().flex_1())
                .child(h_flex().w_full().gap(px(8.)).justify_end().children(buttons)),
        )
}

type Act = Box<dyn FnOnce(Option<usize>, &mut App)>;
/// A line for each thing.
pub type About = Box<dyn Fn(&App) -> Vec<SharedString>>;

/// What it asks, or tells while that goes on.
pub struct Asks {
    pub title: SharedString,
    /// Drawn anew whenever something changes that it tells of.
    pub about: About,
    /// What each button says, and how it looks. The keys are with the first one, which changes nothing.
    pub ways: Vec<(SharedString, Look)>,
}

struct Small {
    asks: Asks,
    act: Option<Act>,
    first: FocusHandle,
    _follows: Subscription,
}

/// Opens it. `act` hears once which button was pressed, or `None` when the window was closed.
pub fn open<T: 'static>(asks: Asks, follows: &Entity<T>, cx: &mut App, act: impl FnOnce(Option<usize>, &mut App) + 'static) -> Task<Option<AnyWindowHandle>> {
    let (follows, wakes) = (follows.clone(), windows::wake(None, cx));
    let build = move |window: &mut Window, cx: &mut App| {
        let this = cx.new(|cx| {
            let first = cx.focus_handle().tab_stop(true);
            window.focus(&first, cx);
            Small { asks, act: Some(Box::new(act)), first, _follows: cx.observe(&follows, |_, _, cx| cx.notify()) }
        });
        let closes = this.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = closes.update(cx, |small, cx| small.act(None, cx));
            true
        });
        this
    };
    cx.spawn(async move |cx| {
        wakes.await;
        let opening = cx.update(|cx| {
            let options = options(14.5, cx);
            gpui_kit::open_window(options, cx, build)
        });
        match opening.await {
            Ok((window, _)) => {
                let _ = window.update(cx, |_, window, _| window.activate_window());
                Some(window)
            }
            Err(error) => {
                log::error!("the small window did not open: {error:#}");
                None
            }
        }
    })
}

impl Small {
    fn act(&mut self, way: Option<usize>, cx: &mut Context<Self>) {
        if let Some(act) = self.act.take() {
            cx.defer(move |cx| act(way, cx));
        }
    }

    fn press(&mut self, way: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.act(way, cx);
        window.remove_window();
    }
}

impl Render for Small {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let about = v_flex().gap(px(2.)).text_color(app.text_soft).children((self.asks.about)(cx));
        let ways = self.asks.ways.iter().enumerate().map(|(at, (label, look))| {
            let button = widgets::button(("way", at), label.clone(), *look, true, &app);
            let button = if at == 0 { button.track_focus(&self.first) } else { button };
            button.on_click(cx.listener(move |this, _, window, cx| this.press(Some(at), window, cx))).into_any_element()
        });
        let ways = ways.collect();
        frame(self.asks.title.clone(), about, ways, &app).on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                this.press(None, window, cx);
            }
        }))
    }
}
