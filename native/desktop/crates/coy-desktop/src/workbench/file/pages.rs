//! A document of Word, Excel or PowerPoint or a PDF, as its pages: pictures that the core makes of them, one below the other, to be looked at and
//! not to be edited. Only what is in view is asked for, with a page before it and one after it. What has changed on the disk takes the place of the
//! old when it is ready.
//!
//! A call begins where the pages are drawn ([`Pages::ask`]), so a document behind another tab asks for nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ElementExt, VirtualListScrollHandle, h_flex, v_flex, v_virtual_list};
use gpui_kit::*;

use super::picture::{self, PATIENCE};
use crate::fonts::CodeText;
use crate::shell;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::folder::FilePath;
use crate::workbench::fs::{Answer, Disk, DocumentPage, Trouble};
use crate::working_mark::WorkingMark;

/// What the core makes pages of (`preview_format`), and PDF.
const ENDINGS: [&str; 15] = ["pdf", "docx", "doc", "docm", "dotx", "rtf", "odt", "xlsx", "xls", "xlsm", "ods", "pptx", "ppt", "pptm", "odp"];

/// Between two pages, and around them.
const GAP: f32 = 16.;
/// The line around a page, on both sides of it.
const OUTLINE: f32 = 2.;
const WIDEST: f32 = 1_000.;
const NARROWEST: f32 = 40.;

/// The narrowest and the widest that the core draws.
const DRAWN: std::ops::RangeInclusive<u32> = 320..=2_400;

/// How many pages are held at once. A large one takes some twenty megabytes.
const HELD: usize = 12;

/// How long the pane has to keep its size before sharper pages are asked for.
const SETTLED: Duration = Duration::from_millis(250);
/// How long a changed file is left alone. An agent writes several times until it is done, and each time an office program would start.
const WRITTEN: Duration = Duration::from_secs(1);

fn ending(name: &str) -> Option<String> {
    Some(name.rsplit_once('.')?.1.to_lowercase())
}

pub fn has_pages(name: &str) -> bool {
    ending(name).is_some_and(|ending| ENDINGS.contains(&ending.as_str()))
}

/// Whether the file is a text all the same, which can be read and edited as one.
pub fn is_text(name: &str) -> bool {
    ending(name).is_some_and(|ending| ending == "rtf")
}

/// The core makes no pages of this file.
pub struct NoPages;

/// What the pages are drawn from: when it was written, and its size.
type Revision = (u64, u64);

/// A page that is held.
struct Sheet {
    image: Arc<RenderImage>,
    /// As it was asked for. The core draws some narrower, when more points would show nothing more.
    width: u32,
    of: Revision,
}

/// An answer of the core, decoded.
struct Drawn {
    image: Arc<RenderImage>,
    shape: f32,
    count: usize,
    of: Revision,
}

pub struct Pages {
    focus: FocusHandle,
    /// Where they come from; `None` without a connection.
    source: Option<(Disk, FilePath)>,
    /// It is never written anywhere and goes with the tab.
    password: Option<String>,
    revision: Option<Revision>,
    count: usize,
    sheets: BTreeMap<usize, Sheet>,
    /// How high a page is for its width, where that is known.
    shapes: BTreeMap<usize, f32>,
    /// Those of this revision that the core could not draw. They stay empty.
    missing: BTreeSet<usize>,
    /// Why there is nothing to be seen.
    trouble: Option<Trouble>,
    /// The file may say something else by now. The first page is asked for then, which every document has: it tells how many there are.
    stale: bool,
    asking: Option<Task<()>>,
    /// While it runs nothing is asked for.
    pause: Option<Task<()>>,
    /// The whole page is seen, and not its whole width.
    pub whole: bool,
    /// The room there is for them, and how many points of the screen are in one of its points.
    room: Size<Pixels>,
    scale: f32,
    pages: Vec<Size<Pixels>>,
    /// The same as the list has them, with what stands between them.
    lines: Rc<Vec<Size<Pixels>>>,
    scroll: VirtualListScrollHandle,
    /// Where the password is typed, while one is asked for.
    field: Option<(Entity<InputState>, Subscription)>,
    /// It takes so long that somebody may ask themselves whether anything happens.
    slow: bool,
    _patience: Option<Task<()>>,
    _front: Subscription,
}

