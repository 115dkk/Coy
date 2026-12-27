//! The question before items are deleted: how many go and what that frees, and by name what nobody can bring back. What the person reads there is
//! what they agree to, and no more goes back to the core.

use std::rc::Rc;

use coy_i18n::{Arg, Strings};
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use mixdog_app_protocol::v2::storage::{StorageCleanPreview, StorageItem, StorageKind, StorageLoss};

use super::words::{counted, deletion, name};
use crate::confirm::{Choice, More};
use crate::fonts;
use crate::strings::{listed, t};
use crate::theme::AppTheme;
use crate::widgets;

/// So many worktrees with uncommitted files are named, with their files. Those behind them stay: nobody has read what would be lost.
const NAMED: usize = 5;

#[derive(Debug, PartialEq)]
pub struct Asked {
    pub title: String,
    /// What else goes, by kind.
    pub about: String,
    pub lost: Vec<Lost>,
    /// What stays although it was chosen.
    pub stays: Option<String>,
    /// What the person agrees to lose, as the core has told it.
    pub confirmed: Vec<StorageLoss>,
}

/// Something that cannot be brought back.
#[derive(Clone, Debug, PartialEq)]
pub struct Lost {
    pub name: String,
    /// How much of it is lost, beside the name.
    pub much: Option<String>,
    /// What else there is to know, below it.
    pub about: Option<String>,
}

/// Nobody can bring it back. What sessions that are gone have left is of the same kind, and is missed by nobody.
fn is_missed(item: &StorageItem) -> bool {
    matches!(item.kind, StorageKind::Conversations | StorageKind::Media) && !item.safe
}

/// The first of the files of a worktree that are nowhere else, and how many there are behind them.
fn files(loss: &StorageLoss, strings: &Strings) -> Option<String> {
    let count = loss.uncommitted.unwrap_or(0) as usize;
    let names: Vec<&String> = loss.copies.iter().chain(&loss.files).collect();
    let first = listed(strings, &names);
    let first = match count.saturating_sub(names.len()) {
        0 => first,
        more => strings.t_with("{{names}} and {{count}} more", &[("names", Arg::Str(&first)), ("count", Arg::Int(more as i64))]),
    };
    (!names.is_empty()).then_some(first)
}

/// What to ask before `items` go, of which the core says `preview`; `None` when none of them can.
pub fn asked(items: &[StorageItem], preview: StorageCleanPreview, strings: &Strings) -> Option<Asked> {
    let item = |id: &str| items.iter().find(|item| item.id == id);
    let is_dirty = |loss: &StorageLoss| loss.uncommitted.unwrap_or(0) > 0;
    let (mut dirty, clean): (Vec<_>, Vec<_>) = preview.losses.into_iter().partition(is_dirty);
    let unread = dirty.split_off(dirty.len().min(NAMED));
    let count = (preview.count as usize).checked_sub(unread.len()).filter(|count| *count > 0)?;
    let bytes = preview.bytes.saturating_sub(unread.iter().filter_map(|loss| item(&loss.id)).map(|item| item.bytes).sum());

    let mut kinds: Vec<(StorageKind, usize, usize)> = Vec::new();
    for item in items.iter().filter(|item| !unread.iter().any(|loss| loss.id == item.id)) {
        let at = kinds.iter().position(|(kind, ..)| *kind == item.kind).unwrap_or_else(|| {
            kinds.push((item.kind, 0, 0));
            kinds.len() - 1
        });
        if is_missed(item) { kinds[at].2 += 1 } else { kinds[at].1 += 1 }
    }
    let unmerged: u32 = dirty.iter().chain(&clean).filter_map(|loss| loss.unmerged).sum();
    let commits = (unmerged > 0).then(|| strings.t_with("{{count}} unmerged commits", &[("count", Arg::Int(unmerged.into()))]));
    let label = super::words::kind_label;
    let others = kinds.iter().filter(|(_, others, _)| *others > 0).map(|(kind, others, _)| counted(label(*kind), *others, strings));
    let about = listed(strings, others.chain(commits));

    let shown = preview.conversations.filter(|count| *count > 0);
    let shown = shown.map(|count| strings.t_with("No longer shown in {{count}} conversations", &[("count", Arg::Int(count.into()))]));
    let missed = kinds.iter().filter(|(.., missed)| *missed > 0).map(|(kind, _, missed)| Lost {
        name: counted(label(*kind), *missed, strings),
        much: None,
        about: shown.clone().filter(|_| *kind == StorageKind::Media),
    });
    let trees = dirty.iter().map(|loss| Lost {
        name: item(&loss.id).map(|item| name(item, strings)).unwrap_or_default(),
        much: Some(counted("Uncommitted files", loss.uncommitted.unwrap_or(0) as usize, strings)),
        about: files(loss, strings),
    });
    let lost = missed.chain(trees).collect();
    let stays = (!unread.is_empty()).then(|| {
        let n = unread.len().to_string();
        strings.t_with("Worktrees with uncommitted files that stay: {{n}}", &[("n", Arg::Str(&n))])
    });
    dirty.extend(clean);
    Some(Asked { title: deletion(count, bytes, strings), about, lost, stays, confirmed: dirty })
}

