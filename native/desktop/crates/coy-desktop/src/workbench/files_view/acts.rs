//! What a person does with the files: opening, naming, moving, copying, and putting them into the system's bin.

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

use super::tree::Row;
use super::*;
use crate::confirm::{self, Question};
use crate::strings::{t, t_with};
use crate::workbench::{self, DraggedFile, ForPrompt, Open, side};

/// How long something is held over a closed folder until it opens.
const HELD: Duration = Duration::from_millis(600);

/// A change of the disk that is asked for.
type Doing = std::pin::Pin<Box<dyn Future<Output = Answer<()>> + Send>>;

impl FilesView {
    pub(super) fn row_of(&self, path: &FilePath) -> Option<Row> {
        self.tree.row(self.tree.find(path)?)
    }

    fn is_folder(&self, path: &FilePath) -> bool {
        path.as_str().is_empty() || matches!(self.row_of(path), Some(Row::Name { is_folder: true, .. }))
    }

    /// The folder that something new goes into when this one is chosen.
    fn folder_for(&self, path: Option<&FilePath>) -> FilePath {
        match path {
            Some(path) if self.is_folder(path) => path.clone(),
            Some(path) => self.tree.parent(path),
            None => self.tree.top(),
        }
    }

    pub(super) fn go_to(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(path) = self.tree.row(at).and_then(|row| row.path().cloned()) {
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            self.select(path, cx);
        }
    }

    pub(super) fn open(&mut self, path: &FilePath, how: fn(DocumentKey) -> Open, window: &mut Window, cx: &mut Context<Self>) {
        workbench::open(&self.folder, how(DocumentKey::file(path.clone())), window, cx);
    }

    // -- Keys ------------------------------------------------------------------------------------------------------------------------

