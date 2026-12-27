//! What the page calls things: the kinds, the reasons why something stays, and what a row of a list says.

use std::collections::BTreeSet;

use coy_i18n::{Arg, Strings};
use mixdog_app_protocol::v2::storage::{StorageCleanFailure, StorageCleanRun, StorageCleanState, StorageItem, StorageKind, StorageOwner, StorageRefusal};

use super::known::outcome;
use super::listing::Of;
use crate::phone_settings::ago;
use crate::strings::{listed, size};

/// What the app itself considers disposable.
const SAFE: &str = "Items no longer needed";

pub fn kind_label(kind: StorageKind) -> &'static str {
    match kind {
        StorageKind::Worktrees => "Worktrees",
        StorageKind::Temporary => "Temporary files",
        StorageKind::Conversations => "Conversation history",
        StorageKind::AgentWork => "Agent work",
        StorageKind::Media => "Images and video",
        StorageKind::Attachments => "Attachments",
        StorageKind::Other => "Other",
    }
}

pub fn list_label(of: Of) -> &'static str {
    of.kind().map_or(SAFE, kind_label)
}

/// Why something stays.
pub fn refusal_label(reason: StorageRefusal) -> &'static str {
    match reason {
        StorageRefusal::Running => "In use",
        StorageRefusal::Recent => "Just used",
        StorageRefusal::Needed => "Used by a conversation",
        StorageRefusal::Unread => "Unread report",
        StorageRefusal::Uncommitted => "Uncommitted",
        StorageRefusal::Unmerged => "Not merged",
        StorageRefusal::Changed => "Changed since",
        StorageRefusal::Locked => "Open in another program",
        StorageRefusal::Unknown => "Can't be checked now",
        StorageRefusal::Refused => "Refused",
        StorageRefusal::Kept => "Kept by the app",
    }
}

/// Whether another try can help: what is another thing now waits to be chosen anew, and what the app keeps stays.
pub fn can_be_tried_again(failure: &StorageCleanFailure) -> bool {
    !matches!(failure.reason, StorageRefusal::Changed | StorageRefusal::Kept)
}

/// A name with how many there are of it: `Worktrees: 3`.
pub fn counted(label: &str, count: usize, strings: &Strings) -> String {
    let total = count.to_string();
    strings.t_with("{{kind}}: {{total}}", &[("kind", Arg::Str(&strings.t(label))), ("total", Arg::Str(&total))])
}

/// The deletion of so many items, as the button and the question call it.
pub fn deletion(count: usize, bytes: u64, strings: &Strings) -> String {
    let items = strings.t_with("{{count}} items", &[("count", Arg::Int(count as i64))]);
    strings.t_with("Delete {{items}} ({{size}})", &[("items", Arg::Str(&items)), ("size", Arg::Str(&size(bytes)))])
}

/// The name in one line; without one, what kind of a thing it is.
fn named(name: &str, kind: Option<StorageKind>, owner: Option<StorageOwner>, strings: &Strings) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if !name.is_empty() {
        return name;
    }
    let label = match (owner, kind) {
        (Some(StorageOwner::Orphan), _) => "Deleted conversation",
        (_, Some(StorageKind::Conversations)) | (Some(_), _) => "Untitled session",
        (None, kind) => kind_label(kind.unwrap_or(StorageKind::Other)),
    };
    strings.t(label).into_owned()
}

pub fn name(item: &StorageItem, strings: &Strings) -> String {
    named(&item.name, Some(item.kind), item.detail.owner, strings)
}

/// The name of what a run of `list` could not delete.
pub fn name_of_failure(failure: &StorageCleanFailure, list: Option<StorageKind>, strings: &Strings) -> String {
    // Of all lists together the core tells only that it was disposable: what has no name there is left of a session that is gone.
    let owner = list.is_none().then_some(StorageOwner::Orphan);
    named(&failure.name, failure.kind, owner, strings)
}

