//! The layer folder is one lock scope: a rename checks two names and creation checks every spelling.
use std::io::{self, Read, Write};

use mixdog_app_protocol::v2::params::{
    InstructionsDeletePromptLayerParams, InstructionsListPromptLayersParams, InstructionsMatchPromptLayerParams, InstructionsSavePromptLayerParams,
};
use mixdog_core_config::config::model_family::families;
use mixdog_core_config::config::prompt_layers::{
    LayerKeys, PromptLayerSpec, layer_id, prompt_layer_dir, serialize, strip_frontmatter, switchable, unclosed_frontmatter,
};
use mixdog_fsio::ReadProof;
use mixdog_rt::InLane;
use sha2::{Digest, Sha256};

use super::*;

const EXISTS: &str = "PROMPT_LAYER_EXISTS";

fn exists(id: &str) -> CoreError {
    coded(DOMAIN, EXISTS, format!("{EXISTS}: prompt layer \"{id}\" already exists"))
}

fn conflict(id: &str) -> CoreError {
    coded(DOMAIN, CONFLICT, format!("{CONFLICT}: \"{id}\" changed since it was loaded"))
}

fn valid_id(raw: &str) -> Result<String, CoreError> {
    layer_id(raw).ok_or_else(|| bad_argument("invalid prompt layer name".into()))
}