    pub(super) fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Modifiers { control, alt, platform, .. } = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        // A key belongs to the syllable that is being composed.
        if self.naming.is_some() || !self.composed.is_empty() || alt || platform || control && key != "enter" {
            return;
        }
        let page = (f32::from(self.scroll.0.borrow().base_handle.bounds().size.height) / ROW) as isize - 1;
        let chosen = self.selected.clone().filter(|path| self.tree.find(path).is_some());
        let at = chosen.as_ref().and_then(|path| self.tree.find(path));
        let steps = |by: isize| match at {
            Some(at) => self.tree.step(at, by),
            None => self.tree.step(0, 0),
        };
        let to = match key {
            "up" => steps(-1),
            "down" => steps(1),
            "pageup" => steps(-page.max(1)),
            "pagedown" => steps(page.max(1)),
            "home" => self.tree.step(0, 0),
            "end" => self.tree.step(usize::MAX, 0),
            "escape" if self.is_typing() => {
                self.typed.clear();
                None
            }
            _ => {
                let Some(path) = chosen else { return };
                let is_folder = self.is_folder(&path);
                match key {
                    "enter" if control && !is_folder => self.open(&path, |key| Open::keep(key).beside(), window, cx),
                    "enter" if is_folder => self.set_open(&path, !self.tree.is_open(&path), cx),
                    "enter" => self.open(&path, Open::keep, window, cx),
                    "space" if !self.is_typing() && !is_folder => self.open(&path, Open::glance, window, cx),
                    "right" if is_folder && !self.tree.is_open(&path) => self.set_open(&path, true, cx),
                    "right" => at.and_then(|at| self.tree.step(at, 1)).filter(|_| is_folder).into_iter().for_each(|at| self.go_to(at, cx)),
                    "left" if is_folder && self.tree.is_open(&path) => self.set_open(&path, false, cx),
                    "left" => self.tree.find(&self.tree.parent(&path)).into_iter().for_each(|at| self.go_to(at, cx)),
                    "f2" => self.rename(&path, window, cx),
                    "delete" => self.ask_to_trash(&path, window, cx),
                    "menu" => self.menu_by_key(window, cx),
                    _ => return,
                }
                None
            }
        };
        cx.stop_propagation();
        if let Some(at) = to {
            self.go_to(at, cx);
        }
        cx.notify();
    }

    // -- Names -----------------------------------------------------------------------------------------------------------------------

    pub(super) fn make_new(&mut self, is_folder: bool, into: Option<FilePath>, window: &mut Window, cx: &mut Context<Self>) {
        let folder = into.unwrap_or_else(|| self.folder_for(self.selected.clone().filter(|path| self.tree.find(path).is_some()).as_ref()));
        if !self.tree.is_open(&folder) {
            self.set_open(&folder, true, cx);
        }
        self.ask_for_name(None, folder, is_folder, "", window, cx);
    }

    pub(super) fn rename(&mut self, path: &FilePath, window: &mut Window, cx: &mut Context<Self>) {
        let (folder, is_folder) = (self.tree.parent(path), self.is_folder(path));
        self.ask_for_name(Some(path.clone()), folder, is_folder, path.name(), window, cx);
    }

    fn ask_for_name(&mut self, of: Option<FilePath>, folder: FilePath, is_folder: bool, was: &str, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = names::stem(was, is_folder);
        let name = cx.new(|cx| InputState::new(window, cx).default_value(was.to_owned()));
        name.update(cx, |name, cx| {
            name.set_selected_range(0..chosen, cx);
            name.focus(window, cx);
        });
        let _hears = [
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.look_at_name(cx),
                InputEvent::PressEnter { .. } => this.give_name(true, window, cx),
                // Whoever goes on elsewhere in Coy has typed what they wanted, unless it cannot be. Whoever looks at another window may do so to find
                // the rest of the name, and comes back to the field.
                InputEvent::Blur if window.is_window_active() => this.give_name(false, window, cx),
                InputEvent::Blur | InputEvent::Focus => {}
            }),
            // They may come back with a click on something else, and the field that has lost the keys already hears nothing of it.
            cx.observe_window_activation(window, |_, window, cx| {
                cx.on_next_frame(window, |this, window, cx| {
                    let has_keys = this.naming.as_ref().is_none_or(|naming| naming.name.read(cx).focus_handle(cx).is_focused(window));
                    if window.is_window_active() && !has_keys {
                        this.give_name(false, window, cx);
                    }
                });
            }),
        ];
        self.trouble = None;
        self.tree.set_field(of.is_none().then(|| folder.clone()));
        let at = of.as_ref().map_or_else(|| self.tree.find(&folder).map_or(0, |at| at + 1), |path| self.tree.find(path).unwrap_or(0));
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        self.naming = Some(Naming { of, folder, is_folder, name, problem: None, _hears });
        cx.notify();
    }

    fn look_at_name(&mut self, cx: &mut Context<Self>) {
        let Some(naming) = &mut self.naming else { return };
        let name = naming.name.read(cx).value();
        let was = naming.of.as_ref().map(FilePath::name);
        // An empty field is no mistake yet.
        naming.problem = if name.trim().is_empty() { None } else { names::problem(&name, was, self.tree.names(&naming.folder), cfg!(windows)) };
        cx.notify();
    }

    fn give_name(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = &mut self.naming else { return };
        let name = naming.name.read(cx).value().trim().to_owned();
        let was = naming.of.as_ref().map(FilePath::name);
        let problem = names::problem(&name, was, self.tree.names(&naming.folder), cfg!(windows));
        if problem.is_some() && asked {
            naming.problem = problem;
            return cx.notify();
        }
        let same = was == Some(name.as_str());
        let Some(Naming { of, folder, is_folder, .. }) = self.stop_naming(asked, window, cx) else { return };
        if problem.is_some() || same {
            return;
        }
        let failed = if of.is_some() { "Couldn't rename {{name}}." } else { "Couldn't create {{name}}." };
        let Some(disk) = self.disk() else { return self.fail(failed, &name, &Trouble::Unreachable, cx) };
        let to = FilePath::new(&self.folder, format!("{}/{name}", folder.as_str()).trim_start_matches('/'));
        match of {
            Some(from) => {
                let doing = disk.rename(&from, &name);
                self.act(Box::pin(doing), failed, from.clone(), window, cx, move |this, window, cx| this.went(&from, &to, window, cx));
            }
            None => {
                let doing = disk.create(&folder, &name, is_folder);
                self.act(Box::pin(doing), failed, to.clone(), window, cx, move |this, window, cx| {
                    this.show_new(&to, cx);
                    // Whoever has gone to the settings meanwhile types there.
                    if !is_folder && this.watch.is_some() {
                        this.open(&to, Open::keep, window, cx);
                    }
                });
            }
        }
    }

    /// Takes the field away, and gives the keys back to the tree if they were in it.
    pub(super) fn stop_naming(&mut self, focus: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<Naming> {
        let naming = self.naming.take()?;
        self.tree.set_field(None);
        if focus {
            self.focus.focus(window, cx);
        }
        cx.notify();
        Some(naming)
    }

    // -- Changes of the disk ---------------------------------------------------------------------------------------------------------

    /// Does something, and then what follows from it; `failed` says what did not happen to the file.
    fn act(
        &mut self,
        doing: Doing,
        failed: &'static str,
        about: FilePath,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.trouble = None;
        let before = self.acting.take();
        self.acting = Some(cx.spawn_in(window, async move |this, cx| {
            // The one before goes on to its end.
            if let Some(before) = before {
                before.await;
            }
            let done = doing.await;
            let _ = this.update_in(cx, |this, window, cx| match done {
                Ok(()) => then(this, window, cx),
                Err(trouble) => this.fail(failed, about.name(), &trouble, cx),
            });
        }));
    }

    fn fail(&mut self, failed: &str, name: &str, trouble: &Trouble, cx: &mut Context<Self>) {
        let failed = t_with(cx, failed, &[("name", coy_i18n::Arg::Str(name))]);
        self.trouble = Some((format!("{failed} {}", trouble.words(cx)).into(), trouble.detail()));
        cx.notify();
    }

    /// Something has another name or another place now.
    fn went(&mut self, from: &FilePath, to: &FilePath, window: &mut Window, cx: &mut Context<Self>) {
        self.told = std::mem::take(&mut self.told).into_iter().map(|(path, told)| (path.renamed(from, to).unwrap_or(path), told)).collect();
        self.tree.renamed(from, to);
        workbench::renamed(&self.folder, from, to, window, cx);
        self.list(&self.tree.parent(from), cx);
        self.show_new(to, cx);
    }

    /// Chooses a file that has just come to be there, once it is listed.
    fn show_new(&mut self, path: &FilePath, cx: &mut Context<Self>) {
        self.selected = Some(path.clone());
        self.revealing = Some((path.clone(), Instant::now()));
        self.list(&self.tree.stale(path), cx);
    }

    fn duplicate(&mut self, path: &FilePath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(disk) = self.disk() else { return };
        let folder = self.tree.parent(path);
        let entries = self.told.get(&folder).map(|told| told.entries.clone()).unwrap_or_default();
        let is_folder = entries.iter().any(|entry| entry.name == path.name() && entry.is_folder);
        // All of our languages put the word behind the name.
        let word = t_with(cx, "{{name}} copy", &[("name", coy_i18n::Arg::Str(""))]);
        let names = names::of_copy(path.name(), is_folder, &word, entries.iter().map(|entry| entry.name.as_str()));
        let copying = disk.copy_into(path, &folder, names);
        let (tell, mut told) = tokio::sync::oneshot::channel();
        let doing = async move { copying.await.map(|name| drop(tell.send(name))) };
        self.act(Box::pin(doing), "Couldn't copy {{name}}.", path.clone(), window, cx, move |this, _, cx| {
            if let Ok(name) = told.try_recv() {
                this.show_new(&FilePath::new(&this.folder, format!("{}/{name}", folder.as_str()).trim_start_matches('/')), cx);
            }
        });
    }

    pub(super) fn ask_to_trash(&mut self, path: &FilePath, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: t_with(cx, "Move {{name}} to the trash?", &[("name", coy_i18n::Arg::Str(path.name()))]),
            about: t(cx, "You can restore it from the trash of your system."),
            confirm: t(cx, "Move to trash"),
            look: ButtonVariant::Danger,
        };
        let (this, path) = (cx.entity().downgrade(), path.clone());
        confirm::ask(question, window, cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                let Some(disk) = this.disk() else { return this.fail("Couldn't delete {{name}}.", path.name(), &Trouble::Unreachable, cx) };
                let doing = disk.trash(&path);
                this.act(Box::pin(doing), "Couldn't delete {{name}}.", path.clone(), window, cx, move |this, _, cx| this.list(&this.tree.parent(&path), cx));
                this.focus.focus(window, cx);
            });
        });
    }

    // -- Dragging --------------------------------------------------------------------------------------------------------------------

    /// Something is held over the rows, `y` below the top of them. The folder that it would go into is marked, and opens after a while.
    pub(super) fn hold(&mut self, file: &DraggedFile, y: Option<Pixels>, cx: &mut Context<Self>) {
        let into = y.filter(|_| file.folder == self.folder.id()).map(|y| {
            let at = (f32::from(y - self.scroll.0.borrow().base_handle.offset().y) / ROW) as usize;
            self.tree.folder_at(at)
        });
        let into = into.filter(|into| names::can_move(&file.path, into));
        if self.target.as_ref().map(|(folder, _)| folder) == into.as_ref() {
            return;
        }
        self.target = into.clone().map(|into| (into, Instant::now()));
        self.opening = into.filter(|into| !self.tree.is_open(into)).map(|into| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(HELD).await;
                let _ = this.update(cx, |this, cx| {
                    if this.target.as_ref().is_some_and(|(folder, _)| *folder == into) {
                        this.set_open(&into, true, cx);
                    }
                });
            })
        });
        cx.notify();
    }

    pub(super) fn drop_file(&mut self, file: &DraggedFile, window: &mut Window, cx: &mut Context<Self>) {
        self.opening = None;
        if let Some((into, _)) = self.target.take() {
            self.move_into(&file.path, &into, window, cx);
        }
        cx.notify();
    }

    fn move_into(&mut self, path: &FilePath, into: &FilePath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(disk) = self.disk() else { return self.fail("Couldn't move {{name}}.", path.name(), &Trouble::Unreachable, cx) };
        let to = FilePath::new(&self.folder, format!("{}/{}", into.as_str(), path.name()).trim_start_matches('/'));
        let moving = disk.move_into(path, into);
        let before = self.acting.take();
        let (from, into) = (path.clone(), into.clone());
        self.trouble = None;
        self.acting = Some(cx.spawn_in(window, async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            let moved = moving.await;
            let _ = this.update_in(cx, |this, window, cx| match moved {
                Ok(()) => this.went(&from, &to, window, cx),
                Err(Trouble::Taken) => this.ask_to_replace(from, into, to, window, cx),
                Err(trouble) => this.fail("Couldn't move {{name}}.", from.name(), &trouble, cx),
            });
        }));
    }

    /// The core never writes over a file, so the one that is there goes into the bin first, from where it can be brought back.
    fn ask_to_replace(&mut self, from: FilePath, into: FilePath, to: FilePath, window: &mut Window, cx: &mut Context<Self>) {
        let name = [("name", coy_i18n::Arg::Str(from.name()))];
        let about = t(cx, "There is already something with that name in the folder. It goes to the trash of your system.");
        let unsaved = workbench::unsaved_files(&self.folder, cx).contains(&to);
        let unsaved = unsaved.then(|| t(cx, "It is open with unsaved changes. They stay open under another name, and you can save them there."));
        let question = Question {
            title: t_with(cx, "Replace {{name}}?", &name),
            about: [Some(about), unsaved].into_iter().flatten().collect::<Vec<_>>().join("\n").into(),
            confirm: t(cx, "Replace"),
            look: ButtonVariant::Danger,
        };
        let this = cx.entity().downgrade();
        confirm::ask(question, window, cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                let Some(disk) = this.disk() else { return this.fail("Couldn't move {{name}}.", from.name(), &Trouble::Unreachable, cx) };
                let (trashing, moving) = (disk.trash(&to), disk.clone());
                let (path, folder) = (from.clone(), into);
                let doing = async move {
                    trashing.await?;
                    moving.move_into(&path, &folder).await
                };
                this.act(Box::pin(doing), "Couldn't move {{name}}.", to.clone(), window, cx, move |this, window, cx| this.went(&from, &to, window, cx));
            });
        });
    }

    // -- The menu --------------------------------------------------------------------------------------------------------------------

    /// The menu of the row that the keys go from, as a press on it with the right button opens it.
    pub(super) fn menu_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.selected.as_ref().and_then(|path| self.tree.find(path)) else { return };
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        let list = self.scroll.0.borrow().base_handle.clone();
        side::menu_by_key(window, move || Some((list.bounds(), list.bounds().top() + list.offset().y + px((at as f32 + 0.5) * ROW))));
        cx.notify();
    }

    /// What can be done with a file or a folder that has a row, or with a folder in which there is a free place (`path` is `None`).
    pub(super) fn menu(&mut self, path: Option<FilePath>, within: FilePath, menu: PopupMenu, cx: &mut Context<Self>) -> PopupMenu {
        type Act = fn(&mut FilesView, &FilePath, &mut Window, &mut Context<FilesView>);
        let this = cx.entity().downgrade();
        let about = path.clone().unwrap_or(within);
        let item = |label: &str, act: Act| {
            let (this, about) = (this.clone(), about.clone());
            PopupMenuItem::new(t(cx, label)).on_click(move |_, window, cx| drop(this.update(cx, |this, cx| act(this, &about, window, cx))))
        };
        let new_file = item("New file…", |this, path, window, cx| this.make_new(false, Some(this.folder_for(Some(path))), window, cx));
        let new_folder = item("New folder…", |this, path, window, cx| this.make_new(true, Some(this.folder_for(Some(path))), window, cx));
        let copy_path = item("Copy path", |this, path, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(path.on_disk(&this.folder))));
        let reveal = item("Show in the file manager", |this, path, _, cx| cx.reveal_path(path.on_disk(&this.folder).as_ref()));
        let is_folder = self.is_folder(&about);
        if path.is_none() {
            return menu.item(new_file).item(new_folder).separator().item(copy_path).item(reveal);
        }
        let menu = match is_folder {
            true => menu,
            false => menu
                .item(item("Open file", |this, path, window, cx| this.open(path, Open::keep, window, cx)))
                .item(item("Open beside", |this, path, window, cx| this.open(path, |key| Open::keep(key).beside(), window, cx)))
                .separator(),
        };
        menu.item(item("Put into the message", |_, path, window, cx| workbench::to_prompt(ForPrompt::Files(vec![path.clone()]), window, cx)))
            .separator()
            .item(new_file)
            .item(new_folder)
            .separator()
            .item(item("Rename…", |this, path, window, cx| this.rename(path, window, cx)))
            .item(item("Duplicate", |this, path, window, cx| this.duplicate(path, window, cx)))
            .item(item("Move to trash", |this, path, window, cx| this.ask_to_trash(path, window, cx)))
            .separator()
            .item(copy_path)
            .item(item("Copy relative path", |_, path, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(path.as_str().to_owned()))))
            .item(reveal)
    }
}
