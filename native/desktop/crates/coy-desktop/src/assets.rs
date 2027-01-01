//! The icons the screens draw: GPUI Kit's component icons, plus the few Lucide icons of Mixdog's screens the Kit's
//! default bundle leaves out (ADR 0015 kept Mixdog's Lucide names; the Kit ships the whole catalog by name).

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(pub ExtraIcons, [
    Archive, ArchiveRestore, ArrowLeftRight, ArrowUpRight, Blocks, Brain, MessageSquare, MessagesSquare, MessageCircleQuestionMark, TextCursorInput, Eraser,
    FoldVertical, FoldHorizontal, Gauge, Plug, Cable, CornerUpRight, Palette, Heart, UserRound, Pencil, FileCode, FileDiff, FilePlus,
    FileSearch, FolderGit2, FolderPlus, GitFork, Image, ListCollapse, Network, Save, TextWrap, Undo2, Redo2, ScrollText,
    ShieldCheck, SlidersHorizontal, Smartphone, Sunrise, Trash, Clock, CaseSensitive, RefreshCw, Regex, Replace, ReplaceAll,
    WholeWord, Columns2, GitBranch, MessageSquareQuote, UnfoldVertical, CircleArrowUp, ClockArrowUp, ShieldAlert,
    Cpu, Pause, Play, Layers, ListChecks, CalendarClock, Goal, FileX, Wrench, Share2,
    CircleAlert, CircleDashed, CircleSlash, GitCommitHorizontal, GitMerge, GitPullRequest, GitPullRequestClosed, GitPullRequestCreate, GitPullRequestDraft,
]);

/// The Kit's assets with [`ExtraIcons`] in front.
pub struct CoyAssets;

impl AssetSource for CoyAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(ExtraIcons.list(path)?);
        all.sort();
        all.dedup();
        Ok(all)
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use gpui_kit::assets::IconName;

    use super::*;

    /// An icon that is not carried draws nothing, and says so only in the log.
    #[test]
    fn every_icon_the_screens_name_is_carried() {
        let path = |name: &str| {
            let kebab: String =
                name.chars().flat_map(|c| (c.is_uppercase() || c.is_ascii_digit()).then_some('-').into_iter().chain(c.to_lowercase())).collect();
            format!("icons/{}.svg", kebab.trim_start_matches('-'))
        };
        assert_eq!(path("MessageCircleQuestionMark"), IconName::MessageCircleQuestionMark.path());
        assert_eq!(path("Undo2"), IconName::Undo2.path());
        let mut named = 0;
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        for file in crate::sources(src.as_ref()) {
            // `Lucide` is the name of the same icons where the Kit's own are in use too.
            let source = std::fs::read_to_string(file).unwrap().replace("Lucide::", "assets::IconName::");
            for rest in source.split("assets::IconName::").skip(1) {
                let name: String = rest.chars().take_while(char::is_ascii_alphanumeric).collect();
                if name.is_empty() {
                    continue;
                }
                named += 1;
                assert!(CoyAssets.load(&path(&name)).unwrap().is_some_and(|bytes| !bytes.is_empty()), "{name}: add it to ExtraIcons");
            }
        }
        assert!(named > 5, "{named} icons found");
        assert!(CoyAssets.load(&IconName::Settings.path()).unwrap().is_some(), "the Kit's own icons still load");
    }
}