impl Asked {
    /// The dialog.
    pub fn choice(&self, cx: &App) -> Choice {
        let (lost, stays) = (Rc::new(self.lost.clone()), self.stays.clone());
        let more: More = Rc::new(move |cx| {
            let app = AppTheme::global(cx).clone();
            let lines = lost.iter().map(|Lost { name, much, about }| {
                let name = div().flex_1().min_w_0().truncate().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(name.clone());
                let much = much.clone().map(|much| widgets::muted(much, &app).flex_none());
                let about = about.clone().map(|about| widgets::muted(about, &app));
                v_flex().w_full().gap(px(2.)).child(h_flex().w_full().gap(px(12.)).child(name).children(much)).children(about)
            });
            let head = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.danger);
            let head = head.child(t(cx, "Items that can't be restored"));
            // A long list does not push the buttons out of the window.
            let lines = div().w_full().max_h(px(300.)).child(v_flex().w_full().gap(px(10.)).children(lines)).overflow_y_scrollbar();
            let lost = (!lost.is_empty()).then(|| v_flex().w_full().gap(px(8.)).child(head).child(lines));
            let stays = stays.clone().map(|stays| widgets::muted(stays, &app));
            v_flex().w_full().gap(px(12.)).children(lost).children(stays).into_any_element()
        });
        Choice {
            title: self.title.clone().into(),
            about: self.about.clone().into(),
            more: (!self.lost.is_empty() || self.stays.is_some()).then_some(more),
            ways: vec![(t(cx, "Delete"), ButtonVariant::Danger)],
        }
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_app_protocol::v2::storage::{StorageCleanPreview, StorageItem, StorageKind, StorageLoss};

    use super::super::listing::tests::item;
    use super::{Asked, Lost, NAMED, asked};

    fn of(kind: StorageKind, id: &str) -> StorageItem {
        StorageItem { kind, ..item(id, 1_000_000) }
    }

    fn preview(count: u32, losses: Vec<StorageLoss>) -> StorageCleanPreview {
        StorageCleanPreview { count, bytes: u64::from(count) * 1_000_000, conversations: None, losses }
    }

    fn loss(id: &str, uncommitted: u32, unmerged: u32, files: &[&str]) -> StorageLoss {
        let some = |count: u32| (count > 0).then_some(count);
        StorageLoss {
            id: id.into(),
            uncommitted: some(uncommitted),
            unmerged: some(unmerged),
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            copies: Vec::new(),
            stamp: Some(format!("work of {id}")),
        }
    }