impl EventEmitter<NoPages> for Pages {}

impl Pages {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Pages {
        Pages {
            focus: cx.focus_handle(),
            source: None,
            password: None,
            revision: None,
            count: 0,
            sheets: BTreeMap::new(),
            shapes: BTreeMap::new(),
            missing: BTreeSet::new(),
            trouble: None,
            stale: false,
            asking: None,
            pause: None,
            whole: false,
            room: Size::default(),
            scale: 1.,
            pages: Vec::new(),
            lines: Rc::default(),
            scroll: VirtualListScrollHandle::new(),
            field: None,
            slow: false,
            _patience: None,
            // LibreOffice may have been installed meanwhile.
            _front: cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() && this.trouble == Some(Trouble::NoOffice) {
                    this.ask_anew(cx);
                }
            }),
        }
    }

    // -- What the core gives ---------------------------------------------------------------------------------------------------------

    /// Reads the file anew. What is there stays until the answer is.
    pub fn read(&mut self, disk: Disk, path: &FilePath, cx: &mut Context<Self>) {
        if self.source.as_ref().is_none_or(|(_, before)| before != path) {
            // The answer would be about the file that has the old name now.
            self.asking = None;
        }
        self.source = Some((disk, path.clone()));
        self.ask_anew(cx);
    }

    /// The connection that they came from is not the one there is now.
    pub fn cut_off(&mut self, cx: &mut Context<Self>) {
        (self.source, self.asking) = (None, None);
        cx.notify();
    }

    /// The disk says that the file has changed.
    pub fn changed(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        if self.pause.is_none() {
            self.wait(WRITTEN, cx);
        }
    }

    fn ask_anew(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        cx.notify();
    }

    fn wait(&mut self, time: Duration, cx: &mut Context<Self>) {
        self.pause = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |this, cx| {
                this.pause = None;
                cx.notify();
            });
        }));
    }

    /// Asks for the page that is wanted most, unless another is on its way.
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_measured = self.room.width > px(0.);
        let Some((disk, path)) = self.source.as_ref().filter(|_| is_measured && self.asking.is_none() && self.pause.is_none()) else { return };
        let Some(page) = self.next() else { return };
        let (width, svg) = (self.width_of(page), cx.svg_renderer());
        let answer = disk.document_page(path, page, width, self.password.as_deref());
        self.stale &= page > 0;
        if self.count == 0 || self.trouble.is_some() {
            self._patience = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PATIENCE).await;
                let _ = this.update(cx, |this, cx| {
                    this.slow = true;
                    cx.notify();
                });
            }));
        }
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let drawn = cx.background_spawn(async move { answer.and_then(|page| draw(page, svg)) }).await;
            let _ = this.update_in(cx, |this, window, cx| this.hear(page, width, drawn, window, cx));
        }));
    }

    fn next(&self) -> Option<usize> {
        if self.stale {
            return Some(0);
        }
        let is_there = |page| {
            let sheet = self.sheets.get(&page);
            self.missing.contains(&page) || sheet.is_some_and(|sheet| Some(sheet.of) == self.revision && sheet.width == self.width_of(page))
        };
        wanted(self.seen(), self.count, is_there).filter(|_| self.trouble.is_none())
    }

    fn hear(&mut self, page: usize, width: u32, drawn: Answer<Drawn>, window: &mut Window, cx: &mut Context<Self>) {
        (self.asking, self._patience, self.slow) = (None, None, false);
        match drawn {
            Ok(drawn) => self.put(page, width, drawn, window, cx),
            // What is there can be looked at until the next connection.
            Err(Trouble::Unreachable) => self.source = None,
            Err(Trouble::Busy) if self.count > 0 => {
                self.stale = true;
                self.wait(WRITTEN, cx);
            }
            // The core takes no password of this length.
            Err(Trouble::Refused) if self.field.is_some() => self.refuse(Trouble::WrongPassword, window, cx),
            Err(Trouble::Refused) => cx.emit(NoPages),
            // The document may be another by now, with fewer pages.
            Err(trouble) if page > 0 => {
                log::info!("page {} of a document: {trouble:?}", page + 1);
                self.missing.insert(page);
                self.stale = true;
            }
            Err(trouble) => self.refuse(trouble, window, cx),
        }
        cx.notify();
    }

    fn put(&mut self, page: usize, width: u32, drawn: Drawn, window: &mut Window, cx: &mut Context<Self>) {
        if self.revision.replace(drawn.of) != Some(drawn.of) {
            self.missing.clear();
            // Those that are still there keep their shape until the new ones come.
            self.shapes.retain(|page, _| self.sheets.contains_key(page));
        }
        (self.trouble, self.field, self.count) = (None, None, drawn.count);
        self.shapes.insert(page, drawn.shape);
        let old = self.sheets.insert(page, Sheet { image: drawn.image, width, of: drawn.of });
        self.lay_out();
        let (seen, held) = (self.seen(), self.sheets.keys().copied().collect());
        let far = surplus(held, &seen, self.count);
        let gone = self.sheets.extract_if(.., |page, _| far.contains(page)).map(|(_, sheet)| sheet);
        old.into_iter().chain(gone).for_each(|sheet| cx.drop_image(sheet.image, Some(window)));
    }

    fn refuse(&mut self, trouble: Trouble, window: &mut Window, cx: &mut Context<Self>) {
        let asks = matches!(trouble, Trouble::Protected | Trouble::WrongPassword);
        // Nobody has typed the one that opened what the file was before.
        let trouble = if asks && self.field.is_none() { Trouble::Protected } else { trouble };
        self.trouble = Some(trouble);
        if !asks {
            self.field = None;
            return;
        }
        self.password = None;
        if self.field.is_none() {
            let words = t(cx, "Password");
            let field = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(words));
            let hears = cx.subscribe(&field, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.unlock(cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            });
            self.field = Some((field, hears));
            if self.focus.contains_focused(window, cx) {
                self.take_keys(window, cx);
            }
        }
    }

    fn unlock(&mut self, cx: &mut Context<Self>) {
        let typed = self.field.as_ref().map(|(field, _)| field.read(cx).value().to_string()).filter(|typed| !typed.is_empty());
        if typed.is_some() {
            (self.password, self.asking) = (typed, None);
            self.ask_anew(cx);
        }
    }

    /// Frees what the graphics card holds of them.
    pub fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = None;
        for (_, sheet) in std::mem::take(&mut self.sheets) {
            cx.drop_image(sheet.image, Some(window));
        }
    }

    // -- Where they stand ------------------------------------------------------------------------------------------------------------

    fn shape(&self, page: usize) -> f32 {
        // One that has not come yet is taken to be like the first.
        self.shapes.get(&page).or_else(|| self.shapes.get(&0)).copied().unwrap_or(1.)
    }

    fn width_of(&self, page: usize) -> u32 {
        let width = self.pages.get(page).map_or_else(|| fitted(self.shape(page), self.room, self.whole, self.scale).width, |page| page.width);
        points(width.into(), self.scale)
    }

    /// How much of them lies above the pane.
    fn top(&self) -> f32 {
        (-f32::from(self.scroll.offset().y)).clamp(0., hidden(&self.lines, self.room.height.into()))
    }

    fn seen(&self) -> Range<usize> {
        seen(&self.lines, self.top(), self.room.height.into())
    }

    fn go(&mut self, top: f32, cx: &mut Context<Self>) {
        let top = top.clamp(0., hidden(&self.lines, self.room.height.into()));
        self.scroll.set_offset(point(px(0.), px(-top)));
        cx.notify();
    }

    /// Works out how large the pages are, and keeps the reader where they are.
    fn lay_out(&mut self) {
        let pages: Vec<_> = (0..self.count).map(|page| fitted(self.shape(page), self.room, self.whole, self.scale)).collect();
        if pages == self.pages {
            return;
        }
        let place = Place::of(&self.lines, self.top());
        let last = pages.len().saturating_sub(1);
        let line = |(at, page): (usize, &Size<Pixels>)| {
            let around = if at == last { GAP * 2. } else { GAP } + OUTLINE;
            size(page.width, snapped(f32::from(page.height) + around, self.scale))
        };
        (self.lines, self.pages) = (Rc::new(pages.iter().enumerate().map(line).collect()), pages);
        self.scroll.set_offset(point(px(0.), px(-place.top(&self.lines))));
    }

    fn set_room(&mut self, room: Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        if self.room.width > px(0.) {
            self.wait(SETTLED, cx);
        }
        (self.room, self.scale) = (room, scale);
        self.lay_out();
        cx.notify();
    }

    /// Which page the reader is at, of how many.
    pub fn about(&self) -> Option<String> {
        let at = current(&self.lines, self.top(), self.room.height.into());
        (self.count > 0 && self.trouble.is_none()).then(|| format!("{} / {}", at + 1, self.count))
    }

    /// Whether a page is higher than the room, so that it has two sizes to be seen in.
    pub fn is_large(&self) -> bool {
        self.trouble.is_none() && (self.whole || self.pages.iter().any(|page| page.height + px(2. * GAP) > self.room.height))
    }

    /// Shows the whole page that the reader is at, or its whole width again.
    pub fn turn(&mut self, cx: &mut Context<Self>) {
        let page = current(&self.lines, self.top(), self.room.height.into());
        self.whole = !self.whole;
        self.lay_out();
        if self.whole {
            self.go(Place { page, part: 0. }.top(&self.lines), cx);
        }
        cx.notify();
    }

    pub fn take_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.field {
            Some((field, _)) => field.update(cx, |field, cx| field.focus(window, cx)),
            None => self.focus.focus(window, cx),
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.count == 0 || self.trouble.is_some() || event.keystroke.modifiers.modified() {
            return;
        }
        let (top, view) = (self.top(), f32::from(self.room.height));
        let page = current(&self.lines, top, view);
        // From page to page where a whole one is seen.
        let to = |page: usize, by: f32| if self.whole { Place { page, part: 0. }.top(&self.lines) } else { top + by };
        let to = match event.keystroke.key.as_str() {
            "up" => top - 60.,
            "down" => top + 60.,
            "pageup" => to(page.saturating_sub(1), view * -0.9),
            "pagedown" => to(page + 1, view * 0.9),
            "home" => 0.,
            "end" => f32::MAX,
            _ => return,
        };
        cx.stop_propagation();
        self.go(to, cx);
    }

    // -- What is drawn ---------------------------------------------------------------------------------------------------------------

    fn page(&self, at: usize, app: &AppTheme) -> Div {
        let (size, sheet) = (self.pages.get(at).copied().unwrap_or_default(), self.sheets.get(&at));
        let page = div().flex_none().w(size.width + px(OUTLINE)).h(size.height + px(OUTLINE)).border_1().border_color(app.border).bg(white());
        let image = sheet.map(|sheet| img(sheet.image.clone()).size_full().object_fit(ObjectFit::Fill));
        // On a whole point of the screen, which the middle is not always.
        let side = snapped((f32::from(self.room.width) - f32::from(size.width) - OUTLINE).max(0.) / 2., self.scale);
        h_flex().w_full().items_start().pl(side).pt(px(GAP)).child(page.children(image))
    }

    fn column(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let theme = app.clone();
        let pages = v_virtual_list(cx.entity(), "pages", self.lines.clone(), move |this, seen: Range<usize>, _, _| {
            seen.map(|at| this.page(at, &theme)).collect::<Vec<_>>()
        });
        let bar = div().absolute().top_0().right_0().bottom_0().w(px(12.)).child(Scrollbar::vertical(&self.scroll));
        div().relative().size_full().child(pages.track_scroll(&self.scroll)).child(bar).into_any_element()
    }

    fn instead(&self, trouble: &Trouble, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let detail = trouble.detail().map(|detail| div().text_size(app.font_meta).line_height(app.line_meta).code_font(cx).child(detail));
        let again = || widgets::button("again", t(cx, "Try again"), Look::Plain, true, app);
        let below = match (trouble, &self.field) {
            (_, Some((field, _))) => {
                let can = !field.read(cx).value().is_empty();
                let open = widgets::button("open", t(cx, "Open file"), Look::Primary, can, app).on_click(cx.listener(|this, _, _, cx| this.unlock(cx)));
                let wrong = (*trouble == Trouble::WrongPassword).then(|| div().text_color(app.danger).child(trouble.words(cx)));
                let state = if self.slow { Some(preparing(app, cx)) } else { wrong };
                let line = h_flex().w_full().gap(px(8.)).child(widgets::field(field, app).flex_1().min_w_0()).child(open);
                // The line below it has its room before there is one.
                let state = div().w_full().min_h(app.line_ui).children(state);
                v_flex().w_full().max_w(px(320.)).gap(px(8.)).child(line).child(state).into_any_element()
            }
            (Trouble::NoOffice, _) => {
                let settings = widgets::button("settings", t(cx, "Open settings"), Look::Primary, true, app);
                let settings = settings.on_click(|_, window, cx| shell::show_extensions(window, cx));
                let again = again().on_click(cx.listener(|this, _, _, cx| this.ask_anew(cx)));
                h_flex().flex_wrap().justify_center().gap(px(8.)).child(settings).child(again).into_any_element()
            }
            (Trouble::Busy, _) => again().on_click(cx.listener(|this, _, _, cx| this.ask_anew(cx))).into_any_element(),
            _ => return middle(app).child(said(trouble.words(cx))).children(detail.map(said)).into_any_element(),
        };
        let words = if self.field.is_some() { Trouble::Protected.words(cx) } else { trouble.words(cx) };
        middle(app).child(said(words)).child(below).into_any_element()
    }
}

