//! The pictures of a diff: each as it was before and as it is after the change, beside each other where there is room, with the size of both.
//! They are read when they are first to be seen, and again when their change is another one. Until then the one of before stays.

use std::collections::HashMap;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use super::super::became::Became;
use super::super::document::DiffOf;
use super::super::file::picture::{self, Drawn, PATIENCE};
use super::super::folder::FilePath;
use super::super::fs::{Answer, Disk, Trouble};
use super::DiffDocument;
use super::source::{Change, Reading, What};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, fact};

/// One is not drawn larger than this.
const WIDEST: f32 = 480.;
const HIGHEST: f32 = 360.;
/// Two stand beside each other when each has this much.
const LEAST: f32 = 200.;
const PADDING: f32 = 18.;
const GAP: f32 = 12.;
/// Between a picture and the edge of its plate, with the line around it.
const PLATE: f32 = 13.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Of {
    Before,
    After,
}

/// Where a picture is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    Disk(FilePath),
    /// By its name from the root of the repository on.
    Commit {
        rev: String,
        name: String,
    },
}

impl At {
    async fn read(self, disk: Disk) -> Answer<Vec<u8>> {
        match self {
            At::Disk(path) => disk.picture(&path).await,
            At::Commit { rev, name } => disk.committed(&rev, &name).await?.ok_or(Trouble::Missing),
        }
    }
}

/// Where the two pictures of a change are; `None` for one that there is not. Of a stash, a turn and a pull request there is neither.
fn places(of: &DiffOf, change: &Change, path: &FilePath) -> Option<[Option<At>; 2]> {
    let old = change.old_name.as_ref().unwrap_or(&change.name).clone();
    let commit = |rev: &str, name: String| At::Commit { rev: rev.to_owned(), name };
    let (before, after) = match of {
        DiffOf::File { staged: false, .. } | DiffOf::All { staged: false } => (commit(":0", old), At::Disk(path.clone())),
        DiffOf::File { staged: true, .. } | DiffOf::All { staged: true } => (commit("HEAD", old), commit(":0", change.name.clone())),
        DiffOf::Commit { hash } => (commit(&format!("{hash}^"), old), commit(hash, change.name.clone())),
        DiffOf::Stash { .. } | DiffOf::Turn { .. } | DiffOf::Pull { .. } => return None,
    };
    let is_new = matches!(change.became, Became::New | Became::Added);
    Some([(!is_new).then_some(before), (change.became != Became::Deleted).then_some(after)])
}

/// How large a picture is drawn when the pane has `room` for each of them. A small one keeps its size.
fn fitted(width: u32, height: u32, room: f32) -> (f32, f32) {
    let (width, height) = (width.max(1) as f32, height.max(1) as f32);
    let by = (room / width).min(HIGHEST / height).min(1.);
    ((width * by).max(1.), (height * by).max(1.))
}

/// How wide each of `count` plates may be, and whether they stand beside each other.
fn plates(pane: f32, count: usize) -> (f32, bool) {
    let all = (pane - 2. * PADDING).max(2. * PLATE + 1.);
    let half = (all - GAP) / 2.;
    let beside = count > 1 && half >= LEAST;
    ((if beside { half } else { all }).min(WIDEST + 2. * PLATE), beside)
}

struct Shown {
    drawn: Option<Answer<Drawn>>,
    /// It is what the change that is shown has.
    fresh: bool,
    /// Somebody may ask themselves by now whether anything happens.
    slow: bool,
    reading: Option<Task<()>>,
}

#[derive(Default)]
pub(super) struct Pictures(HashMap<(String, Of), Shown>);

impl Pictures {
    /// Another reading is shown: what changed in it is read again, and what is not in it any more goes.
    pub fn compare(&mut self, before: &Reading, after: &Reading, cx: &mut App) {
        let of = |reading: &Reading, name: &str| reading.changes.iter().find(|change| change.name == name).cloned();
        let gone = self.0.extract_if(|(name, _), shown| match of(after, name) {
            Some(change) if change.what.is_picture() => {
                shown.fresh &= of(before, name).is_some_and(|before| before == change);
                false
            }
            _ => true,
        });
        gone.collect::<Vec<_>>().into_iter().for_each(|(_, shown)| let_go(shown, cx));
    }

