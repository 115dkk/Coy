//! How a diff looks: a head that says what it is of and goes from change to change, the viewer of the Kit below it, and in the viewer the
//! heads of the files, the bands over the hunks and what stands in place of lines. Over it all hangs the button for lines that are selected.

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::diff::{Diff, DiffDecoration, DiffFile, DiffHunkSeparator, DiffLineRange, DiffMode, DiffSide, DiffState};
use gpui_kit::component::input::Copy;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::super::became::Became;
use super::super::changes_view::{counts, when};
use super::super::side::{self, BAND, band_button, reachable, small_button};
use super::super::{BenchPrefs, with_keys};
use super::conflict::Keep;
use super::patch::{Band, Side};
use super::sheet::Note;
use super::source::{Change, What};
use super::{AskAboutThis, DiffDocument, LINES, NOT_TEXT, NextChange, PreviousChange, Told};
use crate::fonts;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets;

/// Two columns need this much room.
pub(in crate::workbench) const TWO: f32 = 760.;
/// The band over a hunk, without its two hairlines.
const STRIP: f32 = 28.;
/// A line of the list of files, and how many are seen at once.
const LINE: f32 = 28.;
const SEEN: usize = 12;

impl DiffDocument {
    fn washes(&self, app: &AppTheme) -> Vec<DiffDecoration> {
        let mut washes = Vec::new();
        for change in &self.read.changes {
            let What::Conflict(_, conflicts) = &change.what else { continue };
            for conflict in conflicts {
                let mut wash = |lines: &std::ops::Range<usize>, ink: Hsla| {
                    if !lines.is_empty() {
                        let range = DiffLineRange::new(change.name.clone(), DiffSide::Modified, lines.start + 1, lines.end);
                        washes.push(DiffDecoration::new(range).with_background(ink.opacity(0.14)));
                    }
                };
                wash(&conflict.ours, app.success);
                wash(&conflict.theirs, app.accent_ink);
            }
        }
        washes
    }