/// What a run came to that has ended, the fact that counts first. `left`: how many more could go after it.
pub fn ending(run: &StorageCleanRun, left: Option<u32>, strings: &Strings) -> Vec<String> {
    let (gone, unreached) = outcome(run);
    let count = |key: &str, count: u32| (count > 0).then(|| strings.t_with(key, &[("count", Arg::Int(count.into()))]));
    let stopped = (run.state != StorageCleanState::Completed).then(|| strings.t("Cleanup stopped").into_owned());
    let freed = (run.freed_bytes > 0).then(|| strings.t_with("{{size}} freed", &[("size", Arg::Str(&size(run.freed_bytes)))]));
    let more = count("{{count}} more items", unreached + left.unwrap_or(0));
    [stopped, freed, count("{{count}} removed", gone), more].into_iter().flatten().collect()
}

/// What is to be known of an item before it goes, or whose it is.
fn note(item: &StorageItem, strings: &Strings) -> Option<String> {
    let detail = &item.detail;
    if let (StorageKind::Media | StorageKind::Attachments, Some(count @ 1..)) = (item.kind, detail.conversations) {
        return Some(strings.t_with("{{count}} conversations", &[("count", Arg::Int(count.into()))]));
    }
    let label = match (item.kind, detail.owner) {
        (StorageKind::Worktrees, _) if detail.uncommitted.unwrap_or(0) > 0 => "Uncommitted",
        (StorageKind::Worktrees, _) => match detail.merged? {
            true => "Merged",
            false => "Not merged",
        },
        _ if detail.set_aside == Some(true) => "Set-aside files",
        (StorageKind::Temporary, Some(StorageOwner::Conversation)) => "Conversation",
        (StorageKind::Temporary | StorageKind::Conversations, Some(StorageOwner::Agent)) => "Agent",
        (StorageKind::Temporary | StorageKind::Conversations, Some(StorageOwner::Bot)) => "Bot",
        (StorageKind::Temporary | StorageKind::AgentWork, Some(StorageOwner::Orphan)) => "Deleted conversation",
        _ => return None,
    };
    Some(strings.t(label).into_owned())
}

/// The quiet facts beside a name, the ones that count first: why it cannot go, or else what it is and when it was used.
pub fn facts(item: &StorageItem, of: Of, now: i64, strings: &Strings) -> Vec<String> {
    if let Some(reason) = item.in_use {
        return vec![strings.t(refusal_label(reason)).into_owned()];
    }
    // In a list of one kind nobody has to be told which.
    let kind = (of == Of::Safe).then(|| strings.t(kind_label(item.kind)).into_owned());
    let used = item.detail.last_used_at.map(|at| match ago(at.max(0).unsigned_abs(), now.max(0).unsigned_abs(), strings) {
        Some(time) => strings.t_with("{{time}} ago", &[("time", Arg::Str(&time))]),
        None => strings.t("Just used").into_owned(),
    });
    let mut said = BTreeSet::from([name(item, strings)]);
    // What the name says already is not said again.
    [kind, note(item, strings), used].into_iter().flatten().filter(|fact| said.insert(fact.clone())).collect()
}