    /// The file was written, which a new one does not show in its change.
    pub fn touched(&mut self, name: &str) {
        self.0.iter_mut().filter(|((own, _), _)| own == name).for_each(|(_, shown)| shown.fresh = false);
    }

    /// There is a connection again.
    pub fn try_again(&mut self) {
        self.0.values_mut().filter(|shown| !matches!(shown.drawn, Some(Ok(_)))).for_each(|shown| (shown.fresh, shown.reading) = (false, None));
    }

    pub fn clear(&mut self, cx: &mut App) {
        self.0.drain().for_each(|(_, shown)| let_go(shown, cx));
    }
}

/// Frees what the graphics card holds of it.
fn let_go(shown: Shown, cx: &mut App) {
    if let Some(Ok(drawn)) = shown.drawn {
        cx.drop_image(drawn.image, None);
    }
}

impl DiffDocument {
    fn read_picture(&mut self, name: &str, of: Of, at: At, cx: &mut Context<Self>) {
        let key = (name.to_owned(), of);
        if self.pictures.0.get(&key).is_some_and(|shown| shown.fresh || shown.reading.is_some()) {
            return;
        }
        let (Some(disk), Some(format)) = (self.disk(), picture::format(name)) else { return };
        let (svg, own) = (cx.svg_renderer(), key.clone());
        let reading = cx.spawn(async move |this, cx| {
            let work = cx.background_spawn(async move { picture::draw(format, at.read(disk).await?, svg) });
            let patience = cx.background_executor().timer(PATIENCE);
            let (this_too, mut late, too) = (this.clone(), cx.clone(), own.clone());
            let _slow = cx.foreground_executor().spawn(async move {
                patience.await;
                let _ = this_too.update(&mut late, |this, cx| {
                    this.pictures.0.get_mut(&too).into_iter().for_each(|shown| shown.slow = true);
                    cx.notify();
                });
            });
            let drawn = work.await;
            let _ = this.update(cx, |this, cx| {
                let Some(shown) = this.pictures.0.get_mut(&own) else { return };
                shown.reading = None;
                // Without a connection what was seen last is still there to be looked at.
                if matches!(drawn, Err(Trouble::Unreachable)) && matches!(shown.drawn, Some(Ok(_))) {
                    // It may be the one of before the last change, so it is read again when there is a connection.
                    shown.fresh = false;
                    return;
                }
                if let Some(Ok(before)) = shown.drawn.replace(drawn) {
                    cx.drop_image(before.image, None);
                }
                cx.notify();
            });
        });
        let shown = self.pictures.0.entry(key).or_insert(Shown { drawn: None, fresh: true, slow: false, reading: None });
        // What is written meanwhile is read after this.
        (shown.fresh, shown.slow, shown.reading) = (true, false, Some(reading));
    }

    /// The pictures of a change in place of its lines.
    pub(super) fn pictures(&mut self, file: usize, change: &Change, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(path) = self.paths.get(file).cloned() else { return Empty.into_any_element() };
        let pane = f32::from(self.bounds.size.width);
        let body = v_flex().w(px(pane)).items_start().gap(px(GAP)).px(px(PADDING)).py(px(GAP)).text_size(app.font_ui).text_color(app.text_muted);
        let Some(places) = places(&self.of, change, &path) else {
            return body.child(t(cx, "The picture changed. It cannot be shown as it was then.")).into_any_element();
        };
        let says = match change.became {
            Became::New | Became::Added => Some("A new picture."),
            Became::Deleted => Some("The picture was deleted."),
            _ => None,
        };
        let count = places.iter().flatten().count();
        let (room, beside) = plates(pane, count);
        let mut row = if beside { h_flex().items_start() } else { v_flex().items_start() }.gap(px(GAP));
        for (of, at) in [Of::Before, Of::After].into_iter().zip(places) {
            let Some(at) = at else { continue };
            let name = if of == Of::Before { change.old_name.as_ref().unwrap_or(&change.name) } else { &change.name };
            // The ending of its own name says how it is read, and the new name whose it is.
            if picture::format(name) != picture::format(&change.name) {
                row = row.child(t(cx, "This picture cannot be shown."));
                continue;
            }
            self.read_picture(&change.name, of, at, cx);
            let caption = (count > 1).then(|| t(cx, if of == Of::Before { "Before" } else { "After" }));
            row = row.child(self.plate(&change.name, of, caption, room, app, cx));
        }
        body.children(says.map(|says| t(cx, says))).child(row).into_any_element()
    }

