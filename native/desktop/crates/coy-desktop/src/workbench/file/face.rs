//! How the document is drawn: the band with the file's name and what can be done, a line for what a person has to know, and the text, the
//! page, the picture, the pages or the comparison below it.

use std::borrow::Cow;

use gpui_kit::component::diff::{DiffMode, DiffSide};
use gpui_kit::component::input::{Cut, GutterStyle, Paste, SelectAll};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::{h_flex, v_flex};

use super::*;
use crate::fonts::{self, CodeText, Fonts};
use crate::transcript::markdown_text;
use crate::widgets::{self, Look, fact};
use crate::workbench::diff::{AsCode, TWO, viewer};
use crate::workbench::links;
use crate::workbench::side::{BAND, band_button};

type Act = fn(&mut FileDocument, &mut Window, &mut Context<FileDocument>);

impl FileDocument {
    pub(super) fn can_save(&self) -> bool {
        self.sheet.as_ref().is_some_and(Sheet::is_editable)
    }

    fn band(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, icon: Icon, label: SharedString, on: bool, act: Act| {
            let button = band_button(id, icon, label, app).on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)));
            button.when(on, |button| button.bg(app.hover).text_color(app.text)).into_any_element()
        };
        let with_keys = |label: &str| workbench::with_keys(t(cx, label), label);
        let name = self.path.name();
        let text = self.sheet.is_some() && self.face == Face::Text;
        let mut buttons = Vec::new();
        if self.can_save() && self.unsaved(cx) {
            buttons.push(button("save", Icon::new(Lucide::Save), with_keys("Save file"), false, Self::save));
        }
        if text {
            buttons.push(button("find", Icon::new(IconName::Search), with_keys("Find"), self.find.is_some(), |this, window, cx| match this.find {
                Some(_) => this.put_away(cx),
                None => this.find(false, window, cx),
            }));
        }
        if text && self.sheet.as_ref().is_some_and(|sheet| sheet.wrapping == Wrapping::AsChosen) {
            let wraps = self.wraps == Some(true);
            buttons.push(button("wrap", Icon::new(Lucide::TextWrap), t(cx, "Wrap long lines"), wraps, |this, window, cx| {
                this.set_wraps(this.wraps != Some(true), window, cx)
            }));
        }
        if self.face == Face::Picture && self.picture.as_ref().is_some_and(|picture| picture.read(cx).is_large()) {
            let whole = self.picture.as_ref().is_some_and(|picture| picture.read(cx).whole);
            // Each has a name of its own, or the one that the pointer rests on would keep the words of the other.
            let (id, icon, label) = if whole { ("fit", IconName::Minimize, "Fit to the pane") } else { ("whole", IconName::Maximize, "Actual size") };
            buttons.push(button(id, Icon::new(icon), t(cx, label), false, |this, _, cx| {
                if let Some(picture) = &this.picture {
                    picture.update(cx, |picture, cx| {
                        picture.whole = !picture.whole;
                        cx.notify();
                    });
                }
                cx.notify();
            }));
        }
        if let Some(pages) = self.shown_pages().filter(|pages| pages.read(cx).is_large()) {
            let whole = pages.read(cx).whole;
            let (id, icon, label) = if whole { ("width", IconName::Maximize, "Fit to width") } else { ("fit", IconName::Minimize, "Fit to the pane") };
            buttons.push(button(id, Icon::new(icon), t(cx, label), false, |this, _, cx| {
                if let Some(pages) = this.shown_pages() {
                    pages.update(cx, |pages, cx| pages.turn(cx));
                }
            }));
        }
        // The other way to look at it.
        let other = match self.face {
            Face::Text if self.sheet.is_some() && language::is_markdown(name) => Some((Icon::new(IconName::BookOpen), "Show as a page", Face::Page)),
            Face::Text if self.picture.is_some() => Some((Icon::new(Lucide::Image), "Show as a picture", Face::Picture)),
            Face::Text if self.pages.is_some() => Some((Icon::new(IconName::BookOpen), "Show as a page", Face::Pages)),
            Face::Picture if picture::is_drawn(name) => Some((Icon::new(Lucide::FileCode), "Show the text", Face::Text)),
            Face::Pages if pages::is_text(name) => Some((Icon::new(Lucide::FileCode), "Show the text", Face::Text)),
            Face::Page | Face::Difference => Some((Icon::new(Lucide::FileCode), "Show the text", Face::Text)),
            _ => None,
        };
        if let Some((icon, label, face)) = other {
            let button = band_button(("other-face", face as usize), icon, t(cx, label), app)
                .on_click(cx.listener(move |this, _, window, cx| this.show(face, window, cx)));
            buttons.push(button.into_any_element());
        }
        let parent = self.path.parent();
        let parent = (!parent.is_empty()).then(|| div().min_w_0().flex_shrink(1.).truncate().text_color(app.text_muted).child(format!("{parent}/")));
        // The name stays whole for longer than the way to it.
        let name = div().min_w(px(80.)).truncate().text_color(app.text).child(name.to_owned());
        h_flex()
            .h(px(BAND))
            .w_full()
            .flex_none()
            .pl(px(18.))
            .pr(px(8.))
            .gap(px(2.))
            .text_size(app.font_ui)
            .child(h_flex().flex_1().min_w_0().children(parent).child(name))
            .children(
                self.about(cx)
                    .map(|about| widgets::facts_at_end(about.into_iter().map(fact)).flex_none().px(px(8.)).text_size(app.font_meta).text_color(app.text_muted))
                    // The number of the page counts while one scrolls.
                    .map(|about| about.font_features(fonts::figures())),
            )
            .children(buttons)
    }

    /// What is unusual about it, in few characters.
    fn about(&self, cx: &App) -> Option<Vec<String>> {
        if self.face == Face::Picture {
            return self.picture.as_ref()?.read(cx).about().map(Vec::from);
        }
        if let Some(pages) = self.shown_pages() {
            return pages.read(cx).about().map(|about| vec![about]);
        }
        if self.saves_slowly {
            return Some(vec![format!("{}…", t(cx, "Saving"))]);
        }
        let sheet = self.sheet.as_ref()?;
        let encoding = match sheet.encoding.as_str() {
            "utf16le" | "utf16be" => Some("UTF-16"),
            "utf8bom" => Some("UTF-8 BOM"),
            _ => None,
        };
        let ends = match sheet.paper.ends {
            text::Ends::Lf => None,
            text::Ends::CrLf => Some("CRLF"),
            text::Ends::Mixed => Some("CRLF + LF"),
        };
        let words: Vec<_> = [encoding, ends].into_iter().flatten().map(str::to_owned).collect();
        (!words.is_empty()).then_some(words)
    }

    /// What a person has to know or to decide.
    fn bar(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sheet = self.sheet.as_ref().filter(|_| !matches!(self.face, Face::Picture | Face::Pages))?;
        let button = |id: &'static str, label: &str, act: Act| {
            let button = widgets::button(id, t(cx, label), Look::Plain, true, app);
            // The button goes away with what it was for, and the keys belong to the document again. A question gives them back to it, too.
            button
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus.focus(window, cx);
                    act(this, window, cx);
                }))
                .into_any_element()
        };
        let compares = self.face == Face::Difference;
        let detail = self.trouble.as_ref().filter(|_| !matches!(sheet.clash, Some(Clash::Text(_)))).and_then(Trouble::detail);
        let (words, buttons, urgent) = match (&sheet.clash, &self.trouble, sheet.read_only) {
            (Some(Clash::Text(_)), ..) => {
                let compare = (!compares).then(|| button("compare", "Compare", Self::compare));
                let ways = [button("theirs", "Use the version on disk", Self::ask_for_theirs), button("mine", "Keep my version", Self::keep_mine)];
                (t(cx, "The file was changed on disk while you were editing it."), compare.into_iter().chain(ways).collect(), true)
            }
            (Some(Clash::Other), trouble, _) => {
                let way = button("theirs", "Use the version on disk", Self::ask_for_theirs);
                let words = trouble.as_ref().map(|trouble| format!("{} {}", t(cx, "Couldn't save this file."), trouble.words(cx)).into());
                (words.unwrap_or_else(|| t(cx, "The file on disk is no longer a text file.")), vec![way], true)
            }
            (Some(Clash::Gone) | None, Some(trouble), _) => {
                let words = format!("{} {}", t(cx, "Couldn't save this file."), trouble.words(cx));
                (words.into(), vec![button("retry", "Try again", Self::save)], true)
            }
            (Some(Clash::Gone), None, _) => {
                let way = sheet.is_editable().then(|| button("again", "Save again", |this, window, cx| drop(this.write(window, cx))));
                (t(cx, "The file was removed from disk. What is open here is still there."), way.into_iter().collect(), true)
            }
            (None, None, _) if sheet.paper.is_cut() => {
                let words = "Read-only: this file has a line that is too long to be edited here. Only its beginning is shown, but you can copy all of it.";
                (t(cx, words), Vec::new(), false)
            }
            (None, None, Some(ReadOnly::Size)) => {
                (t(cx, "Read-only: this file is too long to be saved here, so it can be viewed but not edited."), Vec::new(), false)
            }
            (None, None, Some(ReadOnly::Encoding)) => {
                (t(cx, "Read-only: this file has invalid text encoding. Convert or repair it in an external editor to avoid data loss."), Vec::new(), false)
            }
            _ => return None,
        };
        let mark = urgent.then(|| Icon::new(IconName::TriangleAlert).size(px(14.)).flex_none().text_color(app.warning));
        let bar = h_flex()
            .w_full()
            .flex_none()
            .flex_wrap()
            .gap(px(8.))
            .px(px(18.))
            .py(px(6.))
            .bg(if urgent { app.warning_wash } else { app.surface_plate })
            .text_size(app.font_meta)
            .line_height(app.line_meta)
            .text_color(if urgent { app.text } else { app.text_muted })
            .child(
                h_flex()
                    .flex_1()
                    .min_w(px(220.))
                    .gap(px(8.))
                    .children(mark)
                    .child(v_flex().min_w_0().child(words).children(detail.map(|detail| div().text_color(app.text_muted).code_font(cx).child(detail)))),
            )
            .children((!buttons.is_empty()).then(|| h_flex().flex_wrap().gap(px(6.)).children(buttons)));
        Some(bar.into_any_element())
    }

    fn text(&self, sheet: &Sheet, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let gutter = GutterStyle::default().with_line_number_color(app.text_muted).with_active_line_number_color(app.text);
        let (editable, words) = (sheet.is_editable(), ["Cut", "Copy", "Paste", "Select all"].map(|label| t(cx, label)));
        let menu = move |menu: NativeMenu, _: &mut Window, _: &mut App| {
            let [cut, copy, paste, all] = words.clone();
            menu.menu_with_disabled(cut, !editable, Box::new(Cut))
                .menu(copy, Box::new(Copy))
                .menu_with_disabled(paste, !editable, Box::new(Paste))
                .separator()
                .menu(all, Box::new(SelectAll))
        };
        let editor = sheet.editor.clone();
        // A text from the clipboard of Windows ends its lines with two characters, and the file has its own ends.
        let paste = move |item: &ClipboardItem, window: &mut Window, cx: &mut App| {
            let Some(text) = item.text().filter(|text| text.contains("\r\n")) else { return false };
            editor.update(cx, |editor, cx| editor.replace(text.replace("\r\n", "\n"), window, cx));
            true
        };
        Editor::new(&sheet.editor)
            .readonly(!editable)
            .appearance(false)
            .bordered(false)
            .h(relative(1.))
            .code_font(cx)
            .text_size(even_size(app.font_code, cx))
            .line_height(line_height(cx))
            .gutter_style(gutter)
            .context_menu(menu)
            .on_paste(paste)
            .into_any_element()
    }

    fn page(&self, page: &Entity<TextViewState>, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let (folder, parent) = (self.folder.clone(), self.path.parent().to_owned());
        let page = markdown_text(page, cx).scrollable(true).on_link_click(move |link, event, window, cx| follow(&folder, &parent, link, event, window, cx));
        let this = cx.entity().downgrade();
        let page = page.image_source(move |address| {
            let (this, address) = (this.clone(), SharedString::from(address.to_string()));
            // It is asked while the page is laid out, when nobody has the document.
            ImageSource::Custom(Arc::new(move |_: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.picture_of_page(&address, cx)).ok().flatten()))
        });
        let page = div().size_full().max_w(px(820.)).text_size(app.font_reply).line_height(app.line_prose).text_color(app.text).child(page);
        h_flex().size_full().justify_center().items_start().px(px(28.)).child(page).into_any_element()
    }

    fn comparison(&self, difference: &Difference, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let state = &difference.state;
        let two = !BenchPrefs::get(cx).diff_in_one && difference.width >= px(TWO);
        let mode = if two { DiffMode::Split } else { DiffMode::Unified };
        if state.read(cx).mode() != mode {
            state.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        let this = cx.weak_entity();
        let measure = canvas(
            move |bounds, window, cx| {
                // While it is drawn it takes no wish to be drawn once more.
                window.defer(cx, move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(difference) = this.difference.as_mut().filter(|difference| difference.width != bounds.size.width) {
                            difference.width = bounds.size.width;
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        );
        let top = state.read(cx).top_visible_line(DiffSide::Modified).map(|top| (0, top.line()));
        let diff = viewer(state, app, cx).header_visible(false).span_highlights(difference.words.around(top, cx));
        div().size_full().child(measure.absolute().size_full()).child(AsCode::new(diff, cx)).into_any_element()
    }
}

/// The size of the code font at which its characters are so wide that many of them add up without rounding. The editor adds up a few hundred
/// to find out whether they all have one width, and allows a hundredth of a point. At 13 points it misses that by a thousandth, and from then
/// on lays out every long line as a whole and each line that it wraps, which takes seconds in a file of a megabyte.
fn even_size(size: Pixels, cx: &App) -> Pixels {
    let (text, font) = (cx.text_system(), font(Fonts::global(cx).code.clone()));
    text.ch_advance(text.resolve_font(&font), px(1.)).map_or(size, |one| px(even(size.into(), one.into())))
}

/// `size`, or the nearest one at which a character that takes the part `one` of it is a number of sixteenths wide.
fn even(size: f32, one: f32) -> f32 {
    let wide = (size * one * 16.).round() / 16.;
    if wide > 0. { wide / one } else { size }
}

fn follow(folder: &Folder, parent: &str, link: &str, event: &ClickEvent, window: &mut Window, cx: &mut App) {
    if let Some(link) = meant(folder.path(), parent, link) {
        links::follow(&link, event, window, cx);
    }
}

/// Where a link of a page leads. A way is meant from the file on that it stands in, or from the top of the project when it begins with a slash; an
/// address stays as it is, and that of a file (`file://`) opens in the pane, too. `None` for a place in the page itself.
fn meant<'a>(top: &str, parent: &str, link: &'a str) -> Option<Cow<'a, str>> {
    if link.is_empty() || link.starts_with(['#', '?']) {
        return None;
    }
    let scheme = link.split_once(':').is_some_and(|(scheme, _)| !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-".contains(c)));
    if link.starts_with("//") || scheme {
        return Some(Cow::Borrowed(link));
    }
    let top = top.trim_end_matches(['/', '\\']);
    Some(Cow::Owned(match link.strip_prefix('/') {
        Some(from_top) => format!("{top}/{from_top}"),
        None if parent.is_empty() => format!("{top}/{link}"),
        // The page lies elsewhere.
        None if parent.starts_with('/') || cfg!(windows) && parent.as_bytes().get(1) == Some(&b':') => format!("{parent}/{link}"),
        None => format!("{top}/{parent}/{link}"),
    }))
}

impl Render for FileDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let says = |words| side::says(words, None, &app).px(px(18.)).into_any_element();
        let body = match (self.face, &self.shows) {
            (Face::Picture, _) => self.picture.clone().map(IntoElement::into_any_element),
            (Face::Pages, _) => self.shown_pages().map(IntoElement::into_any_element),
            (_, Shows::Binary) => Some(says(t(cx, "Binary file — in-app editing is unavailable."))),
            (_, Shows::TooLarge) => Some(says(t(cx, "File exceeds the 10 MB in-app viewing cap."))),
            (_, Shows::Failed(trouble)) => Some(says(trouble.words(cx))),
            (_, Shows::Reading) if self.core.is_none() => Some(says(t(cx, "Not connected"))),
            (_, Shows::Reading) => self.slow.then(|| says(t(cx, "Loading…"))),
            (Face::Page, Shows::Text) => self.page.clone().map(|page| self.page(&page, &app, cx)),
            (Face::Difference, Shows::Text) => self.difference.as_ref().map(|difference| self.comparison(difference, &app, cx)),
            (Face::Text, Shows::Text) => self.sheet.as_ref().map(|sheet| self.text(sheet, &app, cx)),
        };
        let over = |field: AnyElement| h_flex().absolute().top(px(6.)).left(px(18.)).right(px(18.)).justify_end().child(field);
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .capture_action(cx.listener(Self::copy))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &GoToLine, window, cx| this.ask_for_line(window, cx)))
            .on_action(cx.listener(|this, _: &keys::Find, window, cx| this.find(false, window, cx)))
            // The editor's own keys for it, which it leaves to whoever is around it.
            .on_action(cx.listener(|this, _: &Search, window, cx| this.find(false, window, cx)))
            .on_action(cx.listener(|this, _: &Replace, window, cx| this.find(true, window, cx)))
            .child(self.band(&app, cx))
            .children(self.bar(&app, cx))
            .children(self.find.as_ref().map(|(find, _)| find.clone()))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .children(body)
                    .children(self.go_to.as_ref().map(|(go_to, _)| over(go_to.clone().into_any_element()))),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    /// As the editor does it (`CellWidths::detect` of the Kit).
    #[test]
    fn many_characters_add_up_at_an_even_size() {
        let off = |size: f32| {
            let wide = size * 0.6;
            let (sum, worst) = (0..=380).fold((0_f32, 0_f32), |(sum, worst), at| (sum + wide, worst.max((sum - wide * at as f32).abs())));
            assert!(sum > 0.);
            worst
        };
        assert!(off(13.) > 0.01, "the editor's own check would do");
        for size in 9..=32 {
            let even = even(size as f32, 0.6);
            assert!(off(even) < 0.001 && (even - size as f32).abs() < 0.06, "{size} {even} {}", off(even));
        }
        assert_eq!(even(13., 0.), 13.);
    }

    #[test]
    fn a_link_of_a_page_is_meant_from_its_file_on() {
        let from = |parent, link| meant("/w/demo/", parent, link);
        assert_eq!(from("docs", "../src/main.rs#L12").as_deref(), Some("/w/demo/docs/../src/main.rs#L12"));
        assert_eq!((from("", "a%20b.md").as_deref(), from("docs/deep", "/README.md").as_deref()), (Some("/w/demo/a%20b.md"), Some("/w/demo/README.md")));
        assert_eq!(from("", "src/a.rs:12").as_deref(), Some("/w/demo/src/a.rs:12"));
        assert_eq!(from("/etc/app", "more.md").as_deref(), Some("/etc/app/more.md"), "the page lies elsewhere");
        assert_eq!([from("docs", "#install"), from("", "?x"), from("", "")], [const { None }; 3]);
    }

    /// The system would open a program that a `file://` link names, and the pane shows the file.
    #[test]
    fn an_address_goes_on_as_it_is() {
        for link in ["https://example.com", "mailto:a@b.c", "//cdn/x", "file:///etc/app/more.md"] {
            assert_eq!(meant("/w/demo", "docs", link).as_deref(), Some(link));
        }
    }
}