    fn note(&self, note: &Note, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        // The viewer gives every annotation a margin, which a band does not have.
        let strip = h_flex().mx(rems(-0.75)).my(rems(-0.75)).h(px(STRIP)).px(px(8.)).gap(px(6.)).text_size(app.font_meta).text_color(app.text_muted);
        match note {
            Note::Unended => strip.child(t(cx, "The file ends here without a line break.")).into_any_element(),
            Note::Band { file, band, half } => {
                // Without a head, what stands over the first line is as wide as the longest line, and its buttons would be out of sight.
                let strip = if band.under.is_none() && !self.has_heads() { strip.w(self.bounds.size.width) } else { strip };
                let words = (*half != Some(Side::New)).then(|| self.band_words(*file, band, app, cx));
                let buttons = (*half != Some(Side::Old)).then(|| self.hunk_buttons(*file, band.gap, app, cx));
                strip.children(words).child(div().flex_1()).children(buttons).into_any_element()
            }
            Note::Conflict { file, conflict, of } => {
                let (file, conflict) = (*file, *conflict);
                let place = t_with(cx, "Conflict {{number}} of {{count}}", &[("number", Arg::Int(conflict as i64 + 1)), ("count", Arg::Int(*of as i64))]);
                let way = |id: &'static str, label: &str, keep: Keep| {
                    let whole = t(cx, label);
                    // They are long in some languages, and all three are to be seen in a narrow pane.
                    word_button(of_part(id, file, conflict), whole.clone(), self.doing.is_none(), app)
                        .flex_shrink(1.)
                        .min_w_0()
                        .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
                        .on_click(cx.listener(move |this, _, _, cx| this.settle(file, conflict, keep, cx)))
                };
                let ways = [
                    way("upper", "Use the upper part", Keep::Ours),
                    way("lower", "Use the lower part", Keep::Theirs),
                    way("both", "Use both parts", Keep::Both),
                ];
                // The number gives way before the buttons.
                let mut place = div().min_w_0().truncate().text_color(app.text).child(place);
                place.style().flex_shrink = Some(100.);
                strip.child(place).child(div().flex_1()).children(ways).into_any_element()
            }
        }
    }

    /// How many lines are hidden, which opens them, and the function that the hunk is in.
    fn band_words(&self, file: usize, band: &Band, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let count = if band.is_rest() { 1 } else { band.hidden.len() };
        let gap = band.gap;
        let hidden = (count > 0).then(|| {
            let words = match count {
                _ if band.is_rest() => t(cx, "Rest of the file"),
                1 => t(cx, "1 unmodified line"),
                count => t_with(cx, "{{count}} unmodified lines", &[("count", Arg::Int(count as i64))]),
            };
            let label = t(cx, "Show these lines");
            reachable(h_flex().id(of_part("gap", file, gap)), app)
                .h(px(24.))
                .px(px(6.))
                .gap(px(6.))
                .flex_none()
                .rounded(app.radius_md)
                .cursor_pointer()
                .hover(|style| style.bg(app.hover).text_color(app.text))
                .child(Icon::new(Lucide::UnfoldVertical).size(px(13.)))
                .child(words)
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.open_gap(file, gap, cx)))
        });
        let scope = match self.read.changes.get(file).map(|change| &change.what) {
            Some(What::Lines(section)) => section.hunks.get(gap).map(|hunk| hunk.scope.clone()).filter(|scope| !scope.is_empty()),
            _ => None,
        };
        let scope = scope.map(|scope| div().min_w_0().truncate().font_family(fonts::Fonts::global(cx).code.clone()).child(scope));
        h_flex().min_w_0().gap(px(6.)).children(hidden).children(scope).into_any_element()
    }

    fn hunk_buttons(&self, file: usize, hunk: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let line = h_flex().flex_none().gap(px(2.));
        let there = matches!(self.read.changes.get(file).map(|change| &change.what), Some(What::Lines(section)) if hunk < section.hunks.len());
        let (Some(staged), true) = (self.staged(), there) else { return line.into_any_element() };
        let text = !self.sheet.whole_only.contains(&(file, hunk));
        let enabled = text && self.doing.is_none();
        let button = |id: &str, icon: Icon, label: &str| {
            reachable(small_button(of_part(id, file, hunk), icon, t(cx, if text { label } else { NOT_TEXT }), enabled, app), app)
        };
        let stage = if staged { ("Unstage this part", IconName::Minus) } else { ("Stage this part", IconName::Plus) };
        let stage = button("stage-hunk", stage.1.into(), stage.0);
        let discard = (!staged).then(|| button("discard-hunk", Lucide::Undo2.into(), "Discard this part"));
        let stage = stage.on_click(cx.listener(move |this, _, _, cx| this.stage_hunk(file, hunk, cx)));
        let discard = discard.map(|button| button.on_click(cx.listener(move |this, _, window, cx| this.discard_hunk(file, hunk, window, cx))));
        line.children(discard).child(stage).into_any_element()
    }

    /// The buttons for a whole file: in its head, or in that of a diff of one.
    fn file_buttons(&self, file: usize, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(change) = self.read.changes.get(file) else { return Vec::new() };
        let enabled = self.doing.is_none();
        let gone = change.became == Became::Deleted;
        let open = (!gone).then(|| {
            reachable(small_button(("open-file", file), IconName::FileText, t(cx, "Open file"), true, app), app)
                .on_click(cx.listener(move |this, _, window, cx| this.open_file(file, None, window, cx)))
                .into_any_element()
        });
        let Some(staged) = self.staged().filter(|_| self.git_file(file).is_some()) else { return open.into_iter().collect() };
        if let What::Conflict(_, conflicts) = &change.what {
            let resolved = conflicts.is_empty();
            let done = word_button(("resolved", file), t(cx, "Mark as resolved"), enabled && resolved, app)
                .when(enabled && resolved, |button| button.on_click(cx.listener(move |this, _, _, cx| this.stage(file, cx))));
            return open.into_iter().chain([done.into_any_element()]).collect();
        }
        let discard = (!staged).then(|| {
            reachable(small_button(("discard-file", file), Lucide::Undo2, t(cx, "Discard changes…"), enabled, app), app)
                .on_click(cx.listener(move |this, _, window, cx| this.discard(file, window, cx)))
                .into_any_element()
        });
        let (icon, label) = if staged { (IconName::Minus, "Unstage") } else { (IconName::Plus, "Stage") };
        let stage = reachable(small_button(("stage-file", file), icon, t(cx, label), enabled, app), app)
            .on_click(cx.listener(move |this, _, _, cx| this.stage(file, cx)))
            .into_any_element();
        open.into_iter().chain(discard).chain([stage]).collect()
    }

    /// The name of a file with its folder and what became of it.
    fn file_words(&self, file: usize, app: &AppTheme, cx: &App) -> Div {
        let (Some(change), Some(path)) = (self.read.changes.get(file), self.paths.get(file)) else { return div() };
        let old = change.old_name.as_ref().map(|old| old.rsplit('/').next().unwrap_or(old));
        let name = match old {
            Some(old) if old != path.name() => format!("{old} → {}", path.name()),
            _ => path.name().to_owned(),
        };
        let undone = change.undone.then(|| div().flex_none().text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "Undone")));
        let mut folder = div().min_w_0().truncate().text_color(app.text_muted).child(path.parent().to_owned());
        folder.style().flex_shrink = Some(100.);
        h_flex()
            .min_w_0()
            .gap(px(8.))
            .text_size(app.font_ui)
            .child(change.became.mark("became", app, cx))
            .child(div().min_w_0().truncate().text_color(app.text).when(change.undone, |name| name.line_through()).child(name))
            .child(folder)
            .child(counts((change.counts.0 as u64, change.counts.1 as u64), app))
            .children(undone)
    }

    /// What stands in place of the lines of a file that has none to show.
    fn no_lines(&mut self, file: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(change) = self.read.changes.get(file).cloned() else { return Empty.into_any_element() };
        // The viewer takes what it is given for as wide as the lines, of which there are none.
        let words =
            |words: SharedString| div().w(self.bounds.size.width).px(px(18.)).py(px(12.)).text_size(app.font_ui).text_color(app.text_muted).child(words);
        let line = match &change.what {
            What::Picture => return self.pictures(file, &change, app, cx),
            What::Binary => t(cx, "Binary file. Its changes cannot be shown."),
            What::TooLarge => t(cx, "This change is too large to display here."),
            What::Empty => t(cx, "The file is empty."),
            What::Failed(trouble) => trouble.words(cx),
            What::Conflict(..) => t(cx, "One side deleted this file, and the other changed it."),
            _ => match &change.modes {
                Some((old, new)) => {
                    t_with(cx, "Its file mode changed from {{old}} to {{new}}. No line changed.", &[("old", Arg::Str(old)), ("new", Arg::Str(new))])
                }
                None if change.old_name.is_some() => t(cx, "Only its name changed."),
                None => t(cx, "There are no lines to show for it."),
            },
        };
        words(line).into_any_element()
    }

    /// The picture as it is now. The core gives the earlier one as text alone, in which a picture does not survive.
    fn pictures(&mut self, file: usize, change: &Change, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(path) = self.paths.get(file).cloned() else { return Empty.into_any_element() };
        // What is on the disk is what the diff is of only when nothing came after it.
        let is_it = match self.staged() {
            Some(false) => true,
            Some(true) => self.git_file(file).is_some_and(|listed| !listed.file.is_unstaged()),
            None => false,
        };
        let shown = (is_it && change.became != Became::Deleted).then(|| self.picture(&path, cx)).flatten();
        let words = match (change.became, shown.is_some()) {
            (Became::New | Became::Added, _) => "A new picture.",
            (Became::Deleted, _) => "The picture was deleted.",
            (_, true) => "This is the picture as it is now. The earlier one cannot be shown.",
            _ => "The picture changed. It cannot be shown as it was then.",
        };
        let plate = shown.map(|picture| {
            div()
                .p(px(12.))
                .rounded(app.radius_lg)
                .border_1()
                .border_color(app.border_muted)
                .bg(app.bg_layer_1)
                .child(img(picture).max_w(px(480.)).max_h(px(360.)).object_fit(ObjectFit::ScaleDown))
        });
        v_flex()
            .w(self.bounds.size.width)
            .items_start()
            .gap(px(12.))
            .px(px(18.))
            .py(px(12.))
            .text_size(app.font_ui)
            .text_color(app.text_muted)
            .child(t(cx, words))
            .children(plate)
            .into_any_element()
    }

    /// The files of the diff, each a way to its head.
    fn file_list(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let count = self.read.changes.len();
        let words = match count + self.read.left_out {
            1 => t(cx, "1 file changed"),
            count => t_with(cx, "{{count}} files changed", &[("count", Arg::Int(count as i64))]),
        };
        let trigger = gpui_kit::component::button::Button::new("files").h(px(28.)).px(px(8.));
        let trigger = gpui_kit::component::button::ButtonVariants::ghost(trigger).child(
            h_flex()
                .gap(px(6.))
                .text_size(app.font_ui)
                .text_color(app.text)
                .child(words)
                .child(Icon::new(IconName::ChevronDown).size(px(12.)).text_color(app.icon_muted)),
        );
        let theme = app.clone();
        let lines = move |this: &mut Self, range: std::ops::Range<usize>, _: &mut Window, cx: &mut Context<Self>| {
            let line = |file: usize| {
                h_flex()
                    .id(("to-file", file))
                    .w_full()
                    .h(px(LINE))
                    .px(px(8.))
                    .rounded(theme.radius_md)
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.hover))
                    .child(this.file_words(file, &theme, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.files_open = false;
                        if let Some(name) = this.sheet.files.get(file).map(|file| file.path().clone()) {
                            this.gone_to = None;
                            this.state.update(cx, |state, cx| state.scroll_to_file(&name, cx));
                        }
                        cx.notify();
                    }))
            };
            range.map(line).collect::<Vec<_>>()
        };
        let open = self.files_open;
        Popover::new("file-list")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.files_open = *open;
                cx.notify();
            }))
            .trigger(trigger)
            .when(open, |popover| {
                popover.child(div().w(px(420.)).child(uniform_list("file-lines", count, cx.processor(lines)).h(px(count.min(SEEN) as f32 * LINE))))
            })
    }

    fn head(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let one = !self.has_heads();
        let files = &self.read.changes;
        let words = if one && !files.is_empty() {
            self.file_words(0, app, cx).into_any_element()
        } else if files.is_empty() {
            Empty.into_any_element()
        } else {
            let sum = files.iter().fold((0, 0), |sum, change| (sum.0 + change.counts.0 as u64, sum.1 + change.counts.1 as u64));
            // The lines of files that were not read are not known, and a sum of the others would pass for all of them.
            let sum = (self.read.left_out == 0).then(|| counts(sum, app));
            h_flex().min_w_0().gap(px(6.)).child(self.file_list(app, cx)).children(sum).into_any_element()
        };
        let two = self.state.read(cx).mode() == DiffMode::Split;
        let wide = self.bounds.size.width >= px(TWO);
        let changes = !self.sheet.changes.is_empty();
        let go = |id: &'static str, icon: IconName, label: &str, forward: bool| {
            band_button(id, icon, with_keys(t(cx, label), label), app).on_click(cx.listener(move |this, _, _, cx| this.step(forward, cx)))
        };
        let columns = (wide && changes).then(|| {
            let label = if two { "Show in one column" } else { "Side by side" };
            band_button("columns", Lucide::Columns2, t(cx, label), app).when(two, |button| button.bg(app.pressed).text_color(app.text)).on_click(cx.listener(
                |_, _, _, cx| {
                    BenchPrefs::update(cx, |prefs| prefs.diff_in_one = !prefs.diff_in_one);
                    cx.notify();
                },
            ))
        });
        let buttons = h_flex()
            .flex_none()
            .gap(px(2.))
            .when(changes, |line| {
                line.child(go("previous", IconName::ArrowUp, "Previous change", false)).child(go("next", IconName::ArrowDown, "Next change", true))
            })
            .children(columns)
            .when(one, |line| line.children(self.file_buttons(0, app, cx)));
        let bar = h_flex().w_full().h(px(BAND)).flex_none().pl(px(18.)).pr(px(8.)).gap(px(8.)).child(div().flex_1().min_w_0().child(words)).child(buttons);
        v_flex().w_full().flex_none().children(self.about(app, cx)).child(bar)
    }

    /// Whose commit it is.
    fn about(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let about = self.read.about.as_ref()?;
        let line = [about.author.clone(), when(&about.authored_at, cx).map(|when| when.full).unwrap_or_default(), about.short_hash.clone()];
        let line = line.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        let head = v_flex().px(px(18.)).pt(px(6.)).gap(px(2.));
        let subject = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(about.subject.clone());
        Some(head.child(subject).child(div().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(line)))
    }

    /// The button for the lines that are selected, where the pointer was let go.
    fn ask_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chosen = self.chosen.as_ref()?;
        let button = h_flex()
            .id("ask")
            .occlude()
            .h(px(30.))
            .px(px(10.))
            .gap(px(6.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(app.border)
            .bg(app.popup_bg)
            .shadow_md()
            .cursor_pointer()
            .text_size(app.font_ui)
            .text_color(app.text)
            .hover(|style| style.bg(app.bg_layer_1))
            .child(Icon::new(Lucide::MessageSquareQuote).size(px(14.)).text_color(app.accent_ink))
            .child(t(cx, "Ask about this"))
            .on_click(cx.listener(|this, _, window, cx| this.ask_about(window, cx)));
        let layer = div().absolute();
        Some(match chosen.place {
            Some(place) => {
                let (at, size) = (place - self.bounds.origin, self.bounds.size);
                // Below the pointer, and above it where there is no room.
                let top = if at.y + px(48.) > size.height { at.y - px(42.) } else { at.y + px(12.) };
                layer.left(at.x.min(size.width - px(200.)).max(px(8.))).top(top.max(px(8.))).child(button).into_any_element()
            }
            None => layer.bottom(px(14.)).left_0().right_0().child(h_flex().justify_center().child(button)).into_any_element(),
        })
    }

    fn body(&mut self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let two = self.in_two(cx);
        let mode = if two { DiffMode::Split } else { DiffMode::Unified };
        if self.state.read(cx).mode() != mode {
            self.state.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        let hung = &self.sheet.hung[usize::from(two)];
        let top = self.top(cx).and_then(|top| self.sheet.spot(&top));
        let (annotations, notes) = (hung.around(top), hung.notes.clone());
        let this = cx.weak_entity();
        let of = |this: &WeakEntity<Self>, name: &str, cx: &App| this.upgrade().and_then(|this| this.read(cx).sheet.file(name));
        let viewer = viewer(&self.state, app, cx)
            .header_visible(self.has_heads())
            .span_highlights(self.sheet.words.around(top, cx))
            .annotations(annotations)
            .decorations(self.washes(app))
            .render_annotation({
                let (this, app) = (this.clone(), app.clone());
                move |annotation, _, cx| {
                    let note = notes.get(annotation.id()).cloned();
                    let drawn = note.and_then(|note| this.update(cx, |this, cx| this.note(&note, &app, cx)).ok());
                    drawn.map_or_else(|| Empty.into_any_element(), |drawn| prose(drawn, cx))
                }
            })
            .render_header({
                let (this, app) = (this.clone(), app.clone());
                move |file: &DiffFile, _, cx| {
                    let Some(at) = of(&this, file.path(), cx) else { return Empty.into_any_element() };
                    let head = this.update(cx, |this, cx| {
                        let buttons = this.file_buttons(at, &app, cx);
                        h_flex().w_full().h(px(26.)).gap(px(8.)).child(div().flex_1().min_w_0().child(this.file_words(at, &app, cx))).children(buttons)
                    });
                    head.map_or_else(|_| Empty.into_any_element(), |head| prose(head, cx))
                }
            })
            .notice({
                let (this, app) = (this.clone(), app.clone());
                move |file: &DiffFile, _, cx| {
                    let at = of(&this, file.path(), cx)?;
                    this.update(cx, |this, cx| this.no_lines(at, &app, cx)).ok().map(|words| prose(words, cx))
                }
            })
            .on_line_hover(move |line, _, cx| {
                // The last one is kept: a drag may end beside the lines.
                if let Some(line) = line.cloned() {
                    let _ = this.update(cx, |this, _| this.pointer = Some(line));
                }
            });
        let chosen = cx.weak_entity();
        let menu = move |menu: gpui_kit::component::menu::PopupMenu, _: &mut Window, cx: &mut Context<gpui_kit::component::menu::PopupMenu>| {
            let Some(document) = chosen.upgrade() else { return menu };
            let (has, line) = (document.read(cx).chosen.is_some(), document.read(cx).pointer.clone());
            let file = line.as_ref().and_then(|line| document.read(cx).sheet.file(line.path()));
            let (asks, opens) = (chosen.clone(), chosen.clone());
            menu.item(PopupMenuItem::new(t(cx, "Copy")).disabled(!has).action(Box::new(Copy)))
                .item(PopupMenuItem::new(t(cx, "Ask about this")).disabled(!has).on_click(move |_, window, cx| {
                    let _ = asks.update(cx, |this, cx| this.ask_about(window, cx));
                }))
                .separator()
                .item(PopupMenuItem::new(t(cx, "Open file")).disabled(file.is_none()).on_click(move |_, window, cx| {
                    let line = line.as_ref().filter(|line| line.side() == DiffSide::Modified).map(|line| line.line());
                    if let (Some(document), Some(file)) = (opens.upgrade(), file) {
                        document.update(cx, |document, cx| document.open_file(file, line, window, cx));
                    }
                }))
        };
        let body = div()
            .id("lines")
            .size_full()
            .capture_action(cx.listener(Self::copy))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left {
                    this.pressed = this.pointer.clone();
                    this.unchoose(cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|_, event: &MouseUpEvent, window, cx| let_go_soon(event.position, window, cx)))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    if this.pressed.is_some() {
                        let_go_soon(event.position, window, cx);
                    }
                }),
            )
            .child(AsCode::new(viewer, cx))
            .context_menu(menu);
        div().relative().size_full().child(body).children(self.ask_button(app, cx)).into_any_element()
    }

    /// What there is in place of a diff.
    fn instead(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mut again = None;
        let words = match &self.told {
            _ if !self.read.changes.is_empty() && !matches!(self.told, Told::Lost) => return None,
            _ if self.core.is_none() => t(cx, "Not connected"),
            Told::Reading => t(cx, "Loading…"),
            Told::Failed(trouble) => trouble.words(cx),
            Told::Lost => {
                let label = t(cx, "Try again");
                again = Some(widgets::button("again", label, widgets::Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| {
                    this.told = Told::Reading;
                    this.read(cx);
                    cx.notify();
                })));
                t(cx, "The connection was lost while this was loading. It may be too large to show.")
            }
            Told::Known => match (self.read.says, self.staged()) {
                (Some(says), _) => t(cx, says),
                (None, Some(true)) => t(cx, "No staged changes."),
                (None, Some(false)) => t(cx, "No unstaged changes."),
                (None, None) => t(cx, "No file changes in this commit."),
            },
        };
        Some(div().px(px(18.)).child(side::says(words, again.map(IntoElement::into_any_element), app)).into_any_element())
    }
}

