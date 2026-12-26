//! The form for a new pull request, as a document of the branch that it is for. What is known is filled in: the branch that others go into, the
//! subject of the last commit as the title, and the project's own template as the description. A branch that is not on GitHub yet, or lacks
//! commits there, is pushed first, with the push of the view of the changes.

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;

use super::super::changes_view::git::Git;
use super::super::changes_view::model::{Commit, PAGE};
use super::super::document::{AnyDocument, Closing, Document, DocumentEvent, DocumentKey, Open};
use super::super::folder::{FilePath, Folder};
use super::super::fs::{Content, Disk, GitStatus};
use super::super::side::{self, BAND};
use super::super::{ForPrompt, to_prompt, watch};
use super::agreed::Filled;
use super::gh::{GitHub, New, Refusal};
use super::known::{About, Branch, LostForm, Requests, requests};
use super::model::{identifier, to_write};
use crate::confirm::Question;
use crate::connection::Core;
use crate::fonts;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// Opens the form for this branch, or shows it where it is open.
pub fn start(folder: &Folder, branch: &str, window: &mut Window, cx: &mut App) {
    super::super::open(folder, Open::keep(DocumentKey::NewPull { branch: branch.to_owned().into() }), window, cx);
}

pub fn open(folder: &Folder, branch: SharedString, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    AnyDocument::new(cx.new(|cx| NewPull::new(folder.clone(), branch, core, window, cx)))
}

type Branches = SearchableVec<Base>;

#[derive(Clone)]
struct Base(SharedString);

impl SelectItem for Base {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        identifier(&self.0).into()
    }

    fn value(&self) -> &SharedString {
        &self.0
    }
}

struct NewPull {
    folder: Folder,
    branch: SharedString,
    core: Option<Core>,
    requests: Entity<Requests>,
    held: Option<(Entity<watch::Repository>, Subscription)>,
    /// The branches of the remote that it can go into.
    bases: Vec<SharedString>,
    base: Option<SharedString>,
    choice: Entity<SelectState<Branches>>,
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    /// What was filled in: as long as it stands there, nobody has written anything.
    filled: (String, String),
    draft: bool,
    filling: Option<Task<()>>,
    doing: Option<(About, Task<()>)>,
    lost: Option<LostForm>,
    again: Option<Task<()>>,
    /// Whether Git last said that the branch and remote of the lost answer are here.
    waiting_here: bool,
    trouble: Option<(SharedString, Option<SharedString>)>,
    /// It is opened, so nothing is lost with the form.
    is_open: bool,
    focus: FocusHandle,
    _hears: [Subscription; 4],
}

/// What a new request can be opened with, and what is to be said first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stands {
    /// The branch has to be pushed.
    push: bool,
    /// It is on GitHub, but lacks so many commits.
    ahead: u64,
    /// So many files have changes that are in no commit.
    loose: u64,
    /// The branch is the one that is checked out.
    here: bool,
}

impl Stands {
    fn of(status: &GitStatus, branch: &str) -> Stands {
        let here = !status.detached && !status.unborn && status.branch == branch;
        let ahead = if status.upstream { status.ahead } else { 0 };
        Stands { push: !status.upstream || ahead > 0, ahead, loose: status.files.len() as u64 + status.untracked_omitted, here }
    }
}

/// The names of the branches on the remote, without its own, and without the one that the request is for.
fn bases(branches: &serde_json::Value, but: &str) -> Vec<SharedString> {
    let remote = branches.as_array().into_iter().flatten().filter(|branch| branch["remote"] == true).filter_map(|branch| branch["name"].as_str());
    let mut names: Vec<SharedString> =
        remote.filter_map(|name| Some(name.split_once('/')?.1)).filter(|name| *name != "HEAD" && *name != but).map(|name| name.to_owned().into()).collect();
    names.sort();
    names.dedup();
    names
}

/// Where a project keeps the description that every request begins with, and the names that it can have there, in small letters.
const FOLDERS: [&str; 3] = [".github", "", "docs"];
const TEMPLATES: [&str; 2] = ["pull_request_template.md", "pull_request_template.txt"];

