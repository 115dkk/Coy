//! The diff of one file of a request, as the diffs of the work pane take it. GitHub gives the patch of each file with the list of them, and leaves
//! it out where there is no text or too much of it.

use serde::Deserialize;
use serde_json::json;

use super::super::became::Became;
use super::super::diff::{Change, Reading, What, named};
use super::super::document::PullFile;
use super::super::fs::{Answer, Disk, Trouble};
use super::gh::{FILE_PAGES, PAGE};

/// A file as GitHub lists it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Listed {
    filename: String,
    status: String,
    additions: u64,
    deletions: u64,
    patch: Option<String>,
    previous_filename: Option<String>,
}

/// On which page of the list the file at this place is.
pub fn page_of(at: usize) -> usize {
    at / PAGE + 1
}

pub async fn read(disk: &Disk, cwd: &str, file: &PullFile) -> Answer<Reading> {
    // It stands there unless the request has changed since.
    let pages = std::iter::once(file.page).chain((1..=FILE_PAGES).filter(|page| *page != file.page));
    let mut last = usize::MAX;
    for page in pages {
        if page > last {
            break;
        }
        // Of the repository that the request was shown of, whatever remote the folder has by now.
        let of = (file.repo.as_ref(), file.host.as_ref());
        let input = json!({ "action": "pr.files", "number": file.number, "limit": PAGE, "page": page, "repo": of.0, "hostname": of.1 });
        let answer = disk.call("github/request", json!({ "cwd": cwd, "input": input })).await?;
        if answer["hasMore"] != true {
            last = last.min(page);
        }
        let files: Vec<Listed> = serde_json::from_value(answer["data"].clone()).map_err(|error| Trouble::unread("github/request", &error))?;
        if let Some(found) = files.into_iter().find(|listed| listed.filename == file.name.as_ref()) {
            return Ok(Reading { changes: vec![change(found)], ..Reading::default() });
        }
    }
    Ok(Reading { says: Some("This file is no longer in the pull request."), ..Reading::default() })
}

fn change(file: Listed) -> Change {
    let became = match file.status.as_str() {
        "added" | "copied" => Became::Added,
        "removed" => Became::Deleted,
        "renamed" => Became::Renamed,
        _ => Became::Modified,
    };
    let lines = file.additions + file.deletions;
    let old = file.previous_filename.as_deref().unwrap_or(&file.filename);
    let (old, new) = ((became != Became::Added).then_some(old), (became != Became::Deleted).then_some(file.filename.as_str()));
    let what = match file.patch.and_then(|patch| named(old, new, &patch)) {
        Some(section) => What::Lines(std::sync::Arc::new(section)),
        None if lines > 0 => What::TooLarge,
        None if became == Became::Renamed => What::Nothing,
        None => What::Binary,
    };
    Change {
        name: file.filename,
        old_name: file.previous_filename,
        became,
        counts: (file.additions as usize, file.deletions as usize),
        modes: None,
        what,
        // GitHub has the lines between the changes, and gives them to nobody who asks for this.
        whole: true,
        undone: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(status: &str, lines: (u64, u64), patch: Option<&str>, old: Option<&str>) -> Change {
        let (additions, deletions) = lines;
        let previous_filename = old.map(str::to_owned);
        change(Listed { filename: "src/새 이름.rs".into(), status: status.into(), additions, deletions, patch: patch.map(str::to_owned), previous_filename })
    }

    #[test]
    fn a_patch_of_github_has_the_names_that_it_gives() {
        let patch = "@@ -1,2 +1,2 @@ fn a()\n same\n-old\n+new\n\\ No newline at end of file";
        let change = of("renamed", (1, 1), Some(patch), Some("src/old.rs"));
        let What::Lines(section) = &change.what else { panic!("{change:?}") };
        assert_eq!((section.old_path.as_deref(), section.path()), (Some("src/old.rs"), "src/새 이름.rs"));
        assert_eq!((section.counts(), section.hunks[0].lines.last().map(|line| line.unended)), ((1, 1), Some(true)));
        let added = of("added", (1, 0), Some("@@ -0,0 +1 @@\n+x"), None);
        assert!(matches!(&added.what, What::Lines(section) if section.old_path.is_none()) && added.became == Became::Added);
    }

    #[test]
    fn a_file_without_a_patch_says_why() {
        assert_eq!(of("modified", (9_000, 1), None, None).what, What::TooLarge);
        assert_eq!(of("modified", (0, 0), None, None).what, What::Binary);
        assert_eq!(of("renamed", (0, 0), None, Some("a")).what, What::Nothing);
        assert_eq!((page_of(0), page_of(99), page_of(100), page_of(2_999)), (1, 1, 2, 30));
    }
}