impl Render for Pages {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ask(window, cx);
        let app = AppTheme::global(cx).clone();
        let body = match &self.trouble {
            Some(trouble) if !self.slow || self.field.is_some() => self.instead(trouble, &app, cx),
            None if self.count > 0 => self.column(&app, cx),
            _ if self.source.is_none() => middle(&app).child(said(t(cx, "Not connected"))).into_any_element(),
            _ if self.slow => middle(&app).child(preparing(&app, cx)).into_any_element(),
            _ => Empty.into_any_element(),
        };
        let (this, before) = (cx.entity().downgrade(), (self.room, self.scale));
        let frame = div().size_full().track_focus(&self.focus).on_key_down(cx.listener(Self::key));
        let frame = frame.on_prepaint(move |bounds, window, cx| {
            // The list is drawn with the sizes that it was given, so they change when it has been.
            if before != (bounds.size, window.scale_factor()) {
                window.defer(cx, move |window, cx| drop(this.update(cx, |this, cx| this.set_room(bounds.size, window, cx))));
            }
        });
        frame.child(body)
    }
}

/// The middle of the pane, for what is said in place of the pages.
fn middle(app: &AppTheme) -> Div {
    let column = v_flex().size_full().items_center().justify_center().gap(px(12.)).p(px(24.));
    column.text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted)
}

