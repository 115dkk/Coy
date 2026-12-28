//! Settings, About, Folders: where Coy's program lies, and where it keeps the conversations and the settings. Windows hides the folder that
//! an installed Coy lies in, and other systems hide the second one, so nobody comes upon them without being shown.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::copy_button::CopyButton;
use crate::fonts::{self, CodeText};
use crate::import_gate::Folders;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::updates::{start, words};
use crate::widgets::{self, Look};

/// The folder of the installation, with all of its versions; that of the program where somebody unpacked it by hand.
fn of_program(installed: Option<&Path>, program: Option<&Path>) -> Option<PathBuf> {
    installed.or_else(|| program?.parent()).map(Path::to_path_buf)
}

/// Coy's home, in which the core has its data too. Whoever has set another place for the data finds the conversations there.
fn of_data(folders: Folders) -> PathBuf {
    if folders.coy_data.starts_with(&folders.coy_home) { folders.coy_home } else { folders.coy_data }
}

/// Both, as far as they are known. Asked once: the page is drawn often. The core of this computer is started with the same variables as this
/// program and finds the same place, so it is not asked.
static FOUND: LazyLock<(Option<PathBuf>, Option<PathBuf>)> = LazyLock::new(|| {
    let installed = start::here().and_then(|here| here.home.as_ref()).map(|home| home.root());
    (of_program(installed, std::env::current_exe().ok().as_deref()), Folders::from_process().map(of_data))
});

/// The folder with the person's own `hooks.json`, which is also the place for one that is not there yet. The separator at its end is for
/// Windows, as below.
pub fn with_hooks() -> Option<PathBuf> {
    static FOLDER: LazyLock<Option<PathBuf>> = LazyLock::new(|| Folders::from_process().map(|folders| folders.coy_data.join("")));
    FOLDER.clone()
}

fn row(id: &'static str, title: SharedString, whose: Option<SharedString>, folder: &Path, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
    let shown = SharedString::from(folder.display().to_string());
    let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title);
    let whose = whose.map(|whose| widgets::muted(whose, app).line_height(app.line_ui).text_color(app.text_soft));
    let title = h_flex().flex_wrap().gap_x(px(8.)).child(title).children(whose);
    // A long one goes on in the next line, where it can still be read to its end.
    let path = div().w_full().text_size(app.font_code).line_height(app.line_meta).code_font(cx).text_color(app.text_muted).child(shown.clone());
    let copy = CopyButton::new(SharedString::from(format!("copy-{id}")), t(cx, "Copy path"), move |_| Some(shown.to_string())).says_nothing();
    // To show it in the file manager would open the folder around it. The separator at its end has Windows open the folder also where a
    // program of the same name lies beside it.
    let opens = folder.join("");
    let open = widgets::button(id, t(cx, "Open folder"), Look::Plain, true, app).on_click(move |_, _, cx| cx.open_with_system(&opens));
    h_flex()
        .w_full()
        .py(px(14.))
        .gap(px(24.))
        .when(!last, |row| row.border_b_1().border_color(app.border_muted))
        .child(v_flex().flex_1().min_w_0().gap(px(4.)).child(title).child(path))
        .child(h_flex().flex_none().gap(px(6.)).child(copy).child(open))
        .into_any_element()
}

/// The group on the page.
pub fn group(app: &AppTheme, cx: &App) -> Option<Div> {
    let (program, data) = &*FOUND;
    let folders = [("program-folder", "Program folder", program), ("data-folder", "Conversations and settings folder", data)];
    let known: Vec<_> = folders.into_iter().filter_map(|(id, title, folder)| Some((id, title, folder.as_deref()?))).collect();
    let last = known.len();
    // The program is there for one account or for all. What people write lies with each of them.
    let for_whom = |id: &str| start::here().and_then(|here| words::for_whom(here.kind)).filter(|_| id == "program-folder").map(|whom| t(cx, whom));
    let rows = known.into_iter().enumerate();
    let rows: Vec<_> = rows.map(|(at, (id, title, folder))| row(id, t(cx, title), for_whom(id), folder, at + 1 == last, app, cx)).collect();
    (!rows.is_empty()).then(|| widgets::group(t(cx, "Folders"), None, rows, app))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use coy_i18n::{Locale, Strings};

    use super::{of_data, of_program};
    use crate::import_gate::Folders;

    #[test]
    fn an_installed_coy_shows_its_installation_and_another_one_its_own_folder() {
        let program = Path::new("/apps/coy/versions/1.0.0/coy-desktop");
        assert_eq!(of_program(Some(Path::new("/apps/coy")), Some(program)).as_deref(), Some(Path::new("/apps/coy")));
        assert_eq!(of_program(None, Some(program)).as_deref(), Some(Path::new("/apps/coy/versions/1.0.0")));
        assert_eq!(of_program(None, None), None);
    }

    #[test]
    fn the_folder_of_the_conversations_is_shown_wherever_they_are() {
        let folders = |home: &str, data: &str| Folders { coy_home: home.into(), coy_data: data.into(), mixdog_home: None };
        assert_eq!(of_data(folders("/home/u/.coy", "/home/u/.coy/data")), Path::new("/home/u/.coy"));
        assert_eq!(of_data(folders("/home/u/.coy", "/big/coy")), Path::new("/big/coy"));
    }

    #[test]
    fn the_titles_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for title in ["Program folder", "Conversations and settings folder"] {
            assert_ne!(ko.t(title), title);
        }
    }
}
