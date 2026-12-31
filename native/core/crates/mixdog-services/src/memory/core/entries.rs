//! Public positions and text for the person's standing memory, without the tool's paging or prose.

use std::collections::{BTreeMap, HashMap};

use mixdog_app_protocol::v2::memory::{MemoryChange, MemoryEntry, MemoryGroup};
use mixdog_js::js_trim;
use serde_json::json;

use super::access::MemoryCaller;
use super::store::{CoreEntry, Edit};
use super::{index, store};
use crate::memory::error::{MemoryError, Result};
use crate::memory::pg::db::{Db, transaction};
use crate::memory::sensitive::SensitiveStore;

/// In characters. Every conversation carries these texts, so one of them is a paragraph at most.
const TEXT_LIMIT: u32 = 1000;
const TOPIC_LIMIT: u32 = 200;

pub(crate) type Projects = BTreeMap<String, (String, String)>;

pub(crate) async fn groups(db: &Db, projects: Projects) -> Result<Vec<MemoryGroup>> {
    let (directory, rows) = transaction(db, async |tx| index::with_entries(tx).await).await?;
    let mut pools = BTreeMap::from([(None, None)]);
    pools.extend(projects.into_iter().map(|(id, label)| (Some(id), Some(label))));
    let mut texts = HashMap::new();
    for row in rows {
        if row.get::<_, Option<String>>("agent_id").is_some() {
            continue;
        }
        pools.entry(row.get("project_id")).or_default();
        texts.insert(row.get::<_, i64>("id"), (row.get::<_, String>("element"), row.get::<_, String>("summary")));
    }
    let mut groups = Vec::new();
    for (project, label) in pools {
        let (name, folder) = label.unzip();
        let mut group = MemoryGroup { project, name, folder, revision: String::new(), entries: Vec::new() };
        if let Some(pool) = directory.get(&index::scope_key(group.project.as_deref(), None)) {
            group.revision.clone_from(&pool.revision);
            for (position, record) in pool.record_ids.iter().enumerate() {
                let Some((element, text)) = texts.remove(record) else { return Err(MemoryError::rejected("missing memory entry")) };
                let id = u32::try_from(position + 1).map_err(|_| MemoryError::rejected("too many memory entries"))?;
                group.entries.push(MemoryEntry { id, topic: has_topic(&element, &text).then_some(element), text });
            }
        }
        groups.push(group);
    }
    Ok(groups)
}

/// What the store has made out of the text itself is no topic.
fn has_topic(element: &str, text: &str) -> bool {
    element != text && element != store::derive_element(text)
}

fn field<'a>(sensitive: &SensitiveStore, text: &'a str, limit: u32) -> Result<&'a str> {
    let text = js_trim(text);
    if text.is_empty() {
        return Err(MemoryError::EntryEmpty);
    }
    if text.chars().count() > limit as usize {
        return Err(MemoryError::EntryTooLong(limit));
    }
    if text.contains('\0') || sensitive.in_standing_memory(text) {
        return Err(MemoryError::rejected("Standing memory cannot contain a sensitive value or a null character."));
    }
    Ok(text)
}

fn scope(project: Option<&str>) -> Result<Option<&str>> {
    if project.is_some_and(|p| p.is_empty() || p == "*" || p.contains('\0') || p != js_trim(p) || p.eq_ignore_ascii_case("common")) {
        return Err(MemoryError::rejected("Choose one project or all projects."));
    }
    Ok(project)
}

async fn resolve(db: &Db, project: Option<&str>, id: u32, revision: &str) -> Result<i64> {
    index::resolve(db, project, None, &json!(id), &json!(revision)).await.map_err(|error| match error {
        MemoryError::Rejected(text) => MemoryError::EntryChanged(text),
        other => other,
    })
}

pub(crate) async fn change(db: &Db, sensitive: &SensitiveStore, change: MemoryChange) -> Result<()> {
    let caller = MemoryCaller::host();
    match change {
        MemoryChange::Add { project, text } => {
            let input = json!({"summary":field(sensitive, &text, TEXT_LIMIT)?, "category":"fact"});
            store::add(db, &input, scope(project.as_deref())?, None, &caller).await?;
        }
        MemoryChange::Delete { project, revision, id } => {
            let project = scope(project.as_deref())?;
            let record = resolve(db, project, id, &revision).await?;
            store::delete_cancellable(db, record, project, None, &caller, None, None).await?;
        }
        MemoryChange::Edit { project, revision, id, text, topic, to } => {
            let project = scope(project.as_deref())?;
            let target = match &to {
                Some(destination) => scope(destination.project.as_deref())?,
                None if text.is_none() => return Err(MemoryError::EntryEmpty),
                None => project,
            };
            let record = resolve(db, project, id, &revision).await?;
            let row = db
                .query_opt(
                    "SELECT * FROM core_entries WHERE id = $1 AND agent_id IS NULL AND project_id IS NOT DISTINCT FROM $2
                AND (status IS NULL OR status = 'active')",
                    &[&record, &project],
                )
                .await?
                .ok_or_else(|| MemoryError::EntryChanged("missing memory entry".into()))?;
            let current = CoreEntry::from_row(&row);
            let text = text.as_deref().map(|value| field(sensitive, value, TEXT_LIMIT)).transpose()?;
            let topic = match topic.as_deref() {
                Some(value) => Some(field(sensitive, value, TOPIC_LIMIT)?),
                None if has_topic(&current.element, &current.summary) => Some(current.element.as_str()),
                None => None,
            };
            let input = json!({"summary":text, "element":topic});
            let edit = Edit { input: &input, expected_project_id: project, expected_agent_id: None, target_project_id: target, caller: &caller };
            // The store rechecks this exact row under the lock before writing the patch.
            store::edit_current(db, current, edit, None).await?;
        }
    }
    Ok(())
}