fn said(words: impl IntoElement) -> Div {
    div().max_w(px(420.)).text_center().child(words)
}

fn preparing(app: &AppTheme, cx: &App) -> Div {
    h_flex().gap(px(8.)).child(WorkingMark::new(app.text_muted)).child(t(cx, "Preparing the pages"))
}

fn draw(answer: DocumentPage, svg: SvgRenderer) -> Answer<Drawn> {
    let none = || Trouble::NoPages(SharedString::default());
    let page = answer.pages.first().filter(|page| page.width > 0 && answer.page_count > 0).ok_or_else(none)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(&page.base64).map_err(|_| none())?;
    let image = picture::draw_for_page(ImageFormat::Png, bytes, svg).map_err(|_| none())?;
    Ok(Drawn { image, shape: page.height as f32 / page.width as f32, count: answer.page_count, of: (answer.mtime_ms.to_bits(), answer.size) })
}

/// Where the reader is: a page, and how much of it lies above the pane.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    page: usize,
    part: f32,
}

impl Place {
    fn of(lines: &[Size<Pixels>], top: f32) -> Place {
        let (page, above) = at(lines, top);
        Place { page, part: lines.get(page).map_or(0., |line| (top - above) / f32::from(line.height)) }
    }

    /// How much lies above the pane there. Where the page is gone, the last one is shown.
    fn top(self, lines: &[Size<Pixels>]) -> f32 {
        let Some(last) = lines.len().checked_sub(1) else { return 0. };
        let (page, part) = if self.page > last { (last, 0.) } else { (self.page, self.part) };
        height(&lines[..page]) + part * f32::from(lines[page].height)
    }
}

