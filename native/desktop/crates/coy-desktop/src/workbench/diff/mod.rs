//! A diff as a document. This is the frame's stand-in: the patches as Git writes them.

use gpui_kit::component::{Icon, v_flex};
use gpui_kit::*;
use mixdog_app_server_client::Json;
use serde_json::json;

use super::document::{AnyDocument, DiffOf, Document, DocumentEvent, Spot};
use super::folder::Folder;
use super::fs::{Answer, Disk};
use super::{side, watch};
use crate::connection::Core;
use crate::fonts::CodeText;
use crate::strings::t;
use crate::theme::AppTheme;

pub fn open(folder: &Folder, of: DiffOf, at: Option<Spot>, core: Option<Core>, _window: &mut Window, cx: &mut App) -> AnyDocument {
    let _ = at;
    AnyDocument::new(cx.new(|cx| DiffDocument { folder: folder.clone(), of, core, patch: None, reading: None, repository: None, focus: cx.focus_handle() }))
}

struct DiffDocument {
    folder: Folder,
    of: DiffOf,
    core: Option<Core>,
    patch: Option<Answer<SharedString>>,
    reading: Option<Task<()>>,
    /// While it is shown.
    repository: Option<(Entity<watch::Repository>, Subscription)>,
    focus: FocusHandle,
}

impl DiffDocument {
    fn read(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some((repository, _))) = (self.core.clone(), &self.repository) else { return };
        let disk = Disk::new(core, self.folder.clone());
        let repository = repository.read(cx);
        let files = repository.status().map(|status| status.files.clone()).unwrap_or_default();
        let of = |staged: bool, file: &super::fs::GitFile| disk.git_diff(&file.path, staged, file.untracked);
        let read: Vec<BoxFuture<Answer<String>>> = match &self.of {
            DiffOf::File { path, staged } => {
                files.iter().filter(|file| repository.path(&file.path) == *path).map(|file| Box::pin(of(*staged, file)) as _).collect()
            }
            DiffOf::All { staged } => {
                files.iter().filter(|file| if *staged { file.is_staged() } else { file.is_unstaged() }).map(|file| Box::pin(of(*staged, file)) as _).collect()
            }
            DiffOf::Commit { hash } => {
                let shown = disk.call("git/show", json!({ "cwd": self.folder.path(), "hash": hash }));
                vec![Box::pin(async move { shown.await.map(|shown| serde_json::to_string_pretty(&shown).unwrap_or_default()) })]
            }
            DiffOf::Turn { thread, checkpoint } => {
                let turn = disk.call("review/diff/get", json!({ "scope": "turn", "threadId": thread, "checkpointId": checkpoint, "patch": true }));
                vec![Box::pin(async move { turn.await.map(patches) })]
            }
        };
        self.reading = Some(cx.spawn(async move |this, cx| {
            let mut patch = Ok(String::new());
            for part in read {
                match (part.await, &mut patch) {
                    (Ok(part), Ok(patch)) => patch.push_str(&part),
                    (Err(trouble), _) => patch = Err(trouble),
                    _ => {}
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.patch = Some(patch.map(SharedString::from));
                cx.notify();
            });
        }));
    }
}

type BoxFuture<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

fn patches(turn: Json) -> String {
    let files = turn["files"].as_array().into_iter().flatten();
    files.map(|file| file["patch"].as_str().map_or_else(|| format!("{}\n", file["path"].as_str().unwrap_or_default()), str::to_owned)).collect()
}

impl EventEmitter<DocumentEvent> for DiffDocument {}

impl Focusable for DiffDocument {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Document for DiffDocument {
    fn title(&self, cx: &App) -> SharedString {
        match &self.of {
            DiffOf::File { path, .. } => path.name().to_owned().into(),
            DiffOf::All { .. } => t(cx, "Changes"),
            DiffOf::Commit { hash } => hash.chars().take(7).collect::<String>().into(),
            DiffOf::Turn { .. } => t(cx, "Turn changes"),
        }
    }

    fn icon(&self, _: &App) -> Icon {
        Icon::new(gpui_kit::assets::IconName::FileDiff)
    }

    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.repository = shown.then(|| {
            let repository = watch::repository(&self.folder, cx);
            let hears = cx.observe(&repository, |this, _, cx| this.read(cx));
            (repository, hears)
        });
        self.read(cx);
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        self.read(cx);
    }
}

impl Render for DiffDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let frame = v_flex().id("patch").track_focus(&self.focus).size_full().overflow_scroll().px(px(18.));
        match &self.patch {
            Some(Ok(patch)) if patch.trim().is_empty() => frame.child(side::says(t(cx, "No changes"), None, &app)),
            Some(Ok(patch)) => {
                frame.child(div().text_size(app.font_code).line_height(px(20.)).text_color(app.code_ink).whitespace_nowrap().code_font(cx).child(patch.clone()))
            }
            Some(Err(trouble)) => frame.child(side::says(trouble.words(cx), None, &app)),
            None if self.core.is_none() => frame.child(side::says(t(cx, "Not connected"), None, &app)),
            None => frame,
        }
    }
}