/// The subject of the commit that the folder is on. The core gives the commits of all branches, the newest first.
async fn subject(git: Git) -> String {
    const PAGES: usize = 5;
    for page in 0..PAGES {
        let commits = git.ask("git/log", json!({ "skip": page * PAGE, "limit": PAGE })).await.unwrap_or_default();
        let commits: Vec<Commit> = serde_json::from_value(commits).unwrap_or_default();
        match commits.iter().find(|commit| commit.is_head) {
            Some(commit) => return commit.subject.clone(),
            None if commits.len() < PAGE => break,
            None => {}
        }
    }
    String::new()
}

async fn template(disk: Disk, folder: Folder, root: String) -> Option<String> {
    for place in FOLDERS {
        let place = FilePath::new(&folder, format!("{}/{place}", root.trim_end_matches('/')).trim_end_matches('/'));
        let Ok(names) = disk.list(&place).await else { continue };
        let found = names.into_iter().find(|entry| !entry.is_folder && TEMPLATES.contains(&entry.name.to_lowercase().as_str()));
        let Some(found) = found else { continue };
        let path = if place.as_str().is_empty() { found.name } else { format!("{}/{}", place.as_str(), found.name) };
        if let Ok(Content::Text(text)) = disk.read(&FilePath::new(&folder, &path)).await {
            return Some(text.text.replace("\r\n", "\n"));
        }
    }
    None
}

