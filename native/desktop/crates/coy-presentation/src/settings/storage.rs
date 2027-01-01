use super::*;
use crate::size;
use mixdog_app_protocol::v2::storage::*;
use mixdog_protocol::config::keys::{
    DESKTOP_SESSION_AUTO_ARCHIVE_DAYS as ARCHIVE, DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS as COPIES, DESKTOP_SESSION_AUTO_DELETE_DAYS as DELETE,
};

pub fn kind_label(kind: StorageKind) -> &'static str {
    match kind {
        StorageKind::Worktrees => words::WORKTREES,
        StorageKind::Temporary => words::TEMPORARY_FILES,
        StorageKind::Conversations => words::CONVERSATION_HISTORY,
        StorageKind::AgentWork => words::AGENT_WORK,
        StorageKind::Media => words::IMAGES_AND_VIDEO,
        StorageKind::Attachments => words::ATTACHMENTS,
        StorageKind::Other => words::OTHER,
    }
}

/// Why something stays.
pub fn refusal_label(reason: StorageRefusal) -> &'static str {
    match reason {
        StorageRefusal::Running => words::IN_USE,
        StorageRefusal::Recent => words::JUST_USED,
        StorageRefusal::Needed => words::USED_BY_A_CONVERSATION,
        StorageRefusal::Unread => words::UNREAD_REPORT,
        StorageRefusal::Uncommitted => words::UNCOMMITTED,
        StorageRefusal::Unmerged => words::NOT_MERGED,
        StorageRefusal::Changed => words::CHANGED_SINCE,
        StorageRefusal::Locked => words::OPEN_IN_ANOTHER_PROGRAM,
        StorageRefusal::Unknown => words::CANNOT_BE_CHECKED_NOW,
        StorageRefusal::Refused => words::REFUSED,
        StorageRefusal::Kept => words::KEPT_BY_THE_APP,
    }
}

pub fn unnamed(kind: Option<StorageKind>, owner: Option<StorageOwner>) -> &'static str {
    match (owner, kind) {
        (Some(StorageOwner::Orphan), _) => words::DELETED_CONVERSATION,
        (Some(StorageOwner::Unwritten), _) => words::UNWRITTEN,
        (_, Some(StorageKind::Conversations)) | (Some(_), _) => words::UNTITLED_SESSION,
        (None, kind) => kind_label(kind.unwrap_or(StorageKind::Other)),
    }
}