    fn ko(items: &[StorageItem], preview: StorageCleanPreview) -> Asked {
        asked(items, preview, &Strings::new(Locale::Ko)).unwrap()
    }

    #[test]
    fn what_nobody_misses_is_only_counted() {
        let mut left = of(StorageKind::Conversations, "c");
        left.safe = true;
        let items = [of(StorageKind::Temporary, "a"), of(StorageKind::Worktrees, "b"), of(StorageKind::Temporary, "d"), left];
        let asked = ko(&items, preview(3, Vec::new()));
        assert_eq!(asked.title, "3개(3.0 MB) 삭제", "what the core says can go, not what was chosen");
        assert_eq!(asked.about, "임시 파일 2개, 워크트리 1개, 대화 기록 1개");
        assert_eq!((asked.lost, asked.stays, asked.confirmed), (vec![], None, vec![]));
        assert_eq!(super::asked(&items, preview(0, Vec::new()), &Strings::new(Locale::Ko)), None);
    }

    #[test]
    fn conversations_and_pictures_are_named_as_lost() {
        let items = [of(StorageKind::Media, "a"), of(StorageKind::Media, "b")];
        let asked = ko(&items, StorageCleanPreview { conversations: Some(4), ..preview(2, Vec::new()) });
        assert_eq!(asked.lost, [Lost { name: "이미지와 동영상 2개".into(), much: None, about: Some("대화 4개에서 더 이상 안 보임".into()) }]);
        assert_eq!(asked.about, "");
        let asked = ko(&[of(StorageKind::Conversations, "a")], StorageCleanPreview { conversations: Some(0), ..preview(1, Vec::new()) });
        assert_eq!(asked.lost, [Lost { name: "대화 기록 1개".into(), much: None, about: None }]);
    }

    #[test]
    fn the_work_in_a_worktree_is_named_and_agreed_to_as_the_core_told_it() {
        let items = [of(StorageKind::Worktrees, "a"), of(StorageKind::Worktrees, "b"), of(StorageKind::Worktrees, "c")];
        let mut first = loss("a", 4, 2, &["src/a.rs", "src/b.rs"]);
        first.copies = vec![".env".into()];
        let losses = vec![loss("b", 0, 3, &[]), first.clone(), loss("c", 9, 0, &[])];
        let asked = ko(&items, preview(3, losses));
        assert_eq!(asked.about, "워크트리 3개, 병합되지 않은 커밋 5개");
        let named = |name: &str, much: &str, about: Option<&str>| Lost { name: name.into(), much: Some(much.into()), about: about.map(str::to_owned) };
        let lost = [named("a", "커밋되지 않은 파일 4개", Some(".env, src/a.rs, src/b.rs 외 1개")), named("c", "커밋되지 않은 파일 9개", None)];
        assert_eq!(asked.lost, lost);
        assert_eq!(asked.confirmed, [first, loss("c", 9, 0, &[]), loss("b", 0, 3, &[])], "untouched");
    }

    #[test]
    fn what_nobody_has_read_is_not_agreed_to_and_stays() {
        let ids: Vec<String> = (0..NAMED + 2).map(|at| format!("{at}x")).collect();
        let items: Vec<StorageItem> = ids.iter().map(|id| of(StorageKind::Worktrees, id)).collect();
        let losses = ids.iter().map(|id| loss(id, 1, 1, &["a"])).collect();
        let asked = ko(&items, preview(7, losses));
        assert_eq!((asked.title.as_str(), asked.about.as_str()), ("5개(5.0 MB) 삭제", "워크트리 5개, 병합되지 않은 커밋 5개"));
        assert_eq!((asked.lost.len(), asked.confirmed.len()), (NAMED, NAMED));
        assert!(asked.confirmed.iter().zip(&ids).all(|(loss, id)| loss.id == *id));
        assert_eq!(asked.stays.as_deref(), Some("커밋되지 않은 파일이 있어 삭제하지 않는 워크트리 2개"));
    }
}