fn height(lines: &[Size<Pixels>]) -> f32 {
    lines.iter().map(|line| f32::from(line.height)).sum()
}

/// How much does not fit into the pane.
fn hidden(lines: &[Size<Pixels>], view: f32) -> f32 {
    (height(lines) - view).max(0.)
}

/// The page that stands at a height, and how much lies above that page.
fn at(lines: &[Size<Pixels>], y: f32) -> (usize, f32) {
    let mut above = 0.;
    for (page, line) in lines.iter().enumerate() {
        let end = above + f32::from(line.height);
        if y < end || page + 1 == lines.len() {
            return (page, above);
        }
        above = end;
    }
    (0, 0.)
}

fn seen(lines: &[Size<Pixels>], top: f32, view: f32) -> Range<usize> {
    let end = (at(lines, top + view - 1.).0 + 1).min(lines.len());
    at(lines, top).0.min(end)..end
}

/// The page that the reader is at: the one in the middle of the pane. Towards the ends of the document it is looked for higher and lower, so that
/// the first page and the last one are reached however short they are.
fn current(lines: &[Size<Pixels>], top: f32, view: f32) -> usize {
    let (hidden, half) = (hidden(lines, view), view / 2.);
    let down = match hidden - top {
        _ if hidden <= 0. => 0.,
        _ if hidden <= view => view * top / hidden,
        rest if rest < half => view - rest,
        _ => top.min(half),
    };
    at(lines, top + down).0
}

