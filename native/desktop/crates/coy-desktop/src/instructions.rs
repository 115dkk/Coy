//! Settings, Instructions (ADR 0011): what the models are told, on two tabs: the texts that every model gets (`base_instructions.rs`),
//! and those for a model or a family of them (`layers.rs`). Each tab keeps what was typed on it, and the page the tab that was open.

use coy_presentation::settings::words as settings_words;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::base_instructions::BasePanel;
use crate::connection::Core;
use crate::layers::LayersPanel;
use crate::model_picker::{Models, Names, PickerEvent};
use crate::settings::Place;
use crate::strings::t;

pub struct InstructionsPage {
    base: Entity<BasePanel>,
    layers: Entity<LayersPanel>,
    on_layers: bool,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

/// What the page asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for InstructionsPage {}

impl InstructionsPage {
    /// `scroll` moves the page, which both tabs share.
    pub fn new(core: Option<Core>, scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let place = Place::new(scroll.clone());
        let base = cx.new(|cx| BasePanel::new(core.clone(), place, window, cx));
        let layers = cx.new(|cx| LayersPanel::new(core, false, cx));
        let subscription = cx.subscribe(&layers, |_, _, event: &PickerEvent, cx| match event {
            PickerEvent::Opened => cx.emit(PickerEvent::Opened),
            PickerEvent::Providers => cx.emit(PickerEvent::Providers),
            PickerEvent::Picked(_) | PickerEvent::Unset | PickerEvent::Default(_) => {}
        });
        InstructionsPage { base, layers, on_layers: false, scroll, _subscription: subscription }
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.base.update(cx, |panel, cx| panel.set_core(core.clone(), window, cx));
        self.layers.update(cx, |panel, cx| panel.set_core(core, cx));
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        self.base.update(cx, |panel, cx| panel.set_models(models.clone(), cx));
        self.layers.update(cx, |panel, cx| panel.set_models(models, names, cx));
    }

    /// The next time that the page comes on the screen, it is with this tab.
    pub fn open_tab(&mut self, on_layers: bool, cx: &mut Context<Self>) {
        self.on_layers = on_layers;
        cx.notify();
    }

    /// The page, or its other tab, comes on the screen. The texts are files, which another program may have changed.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        match self.on_layers {
            true => self.layers.update(cx, |panel, cx| panel.read(cx)),
            false => self.base.update(cx, |panel, cx| panel.shown(cx)),
        }
    }
}

impl Render for InstructionsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = TabBar::new("instructions")
            .segmented()
            .selected_index(self.on_layers.into())
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                this.on_layers = *index == 1;
                this.scroll.set_offset(Point::default());
                this.shown(cx);
                cx.notify();
            }))
            .children([Tab::new().label(t(cx, settings_words::GLOBAL_INSTRUCTIONS)), Tab::new().label(t(cx, settings_words::MODEL_INSTRUCTIONS))]);
        let shown = if self.on_layers { self.layers.clone().into_any_element() } else { self.base.clone().into_any_element() };
        v_flex().w_full().gap(px(20.)).child(h_flex().child(tabs)).child(shown)
    }
}
