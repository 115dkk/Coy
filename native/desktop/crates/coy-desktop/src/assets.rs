//! The icons the screens draw: GPUI Kit's component icons, plus the few Lucide icons of Mixdog's screens the Kit's
//! default bundle leaves out (ADR 0015 kept Mixdog's Lucide names; the Kit ships the whole catalog by name).

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(pub ExtraIcons, [MessageSquare, MessageCircleQuestionMark, FoldVertical, Plug, Cable, Palette, Heart, UserRound]);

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

#[cfg(test)]
mod tests {
    use gpui_kit::assets::IconName;

    use super::*;

    #[test]
    fn the_extra_icons_load_and_the_kit_ones_still_do() {
        for icon in [
            IconName::MessageSquare,
            IconName::MessageCircleQuestionMark,
            IconName::FoldVertical,
            IconName::Plug,
            IconName::Cable,
            IconName::Palette,
            IconName::Heart,
            IconName::UserRound,
            IconName::Settings,
            IconName::ArrowUp,
        ] {
            let path = icon.path();
            assert!(CoyAssets.load(&path).unwrap().is_some_and(|bytes| !bytes.is_empty()), "{path}");
        }
    }
}