/// The viewer of the Kit as it is dressed here, for a diff and for the comparison of a file with the disk. Draw it in [`AsCode`].
pub(in crate::workbench) fn viewer(state: &Entity<DiffState>, app: &AppTheme, cx: &App) -> Diff {
    let viewer = Diff::new(state).size_full().border_0().bg(app.sheet).hunk_separator(DiffHunkSeparator::Simple);
    viewer.soft_wrap(BenchPrefs::get(cx).soft_wrap)
}

/// Draws the viewer as code. It takes the size of its text as a part of the interface's, which is 14 px here, and so would draw code smaller
/// than a file shows it: within this the interface has the 16 px that the viewer reckons with. Of the font it knows the name alone, and
/// not the weight and the ligatures that a file has.
pub(in crate::workbench) struct AsCode {
    viewer: AnyElement,
    font: TextStyleRefinement,
}

impl AsCode {
    const REM: Pixels = px(16.);

    pub(in crate::workbench) fn new(viewer: impl IntoElement, cx: &App) -> AsCode {
        let mut style = StyleRefinement::default();
        fonts::code_style(&mut style, cx);
        AsCode { viewer: viewer.into_any_element(), font: style.text }
    }

    fn within<R>(&mut self, window: &mut Window, draw: impl FnOnce(&mut AnyElement, &mut Window) -> R) -> R {
        let (viewer, font) = (&mut self.viewer, self.font.clone());
        window.with_rem_size(Some(Self::REM), |window| window.with_text_style(Some(font), |window| draw(viewer, window)))
    }
}

