//! The editor and the prompt see the same usable files, including replacements and the shared partial.
use super::*;
use crate::config::prompt_layers::strip_frontmatter;
use mixdog_core_api::CoreError;
use mixdog_rt::{DurabilityIo, InLane};

/// It stands before the shared format, as a part of the text that a person can change.
pub const ANCHOR: &str = "Use this style for user-facing prose unless the user requests another format; it does not govern code or tool calls.";

#[derive(Default)]
pub struct Catalog {
    kinds: Vec<Kind>,
    common: String,
}

pub struct Kind {
    meta: Style,
    pub path: PathBuf,
    pub own: bool,
    selected: String,
}

impl Kind {
    pub fn id(&self) -> &str {
        &self.meta.id
    }

    pub fn label(&self) -> &str {
        &self.meta.label
    }

    pub fn description(&self) -> &str {
        &self.meta.description
    }

    pub fn common<'a>(&self, catalog: &'a Catalog) -> &'a str {
        if self.meta.shared { &catalog.common } else { "" }
    }

    /// All that is sent of it. What is kept apart from the shared format goes alone.
    pub fn body(&self, catalog: &Catalog) -> String {
        if !self.meta.shared {
            return self.selected.clone();
        }
        [ANCHOR, self.common(catalog), &self.selected].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
    }
}

impl Catalog {
    /// Add the shipped folder first. A file's name need not be its id.
    pub fn read(dirs: [&Path; 2], names: impl Fn(&Path) -> Vec<String>, read: impl Fn(&Path) -> Option<String>) -> Self {
        let mut catalog = Self::default();
        for (dir, user) in dirs.into_iter().zip([false, true]) {
            let mut files = names(dir);
            files.retain(|name| name.to_lowercase().ends_with(".md"));
            files.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            for name in files {
                let path = dir.join(&name);
                let Some(raw) = read(&path) else { continue };
                let raw = js_trim(&raw);
                let selected = strip_frontmatter(raw);
                if selected.is_empty() {
                    continue;
                }
                if name == "common.md" {
                    catalog.common = selected;
                    continue;
                }
                let Some(meta) = style_of(raw, &name, if user { "user" } else { "builtin" }) else { continue };
                let mut kind = Kind { meta, selected, path, own: user };
                if let Some(previous) = catalog.kinds.iter_mut().find(|k| k.id() == kind.id()) {
                    kind.own = previous.own;
                    *previous = kind;
                } else {
                    catalog.kinds.push(kind);
                }
            }
        }
        sort_by_meta(&mut catalog.kinds, |kind| &kind.meta);
        catalog
    }

    pub fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    pub fn chosen(&self, stored: Option<&Value>) -> Option<&Kind> {
        let find = |id| matching(id, &self.kinds, |kind| &kind.meta);
        find(&configured(stored)).or_else(|| find(DEFAULT_STYLE)).or_else(|| self.kinds.first())
    }
}

impl OutputStyles {
    pub fn selection(&self) -> Option<Value> {
        self.config.get("outputStyle")
    }

    /// Check the revision and write the text under the same config writer as `set` so two editors cannot both win.
    pub fn edit(&self, lane: &InLane<DurabilityIo>, save: impl FnOnce(Option<&Value>) -> Result<String, CoreError>) -> Result<(), CoreError> {
        self.config
            .shared
            .update_on(lane, |doc| {
                let id = save(doc.get("outputStyle")).map_err(super::super::ConfigError::Rejected)?;
                choose(doc, id);
                Ok(())
            })
            .map_err(super::super::service::core_error)?;
        Ok(())
    }
}