async fn ask<T: serde::de::DeserializeOwned>(c: Client<'_>, method: &str, params: Value) -> Result<T> {
    let body = call(c, method, params).await?;
    serde_json::from_value(body).map_err(|e| Refused::Client(ClientError::ProtocolViolation(e.to_string())))
}
async fn summary(c: Client<'_>) -> Result<StorageSummary> {
    ask(c, "storage/getStorageSummary", json!({})).await
}
async fn list(c: Client<'_>, query: &StorageItemsQuery) -> Result<StorageItems> {
    ask(c, "storage/listStorageItems", json!({"query":query})).await
}
fn shown(id: &str, title: impl Into<Say>, says: Say) -> Setting {
    item(id, title, SettingKind::Shown { says })
}
fn working(run: &StorageCleanRun) -> bool {
    matches!(run.state, StorageCleanState::Running | StorageCleanState::Stopping)
}
fn overview(data: StorageSummary) -> Vec<SettingsGroup> {
    let mut items = vec![shown("total", words::STORAGE_TOTAL, own(size(data.total_bytes)))];
    if let Some(run) = data.clean.as_ref().filter(|r| working(r)) {
        items.push(shown("progress", words::CLEANING_UP, own(format!("{}/{}", run.done, run.total))));
        items.push(press("cancel", words::CANCEL).enabled(run.state == StorageCleanState::Running));
    } else if data.safe_count > 0 {
        let amount = size(data.safe_bytes);
        let title = say(words::CLEAN_UP_NAME).with("name", &amount);
        let what = say(words::ITEMS_NO_LONGER_NEEDED_SIZE).with("size", amount);
        let mut clean = item("clean", title, SettingKind::Press { danger: false }).help(words::ITEMS_NO_LONGER_NEEDED);
        clean.asks = Some(Confirms { title: say(words::CLEAN_UP), what, button: say(words::CLEAN_UP), danger: false, to: None });
        items.push(clean);
    }
    let kinds = data
        .kinds
        .into_iter()
        .map(|usage| {
            let id = format!("storage/{}", wire(usage.kind));
            let title = kind_label(usage.kind);
            let amount = own(size(usage.bytes));
            if usage.cleanable { further(&id, title, Some(amount)) } else { shown(&id, title, amount) }
        })
        .collect();
    vec![group("", items), group("", kinds)]
}
/// How long sessions are kept, which the computer does by itself.
fn sessions(held: retention::Kept) -> SettingsGroup {
    let days = |id, title, chosen: Option<i64>, values: &[i64]| {
        one(id, title, chosen.map(|n| n.to_string()).unwrap_or_default(), values.iter().map(|n| option(*n, retention::label(*n))))
    };
    let archive = days(ARCHIVE, retention::ARCHIVE, held.archive, &retention::ARCHIVE_AFTER);
    let mut delete = days(DELETE, retention::DELETE, held.delete, &retention::DELETE_AFTER).help(words::COUNTED_FROM_THE_DAY_A_SESSION_WAS_ARCHIVED);
    if !held.deletes() {
        delete = delete.asks(words::DELETE_ARCHIVED_SESSIONS_AUTOMATICALLY, words::COUNTED_FROM_THE_DAY_A_SESSION_WAS_ARCHIVED, words::TURN_ON);
    }
    let copies = switch(COPIES, words::DELETE_THEIR_COPIES_OF_CHANGED_FILES_TOO, held.copies).enabled(held.deletes()).help(if held.deletes() {
        words::COY_COPIES_FILES_BEFORE_IT_CHANGES_THEM_SO
    } else {
        words::SET_A_DELETION_PERIOD_FOR_ARCHIVED_SESSIONS
    });
    group(words::SESSIONS, vec![archive, delete, copies]).help(words::SESSIONS_THAT_ARE_OPEN_OR_STILL_WORKING)
}
/// The first page. `data`: what the computer has measured; a core that does not measure still keeps sessions.
async fn front(c: Client<'_>, data: Option<StorageSummary>) -> Result<SettingsPage> {
    let kept = optional(config(c, &[ARCHIVE, DELETE, COPIES]).await)?.map(|stored| sessions(retention::Kept::read(&stored)));
    let groups: Vec<_> = data.map(overview).into_iter().flatten().chain(kept).collect();
    if groups.is_empty() { Err(Refused::OldComputer) } else { Ok(sheet("storage", words::STORAGE, groups)) }
}
fn kind(text: &str) -> Result<StorageKind> {
    serde_json::from_value(json!(text)).map_err(|_| Refused::Gone)
}
fn named(name: &str, kind: Option<StorageKind>, owner: Option<StorageOwner>) -> Say {
    let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() { say(unnamed(kind, owner)) } else { own(line) }
}
fn title(row: &StorageItem) -> Say {
    named(&row.name, Some(row.kind), row.detail.owner)
}
async fn of_kind(c: Client<'_>, kind: StorageKind) -> Result<SettingsPage> {
    let query = StorageItemsQuery { kind: Some(kind), limit: Some(100), ..Default::default() };
    let data = list(c, &query).await?;
    let key = wire(kind);
    let items = data
        .items
        .iter()
        .map(|row| {
            let id = format!("storage/item/{key}/{}", row.id);
            let amount = own(size(row.bytes));
            match row.in_use {
                Some(reason) => shown(&id, title(row), amount).help(refusal_label(reason)),
                None => further(&id, title(row), Some(amount)),
            }
        })
        .collect();
    let mut rows = group("", items);
    let more = (data.total as usize).saturating_sub(rows.items.len());
    if rows.items.is_empty() {
        rows = rows.help(words::NO_ITEMS_TO_DELETE);
    } else if more > 0 {
        rows.under = Some(say(words::STORAGE_AND_MORE).with("n", more));
    }
    Ok(sheet(&format!("storage/{key}"), kind_label(kind), vec![rows]))
}
fn address(subject: &str) -> Option<(StorageKind, &str)> {
    let (key, id) = subject.strip_prefix("item/")?.split_once('/')?;
    (!id.is_empty()).then_some((kind(key).ok()?, id))
}
async fn lookup(c: Client<'_>, kind: StorageKind, id: &str) -> Result<StorageItem> {
    let mut query = StorageItemsQuery { kind: Some(kind), limit: Some(500), ..Default::default() };
    loop {
        let part = list(c, &query).await?;
        if let Some(row) = part.items.into_iter().find(|row| row.id == id && row.kind == kind) {
            return Ok(row);
        }
        query.cursor = Some(part.next_cursor.ok_or(Refused::Gone)?);
    }
}
struct Choice {
    row: StorageItem,
    preview: StorageCleanPreview,
}
async fn choice(c: Client<'_>, kind: StorageKind, id: &str) -> Result<Choice> {
    let row = lookup(c, kind, id).await?;
    let preview = ask(c, "storage/previewStorageClean", json!({"input":{"ids":[id]}})).await?;
    Ok(Choice { row, preview })
}
fn at_stake(loss: &StorageLoss) -> Option<SettingsGroup> {
    let count = loss.uncommitted.filter(|count| *count > 0)?;
    let files = loss.copies.iter().chain(&loss.files).enumerate().map(|(i, path)| shown(&format!("file/{i}"), own(path), own("")));
    let items = [shown("uncommitted", words::UNCOMMITTED_FILES, own(count.to_string()))].into_iter().chain(files).collect();
    Some(group(words::ITEMS_THAT_CANNOT_BE_RESTORED, items))
}
impl Choice {
    // An empty stamp on the button means no loss, never work the computer could not identify.
    fn stamp(&self) -> Option<&str> {
        if self.row.in_use.is_some() || self.preview.count != 1 {
            return None;
        }
        match self.preview.losses.as_slice() {
            [] => Some(""),
            [loss] if loss.id == self.row.id => loss.stamp.as_deref().filter(|s| !s.is_empty()),
            _ => None,
        }
    }
    fn page(&self, id: &str) -> SettingsPage {
        let name = title(&self.row);
        let mut facts = vec![shown("size", words::SIZE, own(size(self.row.bytes)))];
        if let Some(owner) = &self.row.detail.owner_title {
            facts.push(shown("conversation", words::CONVERSATION, own(owner)));
        }
        if let Some(path) = &self.row.detail.project_path {
            facts.push(shown("project", words::PROJECT, own(path)));
        }
        let loss = self.preview.losses.first();
        // Git keeps the commits of a worktree that is deleted.
        if let Some(count) = loss.and_then(|loss| loss.unmerged).filter(|count| *count > 0) {
            facts.push(shown("unmerged", words::NOT_MERGED, own(count.to_string())));
        }
        let mut groups = vec![group("", facts)];
        groups.extend(loss.and_then(at_stake));
        let action = if let Some(stamp) = self.stamp() {
            let what = say(words::DELETE_NAME_PERMANENTLY_THIS_CANNOT_BE_UNDONE).with("name", &name.text);
            press(&format!("delete/{stamp}"), words::DELETE).asks(words::DELETE, what, words::DELETE)
        } else {
            let why = self.row.in_use.unwrap_or(StorageRefusal::Changed);
            shown("refusal", words::DELETE, say(refusal_label(why)))
        };
        groups.push(group("", vec![action]));
        sheet(id, name, groups)
    }
}
pub(super) async fn read(c: Client<'_>, id: &str, subject: &str) -> Result<SettingsPage> {
    if id == "storage" {
        let data = optional(summary(c).await)?;
        front(c, data).await
    } else if let Some((kind, key)) = address(subject) {
        Ok(choice(c, kind, key).await?.page(id))
    } else {
        of_kind(c, kind(subject)?).await
    }
}

