//! The hooks as the core has them, for the page that lists them and for the way there from a plugin. They are read again when the core tells of a
//! change, and now and then while they are on the screen: nobody tells of a file that the person has just changed.

use std::sync::Arc;
use std::time::Duration;

use coy_presentation::hooks::{self, Change, HookSourceKind, HooksList, Page, Switches};
use gpui_kit::*;
use mixdog_app_server_client::ClientError;

use crate::account::error_text;
use crate::connection::Core;

const LATER: Duration = Duration::from_secs(4);

pub struct Hooks {
    core: Option<Core>,
    /// Counts the cores: the answer of an earlier one is no news.
    cores: usize,
    /// The project whose hooks are listed with the others.
    project: Option<String>,
    /// `None` until the core has listed them.
    list: Option<HooksList>,
    /// Those of the project are in the list, or it has none.
    has_project: bool,
    /// The core is older than this page.
    missing: bool,
    switches: Switches,
    /// Why they could not be read, in the core's words.
    error: Option<SharedString>,
    /// The page was drawn since they were last asked for.
    drawn: bool,
    following: Option<Task<()>>,
}

impl Hooks {
    pub fn new(core: Option<Core>) -> Self {
        Hooks {
            core,
            cores: 0,
            project: None,
            list: None,
            has_project: false,
            missing: false,
            switches: Switches::default(),
            error: None,
            drawn: false,
            following: None,
        }
    }

    pub fn core(&self) -> Option<&Core> {
        self.core.as_ref()
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.cores += 1;
        (self.list, self.has_project, self.missing, self.error, self.following) = (None, false, false, None, None);
        self.switches.forget();
        cx.notify();
    }

    /// Whether there is a page of them: an older core knows nothing of it.
    pub fn is_missing(&self) -> bool {
        self.missing
    }

    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// Whether what the page says of the project is of this one.
    pub fn has_project(&self) -> bool {
        self.has_project
    }

    /// The list as the person has just put it.
    pub fn page(&self) -> Option<Page> {
        self.list.as_ref().map(|list| Page::read(list, &self.switches))
    }

    /// Whether one of them comes with the plugin `id`.
    pub fn come_with(&self, id: &str) -> bool {
        !self.missing && self.list.iter().flat_map(|list| &list.hooks).any(|hook| hook.source.id.as_deref() == Some(id))
    }

    /// Lists the hooks of another project with the others.
    pub fn choose(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        if self.project == project {
            return;
        }
        (self.project, self.has_project) = (project, false);
        if let Some(list) = &mut self.list {
            list.hooks.retain(|hook| hook.source.kind != HookSourceKind::Project);
            list.folder = None;
        }
        self.read(cx);
        cx.notify();
    }

    /// Reads them again and again while the page is on the screen. It stops once the page was not drawn since the last answer.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        self.drawn = true;
        if self.core.is_none() || self.following.is_some() || self.missing {
            return;
        }
        self.following = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, cx| {
                    if !std::mem::take(&mut this.drawn) || this.missing {
                        this.following = None;
                        return None;
                    }
                    this.ask(cx)
                });
                let Ok(Some(asked)) = asked else { break };
                asked.await;
                cx.background_executor().timer(LATER).await;
            }
        }));
    }

    /// The core has told of a change. What nobody looks at is read when it is shown.
    pub fn changed(&mut self, cx: &mut Context<Self>) {
        if self.following.is_some() {
            self.read(cx);
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if let Some(asked) = self.ask(cx) {
            asked.detach();
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let core = self.core.clone()?;
        let (number, cores, project) = (self.switches.read(), self.cores, self.project.clone());
        let asked = core.spawn({
            let (client, project) = (core.client.clone(), project.clone());
            async move { hooks::list(&*client, project.as_deref()).await }
        });
        Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                if this.cores == cores && this.project == project {
                    this.answered(number, answer);
                }
                // It also has the page drawn again, by which the next read knows that it is on the screen.
                cx.notify();
            });
        }))
    }

    fn answered(&mut self, number: usize, answer: Option<Result<HooksList, ClientError>>) {
        if !self.switches.answered(number) {
            return;
        }
        match answer {
            Some(Ok(list)) => (self.list, self.has_project, self.error) = (Some(list), true, None),
            Some(Err(error)) if hooks::is_missing(&error) => (self.list, self.missing) = (None, true),
            Some(Err(error)) => {
                log::warn!("reading the hooks: {error}");
                if self.list.is_none() {
                    self.error = Some(error_text(&error).into());
                }
            }
            None => {}
        }
    }

    /// Has the core make `change`, which is shown from now on. A refusal stands at what was to be changed.
    pub fn make(&mut self, change: Change, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        if !self.switches.begin(&change) {
            return;
        }
        cx.notify();
        let cores = self.cores;
        let asked = made(&core, &change);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                if this.cores != cores {
                    return;
                }
                settle(&mut this.switches, &change, answer);
                this.read(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

/// Asks the core for `change`.
pub fn made(core: &Core, change: &Change) -> impl Future<Output = Option<Result<(), ClientError>>> + Send + 'static + use<> {
    let (client, change) = (Arc::clone(&core.client), change.clone());
    core.spawn(async move { hooks::make(&*client, &change).await })
}

/// Notes what became of `change`.
pub fn settle(switches: &mut Switches, change: &Change, answer: Option<Result<(), ClientError>>) {
    match answer {
        // Without an answer the link has ended, and another list comes with the next one.
        Some(Ok(())) | None => switches.made(change),
        Some(Err(error)) => {
            log::warn!("{}: {error}", change.call().0);
            switches.refused(change, error_text(&error));
        }
    }
}