    fn plate(&self, name: &str, of: Of, caption: Option<SharedString>, room: f32, app: &AppTheme, cx: &App) -> impl IntoElement + use<> {
        let shown = self.pictures.0.get(&(name.to_owned(), of));
        let (inside, about) = match shown.and_then(|shown| shown.drawn.as_ref()) {
            Some(Ok(drawn)) => {
                let (width, height) = fitted(drawn.width, drawn.height, room - 2. * PLATE);
                (img(drawn.image.clone()).w(px(width)).h(px(height)).into_any_element(), Some(drawn.about()))
            }
            Some(Err(Trouble::ChangedKind)) => (t(cx, "This picture cannot be shown.").into_any_element(), None),
            Some(Err(trouble)) => (trouble.words(cx).into_any_element(), None),
            None if shown.is_some_and(|shown| shown.slow) => (t(cx, "Loading…").into_any_element(), None),
            None => (div().size(px(32.)).into_any_element(), None),
        };
        let caption = caption.map(|caption| fact(caption).ink(app.text));
        let line = widgets::facts(caption.into_iter().chain(about.into_iter().flatten().map(fact)));
        let plate = div().max_w(px(room)).p(px(PLATE - 1.)).rounded(app.radius_lg).border_1().border_color(app.border_muted).bg(app.bg_layer_1);
        v_flex().flex_none().items_start().gap(px(6.)).child(line).child(plate.child(inside))
    }
}

impl What {
    pub(super) fn is_picture(&self) -> bool {
        matches!(self, What::Picture(_))
    }
}

/// What the diff holds of a picture, for `on_release`.
pub(super) fn release(this: &mut DiffDocument, cx: &mut App) {
    this.pictures.clear(cx);
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;
    use std::sync::Arc;

    use super::super::super::folder::Folder;
    use super::*;

    fn change(became: Became, old: Option<&str>) -> Change {
        let what = What::Picture(Arc::from(""));
        Change { name: "art/b.png".into(), old_name: old.map(str::to_owned), became, counts: (0, 0), modes: None, what, whole: false, undone: false }
    }

    #[test]
    fn each_diff_knows_where_its_two_pictures_are() {
        let path = FilePath::new(&Folder::new("/w/demo", None), "b.png");
        let commit = |rev: &str, name: &str| Some(At::Commit { rev: rev.into(), name: name.into() });
        let of = |of: DiffOf, became, old| places(&of, &change(became, old), &path);
        let all = |staged| DiffOf::All { staged };
        assert_eq!(of(all(false), Became::Modified, None), Some([commit(":0", "art/b.png"), Some(At::Disk(path.clone()))]));
        assert_eq!(of(all(true), Became::Renamed, Some("a.png")), Some([commit("HEAD", "a.png"), commit(":0", "art/b.png")]));
        let hash = || DiffOf::Commit { hash: "abc".into() };
        assert_eq!(of(hash(), Became::Modified, None), Some([commit("abc^", "art/b.png"), commit("abc", "art/b.png")]));
        assert_eq!(of(hash(), Became::Added, None), Some([None, commit("abc", "art/b.png")]), "the first commit has none before it");
        assert_eq!(of(all(false), Became::Deleted, None), Some([commit(":0", "art/b.png"), None]));
        assert_eq!(of(DiffOf::Turn { thread: "t".into(), checkpoint: "c".into() }, Became::Modified, None), None);
    }

    #[test]
    fn two_stand_beside_each_other_where_there_is_room() {
        assert_eq!(plates(1_200., 2), (506., true));
        assert_eq!(plates(500., 2), (226., true));
        assert_eq!(plates(400., 2), (364., false));
        assert_eq!(plates(400., 1), (364., false));
        assert_eq!((fitted(20, 10, 480.), fitted(960, 10, 480.), fitted(100, 3_600, 480.)), ((20., 10.), (480., 5.), (10., 360.)));
        assert_eq!(fitted(8_000, 1, 480.), (480., 1.), "one that is a thin line is still to be seen");
    }
}
