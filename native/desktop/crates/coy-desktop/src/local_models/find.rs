//! The search on Hugging Face: a repository opens to its files, and a file to what it needs, its licence and its installation. The core asks
//! Hugging Face, and only for models that anybody may have.

use coy_i18n::Arg;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use serde::Deserialize;
use serde_json::{Value, json};

use super::rows::{Parts, file_name};
use super::status::{Fit, Model, Stands, Status, plain};
use super::{LocalModelsPanel, Place, refusal};
use crate::extensions::{call, line, opener, title};
use crate::search_field::{FieldEvent, SearchField, clear_button, plate};
use crate::strings::{size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::workbench::long::grouped;

const SEARCH: &str = "localProvider/searchLocalProviderModels";
const INSPECT: &str = "localProvider/inspectHuggingFaceModel";
const REGISTER: &str = "localProvider/registerHuggingFaceModel";

const NOT_FOUND: &str = "The search on Hugging Face failed.";
/// The core does not say which of these it is.
const NOT_OPENED: &str = "The model could not be read. It has to be public, open to everyone and with a license.";
const CONNECTION: &str = "Check the internet connection, then try again.";
const NOT_REGISTERED: &str = "The model could not be added.";

/// What Hugging Face has under a name.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Hit {
    repository: String,
    downloads: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct File {
    filename: String,
    size_bytes: Option<u64>,
    sha256: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Repository {
    license: String,
    files: Vec<File>,
    files_truncated: bool,
}

/// A file as the core has looked at it. It holds what it has seen for a quarter of an hour.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Preview {
    preview_id: String,
    model: Model,
    download_bytes: u64,
    license_url: String,
}

/// An answer that is waited for.
enum Read<T> {
    Waits(#[expect(dead_code, reason = "without it nobody waits")] Task<()>),
    /// Why there is none, if the core says so.
    Failed(Option<SharedString>),
    Is(T),
}

struct Chosen {
    file: String,
    preview: Read<Preview>,
    /// The person has accepted the licence.
    adding: bool,
}

struct Open {
    repository: String,
    files: Read<Repository>,
    chosen: Option<Chosen>,
}

#[derive(Default)]
pub(super) struct Find {
    field: Option<(Entity<SearchField>, Subscription)>,
    hits: Option<Read<Vec<Hit>>>,
    open: Option<Open>,
}

impl Find {
    /// What an earlier core was asked is not answered any more.
    pub(super) fn relink(&mut self) {
        (self.hits, self.open) = (None, None);
    }

    fn chosen(&mut self, file: &str) -> Option<&mut Chosen> {
        self.open.as_mut()?.chosen.as_mut().filter(|chosen| chosen.file == file)
    }

    /// The model whose way to this computer is shown here, and so not in the list as well.
    pub(super) fn shows(&self, status: &Status) -> Option<&str> {
        let Read::Is(preview) = &self.open.as_ref()?.chosen.as_ref()?.preview else { return None };
        status.models.iter().any(|model| model.id == preview.model.id).then_some(&preview.model.id)
    }
}

/// The files that can be installed, the smallest first: no parts of a model that is split up, and nothing that only goes with one.
fn usable(files: Vec<File>) -> Vec<File> {
    let mut files: Vec<_> = files.into_iter().filter(|file| file.sha256.is_some() && file.size_bytes.is_some() && is_whole(&file.filename)).collect();
    files.sort_by_key(|file| file.size_bytes);
    files
}

fn is_whole(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    // `…-00001-of-00003.gguf`
    let is_part = name.trim_end_matches(".gguf").rsplit_once("-of-").is_some_and(|(before, all)| {
        let is_number = |text: &str| text.len() == 5 && text.bytes().all(|letter| letter.is_ascii_digit());
        is_number(all) && before.rsplit('-').next().is_some_and(is_number)
    });
    // The eyes of a model that sees, what guesses its next words, and the weights by which it was made smaller, in files of their own.
    let goes_along = name.contains("mmproj") || name.starts_with("mtp-") || name.ends_with("imatrix.gguf");
    !is_part && !goes_along
}

fn of<T: serde::de::DeserializeOwned>(answer: Option<Result<Value, ClientError>>, what: &str) -> Read<T> {
    match answer {
        Some(Ok(answer)) => match serde_json::from_value(plain(&answer)) {
            Ok(read) => Read::Is(read),
            Err(error) => {
                log::warn!("{what} does not read: {error}");
                Read::Failed(None)
            }
        },
        Some(Err(error)) => {
            log::warn!("{what}: {error}");
            Read::Failed(refusal(&error))
        }
        None => Read::Failed(None),
    }
}

impl LocalModelsPanel {
    /// Asks the core, and has `takes` put what it answers in its place. Whoever asks for something else does not wait for it any more.
    fn look(
        &self,
        method: &'static str,
        params: Value,
        takes: impl FnOnce(&mut Self, Option<Result<Value, ClientError>>) + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Task<()>> {
        let core = self.core.as_ref()?;
        let asked = core.spawn_while_wanted(call(core.client.clone(), method, params));
        Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                takes(panel, answer);
                cx.notify();
            });
        }))
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let typed = self.find.field.as_ref().map(|(field, _)| field.read(cx).text().trim().to_owned()).unwrap_or_default();
        self.find.open = None;
        self.find.hits = None;
        if !typed.is_empty() {
            let takes = |panel: &mut Self, answer: Option<Result<Value, ClientError>>| {
                let answer = answer.map(|answer| answer.map(|mut answer| answer["models"].take()));
                panel.find.hits = Some(of(answer, SEARCH));
            };
            self.find.hits = self.look(SEARCH, json!({ "query": typed }), takes, cx).map(Read::Waits);
        }
        cx.notify();
    }

    /// Opens a repository, or closes the one that is open.
    fn turn(&mut self, repository: String, cx: &mut Context<Self>) {
        cx.notify();
        if self.find.open.take().is_some_and(|open| open.repository == repository) {
            return;
        }
        let takes = |panel: &mut Self, answer| {
            if let Some(open) = &mut panel.find.open {
                open.files = match of::<Repository>(answer, INSPECT) {
                    Read::Is(read) => Read::Is(Repository { files: usable(read.files), ..read }),
                    other => other,
                };
            }
        };
        let files = self.look(INSPECT, json!({ "options": { "repository": repository } }), takes, cx).map(Read::Waits);
        self.find.open = files.map(|files| Open { repository, files, chosen: None });
    }

    /// Opens a file, or closes the one that is open.
    fn choose(&mut self, file: String, cx: &mut Context<Self>) {
        cx.notify();
        let was_open = self.find.open.as_mut().and_then(|open| open.chosen.take()).is_some_and(|chosen| chosen.file == file);
        if !was_open {
            self.inspect(file, cx);
        }
    }

    /// Has the core look at a file.
    fn inspect(&mut self, file: String, cx: &mut Context<Self>) {
        let Some(open) = &self.find.open else { return };
        let params = json!({ "options": { "repository": open.repository, "filename": file } });
        let takes = |panel: &mut Self, answer| {
            if let Some(chosen) = panel.find.open.as_mut().and_then(|open| open.chosen.as_mut()) {
                chosen.preview = of(answer, INSPECT);
            }
        };
        let preview = self.look(INSPECT, params, takes, cx).map(Read::Waits);
        if let Some(open) = &mut self.find.open {
            open.chosen = preview.map(|preview| Chosen { file, preview, adding: false });
        }
    }

    /// The person has accepted the licence with the button: the core takes the model into its list, and it is installed as any other.
    fn accept(&mut self, file: String, preview_id: &str, cx: &mut Context<Self>) {
        let (Some(core), link) = (self.core.clone(), self.link) else { return };
        let params = json!({ "previewId": preview_id, "licenseAccepted": true });
        let asked = core.spawn(call(core.client.clone(), REGISTER, params));
        self.trouble = None;
        if let Some(chosen) = self.find.chosen(&file) {
            chosen.adding = true;
        }
        // Whatever is opened meanwhile, it is wanted.
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.link != link {
                    return;
                }
                let place = panel.find.chosen(&file).map(|chosen| {
                    chosen.adding = false;
                    if let Read::Is(preview) = &chosen.preview { preview.model.id.clone() } else { String::new() }
                });
                match answer {
                    Some(Ok(answer)) => {
                        if let Some(id) = answer["model"]["id"].as_str() {
                            panel.install(id.to_owned(), cx);
                        }
                    }
                    Some(Err(error)) => {
                        // What the core has seen of the file may be too old for it. It looks at it once more, for the next press.
                        if let Some(id) = place {
                            panel.inspect(file, cx);
                            panel.fail(Place::Model(id), NOT_REGISTERED, &error, cx);
                        }
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<SearchField> {
        if let Some((field, _)) = &self.find.field {
            return field.clone();
        }
        let words = t(cx, "Name of a model");
        let field = cx.new(|cx| SearchField::new(words, window, cx));
        let subscription = cx.subscribe_in(&field, window, |this, field, event: &FieldEvent, window, cx| match event {
            FieldEvent::Enter { .. } => this.search(cx),
            FieldEvent::Escape => field.update(cx, |field, cx| field.set_text("", window, cx)),
            // What was found goes with the last letter of what was looked for.
            FieldEvent::Typed if field.read(cx).text().is_empty() => this.search(cx),
            FieldEvent::Typed => cx.notify(),
            FieldEvent::Move(_) => {}
        });
        self.find.field = Some((field.clone(), subscription));
        field
    }

    pub(super) fn find(&mut self, status: &Status, app: &AppTheme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let field = self.field(window, cx);
        let can = !field.read(cx).text().trim().is_empty() && !matches!(self.find.hits, Some(Read::Waits(_)));
        let search = widgets::button("search-models", t(cx, "Search"), Look::Plain, can, app)
            .when(can, |button| button.on_click(cx.listener(|this, _, _, cx| this.search(cx))));
        let field = plate(&field, Some(IconName::Search), clear_button(&field, app, cx), app);
        let head = v_flex().w_full().gap(px(10.)).child(widgets::heading(t(cx, "Find on Hugging Face"), app));
        let head = head.child(h_flex().w_full().gap(px(8.)).child(div().flex_1().min_w_0().child(field)).child(search));
        let quiet = |words: &str, cx: &App| widgets::muted(t(cx, words), app).px(px(4.)).into_any_element();
        let found = match &self.find.hits {
            None => None,
            Some(Read::Waits(_)) => Some(quiet("Searching…", cx)),
            Some(Read::Failed(why)) => {
                let why = why.clone().unwrap_or_else(|| t(cx, CONNECTION));
                Some(widgets::error_notice(t(cx, NOT_FOUND), Some(why), app).into_any_element())
            }
            Some(Read::Is(hits)) if hits.is_empty() => Some(quiet("No results", cx)),
            Some(Read::Is(hits)) => {
                let rows = hits.iter().enumerate().map(|(at, hit)| self.hit(status, hit, at + 1 == hits.len(), app, cx)).collect();
                Some(widgets::card(rows, app).into_any_element())
            }
        };
        head.children(found)
    }

    /// A row that is folded out by a press on it.
    fn folds(id: String, name: SharedString, says: Option<SharedString>, is_open: bool, app: &AppTheme) -> Stateful<Div> {
        let mark = Icon::new(if is_open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(14.)).flex_none().text_color(app.icon_muted);
        let says = says.map(|says| widgets::quiet(widgets::facts_at_end([fact(says)]), app).flex_none());
        let words = title(name.clone(), app).flex_1().min_w_0().truncate();
        let words = h_flex().w_full().gap(px(8.)).child(mark).child(words).children(says);
        opener(id.into(), app).role(Role::Button).aria_label(name).aria_expanded(is_open).child(words)
    }

    fn hit(&self, status: &Status, hit: &Hit, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let open = self.find.open.as_ref().filter(|open| open.repository == hit.repository);
        let says = t_with(cx, "{{number}} downloads", &[("number", Arg::Str(&grouped(hit.downloads.max(0.) as usize)))]);
        let name = hit.repository.clone();
        let opens = Self::folds(format!("repository-{name}"), name.clone().into(), Some(says), open.is_some(), app)
            .on_click(cx.listener(move |this, _, _, cx| this.turn(name.clone(), cx)));
        let below = open.map(|open| self.files(status, open, app, cx));
        let row = v_flex().w_full().when(!last, |row| row.border_b_1().border_color(app.border_muted));
        row.child(line(opens, None, true, app)).children(below).into_any_element()
    }

    fn files(&self, status: &Status, open: &Open, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        // Below the name of the repository, not below its mark.
        let place = v_flex().w_full().pl(px(22.)).pb(px(10.));
        match &open.files {
            Read::Waits(_) => place.child(widgets::muted(t(cx, "Loading…"), app)),
            Read::Failed(why) => place.child(Self::unread(why.as_ref(), app, cx)),
            Read::Is(read) if read.files.is_empty() => place.child(widgets::muted(t(cx, "No file that can be installed"), app)),
            Read::Is(read) => {
                let rows = read.files.iter().enumerate().map(|(at, file)| self.file(status, open, read, file, at + 1 == read.files.len(), app, cx));
                let rows: Vec<_> = rows.collect();
                let more = read.files_truncated.then(|| widgets::muted(t(cx, "Only the first 200 files are shown."), app).pt(px(8.)));
                place.children(rows).children(more)
            }
        }
    }

    fn unread(why: Option<&SharedString>, app: &AppTheme, cx: &App) -> Div {
        let why = why.cloned().unwrap_or_else(|| t(cx, CONNECTION));
        widgets::error_notice(t(cx, NOT_OPENED), Some(why), app)
    }

    #[expect(clippy::too_many_arguments, reason = "a row of a row of a list")]
    fn file(&self, status: &Status, open: &Open, read: &Repository, file: &File, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let chosen = open.chosen.as_ref().filter(|chosen| chosen.file == file.filename);
        let name = file.filename.clone();
        let opens = Self::folds(format!("file-{name}"), file_name(&name), file.size_bytes.map(|bytes| size(bytes).into()), chosen.is_some(), app)
            .on_click(cx.listener(move |this, _, _, cx| this.choose(name.clone(), cx)));
        let below = chosen.map(|chosen| {
            let place = v_flex().w_full().pl(px(22.)).pb(px(6.));
            match &chosen.preview {
                Read::Waits(_) => place.child(widgets::muted(t(cx, "Checking…"), app)),
                Read::Failed(why) => place.child(Self::unread(why.as_ref(), app, cx)),
                Read::Is(preview) => place.child(self.preview(status, chosen, preview, &read.license, app, cx)),
            }
        });
        let row = v_flex().w_full().when(!last, |row| row.border_b_1().border_color(app.border_muted));
        row.child(line(opens, None, true, app)).children(below).into_any_element()
    }

    /// What a file needs, whose terms it comes with, and its installation or how far that is.
    fn preview(&self, status: &Status, chosen: &Chosen, preview: &Preview, license: &str, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        // Once the core has it in its list, that says how it stands.
        let model = status.models.iter().find(|model| model.id == preview.model.id);
        let link = widgets::link("model-license", t_with(cx, "License: {{name}}", &[("name", Arg::Str(license))]), preview.license_url.clone(), app);
        let looked = Model { size_bytes: preview.download_bytes, ..preview.model.clone() };
        let link = widgets::Fact::drawn(license.chars().count(), link);
        let head = div().w_full().child(widgets::quiet(widgets::facts_in_lines(Self::about(status, &looked, app, cx).chain([link])), app));
        let mut parts = match model {
            Some(model) if model.installed => Parts { says: Some(widgets::muted(t(cx, "Installed"), app)), ..Parts::default() },
            Some(model) => self.model_parts(&self.stands(status, model), model, false, app, cx),
            None if status.fit(&looked) == Fit::TooLarge => Parts::default(),
            // Between the core's answer and its list.
            None if self.asked.contains(&Place::Model(looked.id.clone())) || self.wishes.contains(&looked.id) => {
                self.model_parts(&Stands::Waits, &looked, false, app, cx)
            }
            None => {
                let (file, id) = (chosen.file.clone(), preview.preview_id.clone());
                let accept = widgets::button("accept-license", t(cx, "Accept license and install"), Look::Plain, !chosen.adding, app)
                    .when(!chosen.adding, |button| button.on_click(cx.listener(move |this, _, _, cx| this.accept(file.clone(), &id, cx))));
                Parts { buttons: vec![accept.into_any_element()], ..Parts::default() }
            }
        };
        parts.notice = self.trouble_at(&Place::Model(looked.id), app).or(parts.notice);
        parts.row(head, true, app)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{CONNECTION, File, NOT_FOUND, NOT_OPENED, NOT_REGISTERED, Preview, is_whole, usable};
    use crate::local_models::status::{Fit, tests::status};
    use crate::strings::tests::untranslated;

    #[test]
    fn only_files_that_are_a_whole_model_are_shown() {
        for whole in ["Qwen3-8B-Q4_K_M.gguf", "BF16/model.gguf", "one-of-us.gguf", "model-00001-of-3.gguf"] {
            assert!(is_whole(whole), "{whole}");
        }
        for other in [
            "Q8/model-00001-of-00003.gguf",
            "MODEL-00002-OF-00002.GGUF",
            "mmproj-model-f16.gguf",
            "gemma-mmproj-F16.gguf",
            "MTP/mtp-x-BF16.gguf",
            "x.imatrix.gguf",
        ] {
            assert!(!is_whole(other), "{other}");
        }
    }

    #[test]
    fn the_smallest_file_comes_first_and_one_without_a_hash_is_not_there() {
        let file = |name: &str, size: u64, sha256: Option<&str>| json!({ "filename": name, "sizeBytes": size, "sha256": sha256 });
        let files = json!([file("b.gguf", 9, Some("x")), file("a.gguf", 4, Some("x")), file("c.gguf", 1, None), file("mmproj-a.gguf", 2, Some("x"))]);
        let files = usable(serde_json::from_value::<Vec<File>>(files).unwrap());
        assert_eq!(files.iter().map(|file| file.filename.as_str()).collect::<Vec<_>>(), ["a.gguf", "b.gguf"]);
    }

    #[test]
    fn how_a_file_runs_is_judged_from_what_the_core_has_seen_in_it() {
        let seen = json!({ "previewId": "p", "downloadBytes": 5, "licenseUrl": "https://huggingface.co/o/n", "expiresAt": 1, "note": "…",
            "model": { "id": "hf-1", "name": "o/n", "estimatedVramBytes": 7_u64 << 30, "supportsFunctionCalling": null } });
        let preview: Preview = serde_json::from_value(seen).unwrap();
        let fit = |card, memory| status(card, memory, json!({})).fit(&preview.model);
        assert_eq!([fit(Some(8), 16), fit(Some(6), 16), fit(None, 16), fit(None, 8)], [Fit::Gpu, Fit::Split, Fit::Cpu, Fit::TooLarge]);
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        assert_eq!(untranslated([NOT_FOUND, NOT_OPENED, CONNECTION, NOT_REGISTERED, "Searching…", "No results"]), [""; 0]);
    }
}