/// The page to be asked for next: one in view, else the one after them or the one before.
fn wanted(seen: Range<usize>, count: usize, is_there: impl Fn(usize) -> bool) -> Option<usize> {
    let around = [Some(seen.end), seen.start.checked_sub(1)];
    seen.chain(around.into_iter().flatten()).find(|page| *page < count && !is_there(*page))
}

/// Which of the pages that are held are given back: those that the document has no longer, and the farthest from what is in view. Never one that
/// would be asked for again at once.
fn surplus(mut held: Vec<usize>, seen: &Range<usize>, count: usize) -> Vec<usize> {
    let away = |page: usize| if page >= count { usize::MAX } else { seen.start.saturating_sub(page).max((page + 1).saturating_sub(seen.end)) };
    held.sort_by_key(|page| away(*page));
    let most = HELD.max(seen.len() + 2).min(held.iter().filter(|page| **page < count).count());
    held.split_off(most)
}

/// How wide a picture is asked for, for a page of this width: a point for each of the screen, for small letters get blurred when it is scaled.
fn points(width: f32, scale: f32) -> u32 {
    ((width * scale).round() as u32).clamp(*DRAWN.start(), *DRAWN.end())
}

/// Whole points of the screen, as the list rounds them. Many pages would add up to another height otherwise.
fn snapped(side: f32, scale: f32) -> Pixels {
    px((side * scale).round() / scale)
}