async fn safe_ids(c: Client<'_>) -> Result<Vec<String>> {
    const MOST: usize = 5000;
    let mut query = StorageItemsQuery { safe: Some(true), limit: Some(500), ..Default::default() };
    let mut ids = Vec::new();
    loop {
        let part = list(c, &query).await?;
        let free = part.items.into_iter().filter(|row| row.safe && row.in_use.is_none());
        ids.extend(free.take(MOST - ids.len()).map(|row| row.id));
        query.cursor = part.next_cursor;
        if ids.len() == MOST || query.cursor.is_none() {
            return Ok(ids);
        }
    }
}
async fn start(c: Client<'_>, input: StorageCleanInput) -> Result<String> {
    let started: StorageCleanStarted = ask(c, "storage/cleanStorage", json!({"input":input})).await?;
    if !started.started {
        return Err(Refused::Said(say(words::ANOTHER_CLEANUP_IS_RUNNING)));
    }
    Ok(started.run.run_id)
}
async fn wait(c: Client<'_>, run_id: &str) -> Result<StorageSummary> {
    use tokio::time::{Duration, Instant, sleep, timeout_at};
    let until = Instant::now() + Duration::from_secs(5);
    let mut latest = timeout_at(until, summary(c)).await.map_err(|_| invalid())??;
    while latest.clean.as_ref().is_some_and(|run| run.run_id == run_id && working(run)) {
        let next = timeout_at(until, async {
            sleep(Duration::from_millis(250)).await;
            summary(c).await
        })
        .await;
        let Ok(next) = next else { break };
        latest = next?;
    }
    Ok(latest)
}
fn outcome(run: &StorageCleanRun) -> Option<SettingsGroup> {
    let mut items = vec![];
    if run.freed_bytes > 0 {
        items.push(shown("freed", say(words::SIZE_FREED).with("size", size(run.freed_bytes)), own("")));
    }
    let owner = run.kind.is_none().then_some(StorageOwner::Orphan);
    for (i, failure) in run.failures.iter().take(5).enumerate() {
        let name = named(&failure.name, failure.kind, owner);
        items.push(shown(&format!("failed/{i}"), name, say(refusal_label(failure.reason))));
    }
    (!items.is_empty()).then(|| group("", items))
}
async fn after(c: Client<'_>, run_id: String, kind: Option<StorageKind>) -> Result<SettingsPage> {
    let data = wait(c, &run_id).await?;
    let result = data.clean.as_ref().filter(|run| run.run_id == run_id && !working(run)).and_then(outcome);
    let mut page = match kind {
        Some(kind) => of_kind(c, kind).await?,
        None => front(c, Some(data)).await?,
    };
    if let Some(result) = result {
        page.groups.insert(0, result);
    }
    Ok(page)
}
/// What is stored for a choice of how long sessions are kept.
fn kept(setting: &str, change: SettingChange) -> Result<Value> {
    let choices: &[i64] = if setting == ARCHIVE { &retention::ARCHIVE_AFTER } else { &retention::DELETE_AFTER };
    match change {
        SettingChange::On(on) if setting == COPIES => Ok(json!(on)),
        SettingChange::Chosen(days) if setting != COPIES => {
            days.parse().ok().filter(|days| choices.contains(days)).map(|days: i64| json!(days)).ok_or_else(invalid)
        }
        _ => Err(invalid()),
    }
}
pub(super) async fn write(c: Client<'_>, id: &str, subject: &str, setting: &str, change: SettingChange) -> Result<SettingsPage> {
    if id == "storage" && [ARCHIVE, DELETE, COPIES].contains(&setting) {
        call(c, "config/value/write", json!({"path":setting,"value":kept(setting, change)?})).await?;
        return read(c, id, subject).await;
    }
    if change != SettingChange::Pressed {
        return Err(invalid());
    }
    if id == "storage" && setting == "cancel" {
        let run = summary(c).await?.clean.filter(|run| run.state == StorageCleanState::Running).ok_or_else(invalid)?;
        call(c, "storage/cancelStorageClean", json!({"runId":run.run_id})).await?;
        return after(c, run.run_id, None).await;
    }
    if id == "storage" && setting == "clean" {
        let ids = safe_ids(c).await?;
        if ids.is_empty() {
            return read(c, id, subject).await;
        }
        let run = start(c, StorageCleanInput { ids, ..Default::default() }).await?;
        return after(c, run, None).await;
    }
    let (kind, key) = address(subject).ok_or_else(invalid)?;
    let stamp = setting.strip_prefix("delete/").ok_or_else(invalid)?;
    let now = choice(c, kind, key).await?;
    if now.stamp() != Some(stamp) {
        return Ok(now.page(id));
    }
    let losses = now.preview.losses;
    let input = StorageCleanInput { ids: vec![now.row.id], kind: Some(kind), confirmed: (!losses.is_empty()).then_some(losses) };
    let run = start(c, input).await?;
    after(c, run, Some(kind)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_loss_identified_as_this_items_work_can_be_confirmed() {
        let row = StorageItem {
            id: "chosen".into(),
            subject: "tree".into(),
            kind: StorageKind::Worktrees,
            name: String::new(),
            detail: StorageItemDetail::default(),
            bytes: 0,
            measuring: false,
            safe: false,
            in_use: None,
        };
        let mut choice = Choice { row, preview: StorageCleanPreview { count: 1, bytes: 0, conversations: None, losses: vec![] } };
        assert_eq!(choice.stamp(), Some(""));
        let mut loss = StorageLoss { id: "chosen".into(), unmerged: Some(1), ..Default::default() };
        for stamp in [None, Some(String::new())] {
            loss.stamp = stamp;
            choice.preview.losses = vec![loss.clone()];
            assert_eq!(choice.stamp(), None);
        }
        loss.stamp = Some("work".into());
        choice.preview.losses = vec![loss.clone()];
        assert_eq!(choice.stamp(), Some("work"));
        loss.id = "another".into();
        choice.preview.losses.push(loss.clone());
        assert_eq!(choice.stamp(), None);
        choice.preview.losses = vec![loss];
        assert_eq!(choice.stamp(), None);
    }
}