/// What stands among the lines and is no code.
fn prose(content: impl IntoElement, cx: &App) -> AnyElement {
    let mut frame = div().w_full();
    fonts::prose_style(frame.style(), cx);
    frame.child(content).into_any_element()
}

impl Element for AsCode {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.within(window, |viewer, window| viewer.request_layout(window, cx)), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        self.within(window, |viewer, window| {
            viewer.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(window, |viewer, window| viewer.paint(window, cx));
    }
}

/// The selection ends with the same event, after the listeners of what lies over the lines.
fn let_go_soon(at: Point<Pixels>, window: &mut Window, cx: &mut Context<DiffDocument>) {
    cx.defer_in(window, move |this, _, cx| this.let_go(at, cx));
}

/// The id of something that stands at a part of a file.
fn of_part(name: &str, file: usize, part: usize) -> ElementId {
    ElementId::NamedInteger(format!("{name}-{file}").into(), part as u64)
}

/// A small button with a word.
fn word_button(id: impl Into<ElementId>, label: SharedString, enabled: bool, app: &AppTheme) -> Stateful<Div> {
    let button = reachable(h_flex().id(id), app).h(px(24.)).px(px(8.)).flex_none().rounded(app.radius_md);
    let button = button.text_size(app.font_meta).text_color(app.text).child(div().min_w_0().truncate().child(label));
    if enabled { button.bg(app.hover).cursor_pointer().hover(|style| style.bg(app.pressed)) } else { button.opacity(0.5) }
}

impl Render for DiffDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let instead = self.instead(&app, cx);
        let is_empty = instead.is_some();
        let viewer = instead.is_none();
        let body = instead.unwrap_or_else(|| self.body(&app, cx));
        let trouble = self.trouble.clone().map(|(words, detail)| {
            let close = cx.listener(|this, _: &ClickEvent, _, cx| {
                this.trouble = None;
                cx.notify();
            });
            div().w_full().flex_none().px(px(12.)).pb(px(8.)).child(side::trouble(words, detail, None, close, &app, cx))
        });
        // What was read before stays to be seen, and is not what there is now.
        let failed = if let (Told::Failed(trouble), false) = (&self.told, is_empty) { Some(trouble.words(cx)) } else { None };
        let failed = failed.map(|words| div().w_full().flex_none().px(px(12.)).pb(px(8.)).child(widgets::error_notice(words, None, &app)));
        let left_out = (self.read.left_out > 0).then(|| {
            let words = t_with(cx, "{{count}} more files are not shown.", &[("count", Arg::Int(self.read.left_out as i64))]);
            div().flex_none().px(px(18.)).py(px(6.)).border_t_1().border_color(app.border_muted).child(widgets::muted(words, &app))
        });
        let this = cx.weak_entity();
        let first = viewer && !std::mem::replace(&mut self.viewer_drawn, true);
        let measure = canvas(
            move |bounds, window, cx| {
                let was = this.update(cx, |this, _| std::mem::replace(&mut this.bounds, bounds).size.width);
                if first || was.is_ok_and(|was| was != bounds.size.width) {
                    // The number of columns and the width of a notice follow from it. While a window is drawn it takes no wish for another go.
                    let this = this.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        );
        v_flex()
            .when(is_empty, |frame| frame.track_focus(&self.focus))
            .size_full()
            .key_context(LINES)
            .on_action(cx.listener(|this, _: &NextChange, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousChange, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &AskAboutThis, window, cx| {
                // In the viewer stand buttons too, and Enter presses the one that has the focus.
                if this.chosen.is_some() && this.state.read(cx).focus_handle(cx).is_focused(window) {
                    this.ask_about(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .child(self.head(&app, cx))
            .children(failed)
            .children(trouble)
            .child(div().relative().flex_1().min_h_0().w_full().child(measure.absolute().size_full()).child(body))
            .children(left_out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CHANGED, NOT_TEXT, TOO_LARGE};

    /// They are chosen by what they stand for, so the look through the sources does not find them.
    #[test]
    fn the_words_that_are_chosen_are_in_the_catalogs() {
        let strings = coy_i18n::Strings::new(coy_i18n::Locale::Ko);
        let keys = [
            "Unstage this part",
            "Stage this part",
            "Discard this part",
            "A new picture.",
            "The picture was deleted.",
            "This is the picture as it is now. The earlier one cannot be shown.",
            "The picture changed. It cannot be shown as it was then.",
            "Show in one column",
            "Side by side",
            "Use the upper part",
            "Use the lower part",
            "Use both parts",
            "Previous change",
            "Next change",
            CHANGED,
            NOT_TEXT,
            TOO_LARGE,
            "What this turn changed is no longer kept.",
            "This turn changed no files.",
        ];
        let english: Vec<_> = keys.iter().filter(|key| strings.t(key) == **key).collect();
        assert!(english.is_empty(), "{english:?}");
    }
}