fn fitted(shape: f32, room: Size<Pixels>, whole: bool, scale: f32) -> Size<Pixels> {
    let around = 2. * GAP + OUTLINE;
    let (across, down) = (f32::from(room.width) - around, f32::from(room.height) - around);
    let width = if whole { across.min(down / shape) } else { across }.clamp(NARROWEST, WIDEST);
    size(snapped(width, scale), snapped(width * shape, scale))
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    /// So many pages, each of them this high with what is around it.
    fn lines(count: usize, height: f32) -> Vec<Size<Pixels>> {
        vec![size(px(100.), px(height)); count]
    }

    #[test]
    fn a_document_is_known_by_its_ending() {
        assert!(["a.PDF", "보고서.docx", "a.b.xlsx", "deck.pptx", "old.doc", "a.rtf", "a.odp"].iter().all(|name| has_pages(name)));
        assert!(["a.csv", "a.hwp", "a.txt", "pdf", "a.pdf.html", "a."].iter().all(|name| !has_pages(name)));
        assert!(is_text("a.RTF") && !is_text("a.docx"));
    }

    #[test]
    fn what_is_in_view_is_asked_for_first_and_then_what_is_beside_it() {
        let order = |seen: Range<usize>, count| {
            let mut there = Vec::new();
            while let Some(page) = wanted(seen.clone(), count, |page| there.contains(&page)) {
                there.push(page);
            }
            there
        };
        assert_eq!(order(4..6, 60), [4, 5, 6, 3]);
        assert_eq!(order(0..1, 60), [0, 1]);
        assert_eq!(order(58..60, 60), [58, 59, 57]);
        assert_eq!(order(0..0, 0), [0; 0]);
    }

    #[test]
    fn a_picture_has_a_point_for_each_of_the_screen() {
        assert_eq!([points(601., 1.), points(600.8, 1.25), points(386., 2.)], [601, 751, 772]);
        assert_eq!([points(40., 1.), points(1_000., 3.)], [320, 2_400], "the core draws none narrower or wider");
    }

    #[test]
    fn a_page_fits_the_width_or_the_pane() {
        let room = size(px(634.), px(834.));
        assert_eq!(fitted(1.5, room, false, 1.), size(px(600.), px(900.)));
        assert_eq!(fitted(1.6, room, true, 1.), size(px(500.), px(800.)));
        assert_eq!(fitted(0.5, room, true, 1.), size(px(600.), px(300.)), "it has the whole width already");
        assert_eq!(fitted(1., size(px(3_000.), px(900.)), false, 1.).width, px(WIDEST));
        assert_eq!(fitted(1., size(px(10.), px(10.)), true, 1.).width, px(NARROWEST));
    }

    #[test]
    fn the_farthest_pages_go_first() {
        assert_eq!(surplus((0..12).collect(), &(5..7), 60), [0; 0]);
        let mut far = surplus((0..15).collect(), &(10..12), 60);
        far.sort_unstable();
        assert_eq!(far, [0, 1, 2]);
        assert_eq!(surplus(vec![0, 30, 31], &(8..10), 10), [30, 31], "the document has become shorter");
        // A high pane shows more than are held otherwise, and none of them goes.
        assert_eq!(surplus((0..20).collect(), &(1..17), 60), [18, 19]);
    }

    #[test]
    fn the_reader_stays_at_the_page_and_the_place() {
        let (before, place) = (lines(60, 1_000.), Place { page: 30, part: 0.25 });
        assert_eq!(Place::of(&before, 30_250.), place);
        assert_eq!(place.top(&lines(40, 1_000.)), 30_250., "fewer pages, and this one among them");
        assert_eq!(place.top(&lines(60, 500.)), 15_125., "a narrower pane");
        assert_eq!(place.top(&lines(20, 1_000.)), 19_000., "the last one that is left");
        assert_eq!((Place::of(&[], 0.), place.top(&[])), (Place { page: 0, part: 0. }, 0.));
    }

    #[test]
    fn the_first_page_is_named_at_the_beginning_and_the_last_at_the_end() {
        let pages = lines(12, 200.);
        let at = |top| current(&pages, top, 900.);
        assert_eq!([at(0.), at(600.), at(750.), at(1_500.)], [0, 5, 6, 11], "between them it is the one in the middle");
        assert!((0..1_500).map(|top| at(top as f32)).is_sorted());
        assert_eq!(current(&lines(2, 200.), 0., 900.), 0, "both are seen");
        assert_eq!([0., 100., 200.].map(|top| current(&lines(2, 500.), top, 800.)), [0, 1, 1]);
        assert_eq!((seen(&pages, 0., 900.), seen(&pages, 400., 400.), seen(&[], 0., 900.)), (0..5, 2..4, 0..0));
    }
}