impl NewPull {
    fn new(folder: Folder, branch: SharedString, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> NewPull {
        let title = cx.new(|cx| InputState::new(window, cx));
        let hint = t(cx, "Description (optional)");
        let body = cx.new(|cx| TextareaState::new(window, cx).auto_grow(8, 24).placeholder(hint));
        let choice = cx.new(|cx| SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true));
        let requests = requests(&folder, cx);
        let hears = [
            cx.subscribe_in(&title, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.typed(cx),
                InputEvent::PressEnter { secondary: true, .. } => this.open(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&body, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.typed(cx),
                InputEvent::PressEnter { secondary: true, .. } => this.open(window, cx),
                _ => {}
            }),
            cx.subscribe(&choice, |this, _, event: &SelectEvent<Branches>, cx| {
                if let SelectEvent::Confirm(Some(base)) = event {
                    this.base = Some(base.clone());
                    cx.notify();
                }
            }),
            cx.observe_in(&requests, window, |this, _, window, cx| {
                this.hear_list(cx);
                this.choose_base(window, cx);
                cx.notify();
            }),
        ];
        NewPull {
            folder,
            branch,
            core,
            requests,
            held: None,
            bases: Vec::new(),
            base: None,
            choice,
            title,
            body,
            filled: Default::default(),
            draft: false,
            filling: None,
            doing: None,
            lost: None,
            again: None,
            waiting_here: false,
            trouble: None,
            is_open: false,
            focus: cx.focus_handle(),
            _hears: hears,
        }
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    fn written(&self, cx: &App) -> (String, String) {
        (self.title.read(cx).value().to_string(), self.body.read(cx).value().to_string())
    }

    fn is_written(&self, cx: &App) -> bool {
        !self.is_open && self.written(cx) != self.filled
    }

    fn status<'a>(&self, cx: &'a App) -> Option<&'a GitStatus> {
        self.held.as_ref()?.0.read(cx).status().map(|status| &**status)
    }

    /// Reads what the fields begin with, once.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(status)) = (self.core.clone(), self.status(cx)) else { return };
        if self.filling.is_some() || !Stands::of(status, &self.branch).here {
            return;
        }
        let root = status.root.clone();
        let (git, disk) = (Git::new(core.clone(), self.folder.clone()), Disk::new(core, self.folder.clone()));
        let (branches, subject) = (git.ask("git/branches", json!({})), subject(git));
        let template = template(disk, self.folder.clone(), root);
        self.filling = Some(cx.spawn_in(window, async move |this, cx| {
            let (branches, subject, template) = (branches.await.unwrap_or_default(), subject.await, template.await.unwrap_or_default());
            let _ = this.update_in(cx, |this, window, cx| {
                this.bases = bases(&branches, &this.branch);
                let names = SearchableVec::new(this.bases.iter().cloned().map(Base).collect::<Vec<_>>());
                this.choice.update(cx, |choice, cx| choice.set_items(names, window, cx));
                this.choose_base(window, cx);
                // Somebody may have begun to write.
                if this.written(cx) == this.filled {
                    let title = subject.chars().filter(|c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}')).collect();
                    this.filled = (title, template);
                    let (title, body) = this.filled.clone();
                    this.title.update(cx, |field, cx| field.set_value(title, window, cx));
                    this.body.update(cx, |field, cx| field.set_value(body, window, cx));
                    // What the field makes of it is what nobody has changed.
                    this.filled = this.written(cx);
                }
                cx.notify();
            });
        }));
    }

    /// The branch that others go into, until the person has chosen one.
    fn choose_base(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default = self.requests.read(cx).lists().map(|lists| SharedString::from(lists.repo.default_branch.clone())).filter(|name| !name.is_empty());
        let usual = || self.bases.iter().find(|name| ["main", "master"].contains(&name.as_ref())).or(self.bases.first()).cloned();
        let base = self.base.clone().or(default).or_else(usual);
        let Some(at) = base.and_then(|base| self.bases.iter().position(|name| *name == base)) else { return };
        if self.choice.read(cx).selected_value() != self.bases.get(at) {
            self.choice.update(cx, |choice, cx| choice.set_selected_index(Some(gpui_kit::component::IndexPath::default().row(at)), window, cx));
        }
    }

    fn base(&self, cx: &App) -> Option<SharedString> {
        self.choice.read(cx).selected_value().cloned()
    }

    /// The request that the branch has already: somebody has opened one meanwhile, or Coy did.
    fn had(&self, cx: &App) -> Option<u64> {
        let Branch::Has(entry) = self.requests.read(cx).of(self.status(cx)) else { return None };
        (entry.head == self.branch.as_ref()).then_some(entry.number)
    }

    /// The branch of the form is the one that is checked out.
    fn is_here(&self, cx: &App) -> bool {
        self.status(cx).is_some_and(|status| Stands::of(status, &self.branch).here)
    }

    /// Why GitHub cannot be asked, where that is set right in the view at the side.
    fn setup<'a>(&self, cx: &'a App) -> Option<&'a Refusal> {
        self.requests.read(cx).refused().filter(|refusal| refusal.is_of_setup())
    }

    /// Whether it can be sent, for the button and for the keys.
    fn can(&self, cx: &App) -> bool {
        let filled = Filled {
            connected: self.core.is_some(),
            busy: self.doing.is_some() || self.is_open,
            lost: self.lost.is_some(),
            here: self.is_here(cx),
            base: self.base(cx).is_some(),
            title: !self.written(cx).0.trim().is_empty(),
            had: self.had(cx).is_some(),
            setup: self.setup(cx).is_some(),
        };
        filled.can_open()
    }

    fn lost(&mut self, about: About, cx: &mut Context<Self>) {
        self.lost = Some(self.requests.read(cx).lost(about));
        self.waiting_here = false;
        self.hear_git(cx);
    }

    /// When Git comes back, ask at once. A change of files alone does not shorten the pause.
    fn hear_git(&mut self, cx: &mut Context<Self>) {
        let here = self.core.is_some() && self.lost.as_ref().is_some_and(|lost| self.status(cx).map(About::of).as_ref() == Some(&lost.about));
        if here != self.waiting_here {
            self.waiting_here = here;
            self.again = None;
            if here {
                self.read_list(cx);
            }
        }
    }

    fn hear_list(&mut self, cx: &mut Context<Self>) {
        let Some(lost) = &mut self.lost else { return };
        let requests = self.requests.read(cx);
        if requests.has_answered_since(lost) {
            (self.lost, self.again, self.waiting_here) = (None, None, false);
            if self.had(cx).is_some() {
                self.trouble = None;
            }
            return;
        }
        if !self.waiting_here || requests.waits_for(&lost.about) {
            self.again = None;
            return;
        }
        if let Some(wait) = lost.retry(requests) {
            self.again = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| this.read_list(cx));
            }));
        }
    }

    /// Asks which requests there are now.
    fn read_list(&self, cx: &mut Context<Self>) {
        if let Some(about) = self.status(cx).map(About::of)
            && self.lost.as_ref().is_none_or(|lost| lost.about == about)
        {
            self.requests.update(cx, |requests, cx| requests.read(about, true, cx));
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (true, Some(core), Some(base)) = (self.can(cx), self.core.clone(), self.base(cx)) else { return };
        let Some(status) = self.status(cx) else { return };
        let (push, about) = (Stands::of(status, &self.branch).push, About::of(status));
        let sent = about.clone();
        let (title, body) = self.written(cx);
        let new = New { base: base.to_string(), head: self.branch.to_string(), title: title.trim().to_owned(), body, draft: self.draft, push };
        self.trouble = None;
        let opening = GitHub::new(core, self.folder.clone()).open(new);
        let task = cx.spawn_in(window, async move |this, cx| {
            let answer = opening.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.doing = None;
                if answer.as_ref().is_err_and(Refusal::is_lost) {
                    this.lost(sent, cx);
                } else {
                    // Also when it was refused: somebody else may have opened one.
                    this.read_list(cx);
                }
                match answer {
                    Ok(entry) => {
                        this.is_open = true;
                        super::super::open(&this.folder, Open::keep(DocumentKey::Pull { number: entry.number }), window, cx);
                        cx.emit(DocumentEvent::Close);
                    }
                    // As soon as Git has told of the other branch, that is said over the button for as long as it is so.
                    Err(Refusal::OtherBranch) if !this.is_here(cx) => {}
                    Err(refusal) => this.trouble = Some(refusal.words(cx)),
                }
                cx.notify();
            });
        });
        self.doing = Some((about, task));
        cx.notify();
    }

    /// What is said over the button.
    fn notes(&self, stands: Stands, app: &AppTheme, cx: &App) -> Vec<Div> {
        let line = |icon: Icon, words: SharedString| {
            let icon = div().h(app.line_ui).flex().items_center().flex_none().child(icon.size(px(14.)).text_color(app.icon_muted));
            h_flex().w_full().items_start().gap(px(8.)).child(icon).child(div().flex_1().min_w_0().line_height(app.line_ui).child(words))
        };
        let count = |key: &str, count: u64| t_with(cx, key, &[("count", Arg::Int(count as i64))]);
        let push = match stands {
            Stands { here: false, .. } => Some(t(cx, "Another branch is checked out now. Switch back to this one to open its pull request.")),
            Stands { push: true, ahead: 0, .. } => Some(t(cx, "The branch is not on GitHub yet. It is pushed first.")),
            Stands { push: true, ahead, .. } => Some(count("Commits that are not on GitHub yet and are pushed first: {{count}}", ahead)),
            _ => None,
        };
        let loose = (stands.here && stands.loose > 0)
            .then(|| count("Files with changes that are in no commit, and so not in the pull request: {{count}}", stands.loose));
        let push = push.map(|words| line(if stands.here { IconName::ArrowUp.into() } else { Lucide::CircleAlert.into() }, words));
        push.into_iter().chain(loose.map(|words| line(IconName::Info.into(), words))).collect()
    }
}