fn selectors(name: &str, values: Option<Vec<String>>) -> Result<Option<Vec<String>>, CoreError> {
    let Some(values) = values else { return Ok(None) };
    if (values.is_empty() && name != "plugins") || values.len() > 50 {
        return Err(bad_argument(format!("{name} must contain 1 to 50 items")));
    }
    let mut items = Vec::new();
    for value in values {
        let item = js_trim(&value);
        let item = if name == "families" { item.to_ascii_lowercase() } else { item.to_owned() };
        if item.is_empty()
            || item.starts_with('#')
            || value.contains([',', '[', ']', '\'', '"', '\0', '\r', '\n', '\u{2028}', '\u{2029}'])
            || (name == "families" && !item.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        {
            return Err(bad_argument(format!("invalid prompt layer {name} item")));
        }
        if !items.contains(&item) {
            items.push(item);
        }
    }
    Ok(Some(items))
}

fn switches(values: Option<Vec<String>>) -> Result<Vec<String>, CoreError> {
    let values = values.unwrap_or_default();
    if values.len() > 100 || values.iter().any(|key| !switchable(key)) {
        return Err(bad_argument("expected at most 100 switchable base instructions".into()));
    }
    Ok(values)
}

fn file_error(error: io::Error) -> CoreError {
    bad_argument(format!("prompt layer: {error}"))
}

fn names(lane: &impl ReadProof, folder: &Path) -> Result<Vec<String>, CoreError> {
    match mixdog_fsio::metadata(lane, folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(file_error(e)),
        Ok(meta) if !meta.is_dir() => return Err(bad_argument("prompt-layers must be a directory".into())),
        Ok(_) => {}
    }
    let mut names = Vec::new();
    for entry in mixdog_fsio::read_dir(lane, folder).map_err(file_error)? {
        if let Ok(name) = entry.map_err(file_error)?.file_name().into_string() {
            names.push(name);
        }
    }
    Ok(names)
}

fn regular(lane: &impl ReadProof, path: &Path) -> Result<bool, CoreError> {
    match mixdog_fsio::symlink_metadata(lane, path) {
        Ok(meta) => Ok(meta.is_file()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(file_error(e)),
    }
}

struct Layer {
    state: Value,
    rank: u8,
    raw: Option<String>,
}

/// Hash every byte, including bytes beyond the editor's limit, without keeping an oversized file in memory.
fn read_bytes(mut file: mixdog_fsio::File) -> io::Result<(Vec<u8>, Sha256)> {
    let mut bytes = Vec::new();
    (&mut file).take((FILE_MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    let mut hash = Sha256::new_with_prefix(&bytes);
    if bytes.len() > FILE_MAX_BYTES {
        io::copy(&mut file, &mut hash)?;
    }
    Ok((bytes, hash))
}

impl Layer {
    fn read(lane: &impl ReadProof, folder: &Path, id: &str) -> Result<Option<Self>, CoreError> {
        let path = folder.join(format!("{id}.md"));
        if !regular(lane, &path)? {
            return Ok(None);
        }
        let read = mixdog_fsio::File::open(lane, &path).and_then(read_bytes);
        Ok(Some(Self::from_read(&path, id, read)))
    }

    fn from_read(path: &Path, id: &str, read: io::Result<(Vec<u8>, Sha256)>) -> Self {
        let (text, digest) = match read {
            Ok((bytes, hash)) => (decode_file(&bytes), format!("{:x}", hash.finalize())),
            Err(_) => (Err("unreadable"), String::new()),
        };
        let mut problem = text.as_ref().err().copied();
        let raw = text.ok();
        let markdown = js_trim(raw.as_deref().unwrap_or_default());
        let keys = LayerKeys::read(markdown);
        let body = if unclosed_frontmatter(markdown) {
            problem = Some("unclosed");
            raw.clone().unwrap_or_default()
        } else {
            let body = strip_frontmatter(markdown);
            if problem.is_none()
                && body.is_empty()
                && keys.skill.is_none()
                && keys.plugins.as_ref().is_none_or(Vec::is_empty)
                && keys.base_on.is_empty()
                && keys.base_off.is_empty()
            {
                problem = Some("empty");
            }
            body
        };
        let revision = instruction_revision(problem.is_none(), problem, &digest);
        let mut state = json!({
            "id": id, "path": path.to_string_lossy(), "revision": revision, "enabled": keys.enabled,
            "families": keys.families, "models": keys.models, "providers": keys.providers, "body": body,
            "skill": keys.skill, "plugins": keys.plugins, "baseOn": keys.base_on, "baseOff": keys.base_off,
        });
        if let Some(problem) = problem {
            state["problem"] = json!(problem);
        }
        Self { state, rank: keys.rank(), raw }
    }
}

fn list(lane: &impl ReadProof, folder: &Path) -> Result<Value, CoreError> {
    let mut layers = Vec::new();
    for name in names(lane, folder)? {
        if let Some(id) = name.strip_suffix(".md")
            && let Some(layer) = Layer::read(lane, folder, id)?
        {
            layers.push((layer.rank, name, layer.state));
        }
    }
    layers.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.encode_utf16().cmp(b.1.encode_utf16())));
    let layers = layers.into_iter().map(|(_, _, state)| state).collect::<Vec<_>>();
    Ok(json!({ "folder": folder.to_string_lossy(), "families": families().collect::<Vec<_>>(), "layers": layers }))
}

fn remove(lane: &InLane<DurabilityIo>, path: &Path) -> Result<(), CoreError> {
    if !regular(lane, path)? {
        return Err(bad_argument("prompt layer is not a regular file".into()));
    }
    mixdog_fsio::remove_file(lane, path).map_err(file_error)
}

/// A suffix on the final name can exceed the file system's byte limit for an 80-character name.
/// Publish a short, synced sibling by rename for an edit or by exclusive link for a new name.
fn publish(lane: &InLane<DurabilityIo>, folder: &Path, id: &str, bytes: &[u8], replace: bool) -> Result<(), CoreError> {
    let path = folder.join(format!("{id}.md"));
    mixdog_fsio::create_dir_all(lane, folder).map_err(file_error)?;
    let temp = folder.join(format!(".coy-tmp-{}", uuid::Uuid::new_v4()));
    let mut file = mixdog_statefile::create_new(lane, &temp, mixdog_statefile::Access::Inherit, 0o600).map_err(file_error)?;
    let result = (|| {
        file.write_all(bytes).map_err(file_error)?;
        file.sync_all(lane).map_err(file_error)?;
        drop(file);
        if replace {
            if !regular(lane, &path)? {
                return Err(conflict(id));
            }
            mixdog_statefile::rename_with_retry(lane, &temp, &path).map_err(file_error)
        } else {
            mixdog_fsio::hard_link(lane, &temp, &path).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { exists(id) } else { file_error(e) })
        }
    })();
    if !replace || result.is_err() {
        mixdog_fsio::remove_file(lane, &temp).map_err(file_error)?;
    }
    result
}

fn finish_rename(lane: &InLane<DurabilityIo>, old: &Path, new: &Path) -> Result<(), CoreError> {
    if let Err(error) = remove(lane, old) {
        remove(lane, new)?;
        return Err(error);
    }
    Ok(())
}

fn rename_reference(lane: &InLane<DurabilityIo>, folder: &Path, id: &str, old: &str, new: &str) -> Result<(), CoreError> {
    let Some(layer) = Layer::read(lane, folder, id)? else { return Ok(()) };
    let raw = layer.raw.ok_or_else(|| bad_argument("cannot read layer".into()))?;
    let Some(rendered) = mixdog_core_config::config::prompt_layers::rename_reference(&raw, old, new) else { return Ok(()) };
    if rendered.len() > FILE_MAX_BYTES {
        return Err(bad_argument("renamed reference would exceed 256 KB".into()));
    }
    publish(lane, folder, id, rendered.as_bytes(), true)
}

struct Save {
    id: String,
    previous: Option<String>,
    expected: Option<Value>,
    spec: PromptLayerSpec,
    keep_skill: bool,
    keep_plugins: bool,
    keep_base_on: bool,
    keep_base_off: bool,
}

impl Save {
    fn write(self, lane: &InLane<DurabilityIo>, folder: &Path) -> Result<Value, CoreError> {
        let id = &self.id;
        let old_id = self.previous.as_ref().unwrap_or(id);
        let renaming = old_id != id;
        let editing = self.expected.is_some() || renaming;
        let entries = names(lane, folder)?;
        let old_name = format!("{old_id}.md");
        let name = format!("{id}.md");
        let before = if editing {
            if !entries.contains(&old_name) {
                return Err(conflict(old_id));
            }
            let before = Layer::read(lane, folder, old_id)?.ok_or_else(|| conflict(old_id))?;
            let expected = self.expected.as_ref().ok_or_else(|| conflict(old_id))?;
            InstructionsService::assert_current(Some(expected), &before.state, old_id)?;
            Some(before)
        } else {
            None
        };
        let folded = name.to_lowercase();
        if (!editing || renaming) && entries.iter().any(|entry| (!editing || entry != &old_name) && entry.to_lowercase() == folded) {
            return Err(exists(id));
        }
        let raw = before.as_ref().and_then(|layer| layer.raw.as_deref());
        let mut spec = self.spec;
        // Inherit omitted keys from the revision checked under the folder lock.
        let mut renamed_general = false;
        if let Some(raw) = raw {
            let keys = LayerKeys::read(js_trim(raw));
            renamed_general = renaming && keys.is_general();
            if self.keep_base_on {
                spec.base_on = keys.base_on;
            }
            if self.keep_base_off {
                spec.base_off = keys.base_off;
            }
            if self.keep_skill {
                spec.skill = keys.skill;
            }
            if self.keep_plugins {
                spec.plugins = keys.plugins;
            }
        }
        let changes = |spec: &PromptLayerSpec| !spec.base_on.is_empty() || !spec.base_off.is_empty();
        if changes(&spec) && spec.families.is_none() && spec.models.is_none() && spec.providers.is_none() {
            return Err(bad_argument("general layers cannot switch base instructions".into()));
        }
        // One that a hand has since given a model is no base instruction any more. Its switch goes: the page does not show it, so nobody
        // could take it out. A deleted text stays named, for it may come back.
        for list in [&mut spec.base_on, &mut spec.base_off] {
            let mut kept = Vec::new();
            for key in std::mem::take(list) {
                let layer = key.strip_prefix("layer/").filter(|target| entries.contains(&format!("{target}.md")));
                let raw = layer.map(|target| Layer::read(lane, folder, target)).transpose()?.flatten().and_then(|layer| layer.raw);
                if raw.is_none_or(|raw| LayerKeys::read(js_trim(&raw)).is_general()) {
                    kept.push(key);
                }
            }
            *list = kept;
        }
        if !changes(&spec) && spec.body.is_empty() && spec.skill.is_none() && spec.plugins.as_ref().is_none_or(Vec::is_empty) {
            return Err(bad_argument("prompt layer needs text, a skill, a plugin or a switch".into()));
        }
        let rendered = serialize(&spec, raw);
        if rendered.len() > FILE_MAX_BYTES {
            return Err(bad_argument("prompt layer file is larger than 256 KB".into()));
        }
        let path = folder.join(&name);
        let old = folder.join(&old_name);
        // On a case-insensitive volume both names already address the same file. Never unlink the new spelling.
        let alias = renaming && old_name.to_lowercase() == folded && regular(lane, &path)?;
        if alias {
            mixdog_fsio::rename(lane, &old, &path).map_err(file_error)?;
        }
        if let Err(error) = publish(lane, folder, id, rendered.as_bytes(), editing && (!renaming || alias)) {
            if alias {
                mixdog_fsio::rename(lane, &path, &old).map_err(file_error)?;
            }
            return Err(error);
        }
        if renaming && !alias {
            finish_rename(lane, &old, &path)?;
        }
        if renamed_general {
            for entry in &entries {
                if entry != &old_name
                    && let Some(other) = entry.strip_suffix(".md")
                    && let Err(error) = rename_reference(lane, folder, other, old_id, id)
                {
                    tracing::warn!(?error, layer = other, "could not update a renamed prompt layer reference");
                }
            }
        }
        Layer::read(lane, folder, id)?.map(|layer| layer.state).ok_or_else(|| conflict(id))
    }
}

impl InstructionsService {
    pub(super) async fn list_prompt_layers(&self, req: &CoreRequest) -> Result<Value, CoreError> {
        let _: InstructionsListPromptLayersParams = decode(req)?;
        let folder = prompt_layer_dir(&self.paths.data_dir);
        on_lane(self.interactive, &req.ctx.cancel, move |lane| locked(&folder, || list(lane, &folder))).await?
    }

    pub(super) fn match_prompt_layer(req: &CoreRequest) -> Result<Value, CoreError> {
        let params: InstructionsMatchPromptLayerParams = decode(req)?;
        if params.candidates.len() > 5000 {
            return Err(bad_argument("at most 5000 prompt layer candidates".into()));
        }
        let keys = LayerKeys { families: params.families, models: params.models, providers: params.providers, ..LayerKeys::default() };
        let matches: Vec<bool> = params.candidates.iter().map(|c| keys.apply(&c.provider, &c.model)).collect();
        Ok(json!({ "matches": matches }))
    }

    pub(super) async fn save_prompt_layer(&self, req: &CoreRequest) -> Result<Value, CoreError> {
        let params: InstructionsSavePromptLayerParams = decode(req)?;
        let input = params.input;
        let id = valid_id(&input.id)?;
        // A file that a hand named against the rules can still be edited under a new name, or deleted: an id is looked up among
        // the folder's own entries, never joined to a path before that.
        let previous = input.previous_id;
        let body = js_trim(&input.body.replace("\r\n", "\n")).to_owned();
        if body.contains('\0') {
            return Err(bad_argument("prompt layer body must be plain text".into()));
        }
        let keep_skill = input.skill.is_none();
        let keep_plugins = input.plugins.is_none();
        let keep_base_on = input.base_on.is_none();
        let keep_base_off = input.base_off.is_none();
        let skill = input.skill.flatten();
        if skill.as_ref().is_some_and(|s| s.chars().count() > 200 || s.contains(char::is_control) || s.contains(['\u{2028}', '\u{2029}'])) {
            return Err(bad_argument("prompt layer skill must be one line of at most 200 characters".into()));
        }
        let spec = PromptLayerSpec {
            enabled: input.enabled,
            families: selectors("families", input.families)?,
            models: selectors("models", input.models)?,
            providers: selectors("providers", input.providers)?,
            skill: skill.map(|s| js_trim(&s).trim_matches(['\'', '"']).trim().to_owned()).filter(|s| !s.is_empty()),
            plugins: selectors("plugins", input.plugins.flatten())?,
            base_on: switches(input.base_on.flatten())?,
            base_off: switches(input.base_off.flatten())?,
            body,
        };
        let expected = raw_expected_revision(req.params.get("input")).filter(|v| !v.is_null());
        let save = Save { id: id.clone(), previous, expected, spec, keep_skill, keep_plugins, keep_base_on, keep_base_off };
        let folder = prompt_layer_dir(&self.paths.data_dir);
        let replay = folder.clone();
        self.ops_run(
            req,
            || async move {
                let state = on_lane(self.durability, &req.ctx.cancel, move |lane| locked(&folder, || save.write(lane, &folder))).await??;
                self.changed.changed().await;
                Ok(state)
            },
            || async move {
                on_lane(self.interactive, &req.ctx.cancel, move |lane| {
                    locked(&replay, || {
                        if !names(lane, &replay)?.contains(&format!("{id}.md")) {
                            return Err(conflict(&id));
                        }
                        Layer::read(lane, &replay, &id)?.map(|layer| layer.state).ok_or_else(|| conflict(&id))
                    })
                })
                .await?
            },
        )
        .await
    }

    pub(super) async fn delete_prompt_layer(&self, req: &CoreRequest) -> Result<Value, CoreError> {
        let params: InstructionsDeletePromptLayerParams = decode(req)?;
        let id = params.id;
        let expected = raw_expected_revision(Some(&req.params));
        let folder = prompt_layer_dir(&self.paths.data_dir);
        let answer = json!({ "id": id, "deleted": true });
        let replay = answer.clone();
        self.ops_run(
            req,
            || async move {
                on_lane(self.durability, &req.ctx.cancel, move |lane| {
                    locked(&folder, || {
                        let name = format!("{id}.md");
                        if !names(lane, &folder)?.contains(&name) {
                            return Err(conflict(&id));
                        }
                        let layer = Layer::read(lane, &folder, &id)?.ok_or_else(|| conflict(&id))?;
                        Self::assert_current(expected.as_ref(), &layer.state, &id)?;
                        remove(lane, &folder.join(name))
                    })
                })
                .await??;
                self.changed.changed().await;
                Ok(answer)
            },
            || async move { Ok(replay) },
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_layer_has_no_body_and_a_distinct_revision() {
        let path = Path::new("example.md");
        let refused = Layer::from_read(path, "example", Err(io::ErrorKind::PermissionDenied.into()));
        let empty = Layer::from_read(path, "example", Ok((Vec::new(), Sha256::new())));
        assert_eq!(refused.state["problem"], "unreadable");
        assert_eq!(refused.state["body"], "");
        assert_ne!(refused.state["revision"], empty.state["revision"]);
    }

    #[tokio::test]
    async fn rename_rolls_back_if_the_source_is_no_longer_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_owned();
        let tokens = mixdog_rt::testing::tokens();
        on_lane(tokens.durability_io, &mixdog_rt::CancellationToken::new(), move |lane| {
            let old = folder.join("old.md");
            let new = folder.join("new.md");
            publish(lane, &folder, "new", b"text", false).unwrap();
            mixdog_fsio::create_dir_all(lane, &old).unwrap();
            assert!(finish_rename(lane, &old, &new).is_err());
            assert!(mixdog_fsio::symlink_metadata(lane, &old).unwrap().is_dir());
            assert_eq!(mixdog_fsio::symlink_metadata(lane, &new).unwrap_err().kind(), io::ErrorKind::NotFound);
        })
        .await
        .unwrap();
    }
}