/// The name in full, whose it is and where, for the pointer that rests on a row.
pub fn whole(item: &StorageItem, strings: &Strings) -> String {
    let (owner, project) = (item.detail.owner_title.clone(), item.detail.project_path.clone());
    [Some(name(item, strings)), owner, project].into_iter().flatten().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// A row in one sentence.
pub fn spoken(item: &StorageItem, of: Of, now: i64, strings: &Strings) -> String {
    listed(strings, [name(item, strings)].into_iter().chain(facts(item, of, now, strings)).chain([size(item.bytes)]))
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_app_protocol::v2::storage::{StorageCleanFailure, StorageItem, StorageItemDetail, StorageKind, StorageOwner, StorageRefusal};

    use super::super::known::tests::run;
    use super::super::listing::{Of, tests::item};
    use super::*;
    use crate::settings::Category;
    use crate::strings::tests::untranslated;

    const KINDS: [StorageKind; 7] = [
        StorageKind::Worktrees,
        StorageKind::Temporary,
        StorageKind::Conversations,
        StorageKind::AgentWork,
        StorageKind::Media,
        StorageKind::Attachments,
        StorageKind::Other,
    ];
    const REASONS: [StorageRefusal; 11] = [
        StorageRefusal::Running,
        StorageRefusal::Recent,
        StorageRefusal::Needed,
        StorageRefusal::Unread,
        StorageRefusal::Uncommitted,
        StorageRefusal::Unmerged,
        StorageRefusal::Changed,
        StorageRefusal::Locked,
        StorageRefusal::Unknown,
        StorageRefusal::Refused,
        StorageRefusal::Kept,
    ];
    const DAY: i64 = 86_400_000;

    fn of(kind: StorageKind, name: &str, detail: StorageItemDetail) -> StorageItem {
        StorageItem { kind, name: name.into(), detail, ..item("a1", 1_200_000_000) }
    }

    /// They are chosen by what they stand for, so the look through the sources does not find them.
    #[test]
    fn the_words_that_are_chosen_are_in_the_catalogs() {
        let notes = ["Merged", "Set-aside files", "Conversation", "Agent", "Bot", "Deleted conversation", "Untitled session"];
        let runs = ["Cleaning up…", "Stopping…", "Checking…", "{{count}} removed", "{{count}} more items", "Uncommitted files"];
        let others = [SAFE, Category::Storage.label()].into_iter().chain(notes).chain(runs);
        let missing: Vec<String> = untranslated(KINDS.map(kind_label).into_iter().chain(REASONS.map(refusal_label)).chain(others));
        // In these languages the word is the same one.
        let same = ["Agent", "Bot", "Conversation", "Worktrees"];
        let missing: Vec<&String> = missing.iter().filter(|text| !same.iter().any(|word| text.ends_with(&format!(": {word}")))).collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn a_row_says_what_counts_before_it_goes() {
        let ko = Strings::new(Locale::Ko);
        let said = |item: &StorageItem, list: Of| facts(item, list, 10 * DAY, &ko).join(" | ");
        let (trees, detail) = (Of::Kind(StorageKind::Worktrees), StorageItemDetail::default);
        let tree = |uncommitted, merged| StorageItemDetail { uncommitted: Some(uncommitted), merged, last_used_at: Some(7 * DAY), ..detail() };
        assert_eq!(said(&of(StorageKind::Worktrees, "x", tree(2, Some(true))), trees), "커밋 안 됨 | 3일 전", "the files go before the commits");
        assert_eq!(said(&of(StorageKind::Worktrees, "x", tree(0, Some(true))), Of::Safe), "워크트리 | 병합됨 | 3일 전");
        assert_eq!(said(&of(StorageKind::Worktrees, "x", tree(0, None)), trees), "3일 전", "nobody could say");
        let mut busy = of(StorageKind::Worktrees, "x", tree(0, Some(false)));
        busy.in_use = Some(StorageRefusal::Running);
        assert_eq!(said(&busy, trees), "사용 중", "why it cannot be chosen, and nothing else");
        let picture = StorageItemDetail { conversations: Some(2), last_used_at: Some(10 * DAY - 5), ..detail() };
        assert_eq!(said(&of(StorageKind::Media, "x", picture), Of::Kind(StorageKind::Media)), "대화 2개 | 방금 사용됨");
        let aside = StorageItemDetail { set_aside: Some(true), owner: Some(StorageOwner::Conversation), ..detail() };
        assert_eq!(said(&of(StorageKind::Temporary, "x", aside), Of::Kind(StorageKind::Temporary)), "따로 둔 파일");
    }

    #[test]
    fn a_thing_without_a_name_is_called_by_what_it_is_and_only_once() {
        let ko = Strings::new(Locale::Ko);
        let owned = |owner| StorageItemDetail { owner, ..StorageItemDetail::default() };
        let left = of(StorageKind::Temporary, "", owned(Some(StorageOwner::Orphan)));
        assert_eq!((name(&left, &ko), facts(&left, Of::Safe, 0, &ko)), ("삭제된 대화".into(), vec!["임시 파일".to_owned()]));
        assert_eq!(name(&of(StorageKind::Conversations, " \n", owned(Some(StorageOwner::Conversation))), &ko), "제목 없는 세션");
        assert_eq!(name(&of(StorageKind::Media, "", owned(None)), &ko), "이미지와 동영상");
        assert_eq!(name(&of(StorageKind::Media, "a cat\non a  roof", owned(None)), &ko), "a cat on a roof");
        let failure = |kind| StorageCleanFailure { id: "a".into(), kind, name: String::new(), reason: StorageRefusal::Changed, message: None };
        let of_list = |kind, list| name_of_failure(&failure(kind), list, &ko);
        let conversations = Some(StorageKind::Conversations);
        assert_eq!([of_list(conversations, conversations), of_list(conversations, None)], ["제목 없는 세션", "삭제된 대화"]);
        assert_eq!(of_list(None, Some(StorageKind::Media)), "기타");
    }

    #[test]
    fn the_whole_of_a_row_is_there_for_a_pointer_and_for_a_reader() {
        let ko = Strings::new(Locale::Ko);
        let detail =
            StorageItemDetail { owner_title: Some("Fix the login".into()), project_path: Some("/w/app".into()), merged: Some(true), ..Default::default() };
        let tree = of(StorageKind::Worktrees, "login", detail);
        assert_eq!(whole(&tree, &ko), "login\nFix the login\n/w/app");
        assert_eq!(spoken(&tree, Of::Kind(StorageKind::Worktrees), 0, &ko), "login, 병합됨, 1.2 GB");
    }

    #[test]
    fn the_button_says_how_many_and_how_much() {
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        assert_eq!([deletion(1, 999, &en), deletion(12, 1_200_000_000, &en)], ["Delete 1 item (999 B)", "Delete 12 items (1.2 GB)"]);
        assert_eq!(deletion(12, 1_200_000_000, &ko), "12개(1.2 GB) 삭제");
        assert_eq!(counted("Worktrees", 3, &ko), "워크트리 3개");
    }

    #[test]
    fn a_run_that_has_ended_says_what_came_of_it() {
        let ko = Strings::new(Locale::Ko);
        let said = |state, done, failed, freed_bytes, left| ending(&StorageCleanRun { done, failed, freed_bytes, ..run("a", 1, state) }, left, &ko).join(" | ");
        assert_eq!(said(StorageCleanState::Completed, 10, 0, 1_200_000_000, None), "1.2 GB 확보 | 10개 삭제됨");
        assert_eq!(said(StorageCleanState::Completed, 10, 4, 0, Some(3)), "6개 삭제됨 | 3개 더 있음");
        assert_eq!(said(StorageCleanState::Completed, 10, 10, 0, None), "", "only what stayed is told");
        assert_eq!(said(StorageCleanState::Cancelled, 4, 1, 5_000_000, Some(2)), "정리 중단됨 | 5.0 MB 확보 | 3개 삭제됨 | 8개 더 있음");
        assert_eq!(said(StorageCleanState::Failed, 0, 0, 0, None), "정리 중단됨 | 10개 더 있음");
    }

    #[test]
    fn only_what_can_help_is_tried_again() {
        let failure = |reason| StorageCleanFailure { id: "a".into(), kind: None, name: String::new(), reason, message: None };
        let again: Vec<StorageRefusal> = REASONS.into_iter().filter(|reason| can_be_tried_again(&failure(*reason))).collect();
        assert_eq!(again.len(), REASONS.len() - 2);
        assert!(!again.contains(&StorageRefusal::Changed) && !again.contains(&StorageRefusal::Kept));
    }
}