impl EventEmitter<DocumentEvent> for NewPull {}

impl Focusable for NewPull {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.is_open { self.focus.clone() } else { self.title.focus_handle(cx) }
    }
}

impl Document for NewPull {
    fn title(&self, cx: &App) -> SharedString {
        t(cx, "New pull request")
    }

    fn icon(&self, _: &App) -> Icon {
        Icon::new(Lucide::GitPullRequestCreate)
    }

    fn tooltip(&self, _: &App) -> Option<SharedString> {
        Some(identifier(&self.branch).into())
    }

    fn unsaved(&self, cx: &App) -> bool {
        self.is_written(cx)
    }

    fn closing(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Closing {
        if self.doing.is_some() {
            return Closing::Stay;
        }
        if !self.is_written(cx) {
            return Closing::Now;
        }
        Closing::ask(Question {
            title: t(cx, "Discard the new pull request"),
            about: t(cx, "The title and the description that you have written are lost."),
            confirm: t(cx, "Discard"),
            look: ButtonVariant::Danger,
        })
    }

    fn shown(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !shown {
            self.held = None;
            self.hear_git(cx);
            return;
        }
        let repository = watch::repository(&self.folder, cx);
        let hears = cx.observe_in(&repository, window, |this, _, window, cx| {
            if !this.is_here(cx) {
                let of_branch = Refusal::OtherBranch.words(cx);
                this.trouble.take_if(|trouble| *trouble == of_branch);
            }
            this.hear_git(cx);
            this.fill(window, cx);
            cx.notify();
        });
        self.held = Some((repository, hears));
        self.fill(window, cx);
        // The branch that others go into comes with the lists.
        self.hear_git(cx);
        if self.requests.read(cx).lists().is_none() && self.lost.is_none() {
            self.read_list(cx);
        }
    }

    fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        // Whether the request was opened is seen in the list.
        self.core = core;
        if let Some((about, _)) = self.doing.take() {
            self.trouble = Some(Refusal::Unsure.words(cx));
            self.lost(about, cx);
        } else {
            self.waiting_here = false;
            self.hear_git(cx);
        }
        if self.bases.is_empty() {
            self.filling = None;
        }
        self.fill(window, cx);
        cx.notify();
    }
}

impl Render for NewPull {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let status = self.status(cx);
        let stands = status.map(|status| Stands::of(status, &self.branch));
        let (had, setup) = (self.had(cx), self.setup(cx).cloned());
        // What was sent is what is shown, so nothing can be written that would be lost with the form.
        let is_sent = self.doing.is_some();
        let label = |words: &str| div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(t(cx, words));
        let icon = |icon: Icon| icon.size(px(14.)).flex_none().text_color(app.icon_muted);
        let from = h_flex().min_w_0().max_w_full().gap(px(6.)).text_size(app.font_ui).child(icon(Lucide::GitBranch.into()));
        let from = from.child(div().min_w_0().truncate().text_color(app.text_soft).child(identifier(&self.branch))).child(icon(IconName::ArrowRight.into()));
        let into = Select::new(&self.choice)
            .id("pull-base")
            .accessibility_label(t(cx, "Pull request base branch"))
            .search_placeholder(t(cx, "Filter branches"))
            .disabled(is_sent);
        let into = h_flex().w_full().flex_wrap().gap(px(8.)).child(from).child(div().w(px(220.)).max_w_full().child(into));
        let (folder, head, base) = (self.folder.clone(), self.branch.clone(), self.base(cx).unwrap_or_default());
        let prompt = to_write(&cx.global::<I18n>().0, &head, &base);
        let coy = widgets::button("coy-writes", t(cx, "Let Coy write it"), Look::Plain, true, &app).role(Role::Button);
        let coy = coy.on_click(move |_, window, cx| to_prompt(ForPrompt::Lines(prompt.clone()), window, cx));
        let title = v_flex().w_full().gap(px(6.)).child(label("Title")).child(widgets::field_or_text(&self.title, is_sent, &app));
        let above = h_flex().w_full().flex_wrap().gap(px(8.)).justify_between().child(label("Description")).child(coy);
        let body = v_flex().w_full().gap(px(6.)).child(above).child(widgets::text_plate_or_text("pull-body", &self.body, is_sent, &app));
        let this = cx.weak_entity();
        let draft = Switch::new("pull-draft").checked(self.draft).disabled(is_sent).on_change(move |on, _, cx| {
            let on = *on;
            let _ = this.update(cx, |this, cx| {
                this.draft = on;
                cx.notify();
            });
        });
        let draft = h_flex().gap(px(10.)).text_size(app.font_ui).text_color(app.text).child(draft).child(t(cx, "Create as draft"));
        let notes = v_flex().w_full().gap(px(4.)).text_size(app.font_ui).text_color(app.text_soft);
        let notes = stands.map(|stands| notes.children(self.notes(stands, &app, cx)));
        let ready = self.can(cx);
        let words = match stands {
            _ if is_sent => "Opening the pull request…",
            Some(Stands { push: true, .. }) => "Push and open",
            _ => "Open the pull request",
        };
        let button = widgets::button("open-pull", t(cx, words), Look::Primary, ready, &app).role(Role::Button);
        let button = button.when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.open(window, cx))));
        let trouble = self.trouble.clone().map(|(words, detail)| {
            let close = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                this.trouble = None;
                cx.notify();
            });
            side::trouble(words, detail, None, close, &app, cx)
        });
        let had = had.map(|number| {
            let words = t_with(cx, "Pull Request #{{number}}", &[("number", Arg::Str(&number.to_string()))]);
            let show = widgets::button("show-had", words, Look::Plain, true, &app).role(Role::Button);
            let show = show.on_click(move |_, window, cx| super::super::open(&folder, Open::keep(DocumentKey::Pull { number }), window, cx));
            widgets::notice("had", widgets::Weight::Quiet, t(cx, Refusal::Exists.key()), [h_flex().child(show).into_any_element()], &app)
        });
        let setup = setup.map(|refusal| {
            let show = widgets::button("to-list", t(cx, "Show pull requests"), Look::Plain, true, &app).role(Role::Button);
            let show = show.on_click(|_, window, cx| super::super::show_side(side::Side::Pulls, window, cx));
            widgets::notice("not-yet", widgets::Weight::Warning, t(cx, refusal.key()), [h_flex().child(show).into_any_element()], &app)
        });
        let head = h_flex().w_full().h(px(BAND)).flex_none().child(widgets::heading(t(cx, "New pull request"), &app));
        let form = v_flex().w_full().max_w(px(860.)).pb(px(28.)).gap(px(18.)).child(v_flex().w_full().child(head).child(into));
        let form = form.children(setup).children(had).child(title).child(body).child(draft).children(notes).children(trouble).child(h_flex().child(button));
        div().id("new-pull-form").size_full().bg(app.sheet).track_focus(&self.focus).overflow_y_scroll().px(px(18.)).child(form)
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_branch_that_github_lacks_is_pushed_first() {
        let status = |upstream: bool, ahead: u64| GitStatus { branch: "x".into(), upstream, ahead, ..GitStatus::default() };
        let of = |status: &GitStatus| (Stands::of(status, "x").push, Stands::of(status, "x").ahead);
        assert_eq!([of(&status(false, 0)), of(&status(true, 2)), of(&status(true, 0))], [(true, 0), (true, 2), (false, 0)]);
        assert!(Stands::of(&status(true, 0), "x").here && !Stands::of(&status(true, 0), "y").here);
        assert!(!Stands::of(&GitStatus { detached: true, ..status(true, 0) }, "x").here);
        assert_eq!(Stands::of(&GitStatus { untracked_omitted: 3, ..status(true, 0) }, "x").loose, 3);
    }

    #[test]
    fn a_request_goes_into_a_branch_that_the_remote_has() {
        let branches = json!([
            { "name": "local" }, { "name": "origin/main", "remote": true }, { "name": "origin/x", "remote": true }, { "name": "origin/HEAD", "remote": true },
            { "name": "origin/feature/a", "remote": true }, { "name": "fork/main", "remote": true },
        ]);
        assert_eq!(bases(&branches, "x"), ["feature/a", "main"].map(SharedString::from));
        assert!(bases(&json!(null), "x").is_empty());
    }
}
