//! The search for a project's files by name (`search/start`, answered on the feed `search:<id>`), and the rule by which a name
//! matches: the core's (`rank.rs`, shared/file-match.ts), for the files that the core did not search for.

use std::cmp::Ordering;
use std::ops::Range;

use mixdog_app_server_client::{Json, RpcNotification};
use serde_json::json;

/// A search that the core holds open. It answers each question on the feed in its own time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSearch {
    id: String,
    asked: Option<String>,
}

impl FileSearch {
    /// `id` is one that no other client of the core uses.
    pub fn new(id: String) -> Self {
        Self { id, asked: None }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn feed(&self) -> String {
        format!("search:{}", self.id)
    }

    /// The params of `search/update` for `query`, the only question that is answered from now on.
    pub fn ask(&mut self, query: &str) -> Json {
        self.asked = Some(query.to_owned());
        json!({ "sessionId": self.id, "query": query })
    }

    /// The last question.
    pub fn asked(&self) -> Option<&str> {
        self.asked.as_deref()
    }

    /// The files that a notification answers the last question with, best match first and a folder with a slash at its end. `None`
    /// for anything else, an answer to an earlier question among it.
    pub fn read(&self, notification: &RpcNotification) -> Option<Vec<String>> {
        let params = notification.params.as_ref().filter(|_| notification.method == "search/updated")?;
        if params["sessionId"] != self.id || params["query"].as_str() != Some(self.asked()?) {
            return None;
        }
        let path = |file: &Json| {
            let path = file["path"].as_str()?;
            Some(if file["matchType"] == "directory" { format!("{path}/") } else { path.to_owned() })
        };
        Some(params["files"].as_array()?.iter().filter_map(path).collect())
    }
}

/// How a path answers a query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// 0 is the best: the name is the query, begins with it, has a word that does, contains it; then the same for a folder on the way.
    tier: u8,
    /// The bytes of the path that match.
    pub range: Range<usize>,
}

/// `None` when `query` is nowhere in `path`. Scattered letters are no match, and everything matches an empty query.
pub fn matched(path: &str, query: &str) -> Option<Match> {
    let needle: Vec<char> = query.trim().replace('\\', "/").to_lowercase().chars().collect();
    if needle.is_empty() {
        return Some(Match { tier: 0, range: 0..0 });
    }
    let entry: Vec<(usize, char)> = path.strip_suffix('/').unwrap_or(path).char_indices().collect();
    let lower: Vec<char> = entry.iter().map(|(_, c)| c.to_lowercase().next().unwrap_or(*c)).collect();
    let name = lower.iter().rposition(|c| *c == '/').map_or(0, |at| at + 1);
    let tier = |at: usize| match at.cmp(&name) {
        Ordering::Equal if is_whole(&lower[at + needle.len()..]) => 0,
        Ordering::Equal => 1,
        Ordering::Greater if starts_word(entry[at - 1].1, entry[at].1) => 2,
        Ordering::Greater => 3,
        Ordering::Less if at == 0 || lower[at - 1] == '/' => 4,
        Ordering::Less => 5,
    };
    let found = lower.windows(needle.len()).enumerate().filter(|(_, part)| *part == needle).map(|(at, _)| (tier(at), at)).min()?;
    let byte = |at: usize| entry.get(at).map_or(entry.last().map_or(0, |(start, c)| start + c.len_utf8()), |(start, _)| *start);
    Some(Match { tier: found.0, range: byte(found.1)..byte(found.1 + needle.len()) })
}

/// Whether nothing but an extension is left of a name.
fn is_whole(rest: &[char]) -> bool {
    rest.first().is_none_or(|c| *c == '.' && !rest[1..].contains(&'.'))
}

/// After a separator, or a capital after a small letter.
fn starts_word(before: char, c: char) -> bool {
    matches!(before, '-' | '_' | '.' | ' ') || (c.is_uppercase() && !before.is_uppercase())
}

/// Best match first; of two as good the one that lies less deep, then the shorter one.
pub fn compare(left: (&str, &Match), right: (&str, &Match)) -> Ordering {
    let key = |(path, found): (&str, &Match)| (found.tier, path.trim_end_matches('/').matches('/').count(), path.encode_utf16().count());
    key(left).cmp(&key(right)).then_with(|| left.0.cmp(right.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(id: &str, query: &str, files: Json) -> RpcNotification {
        serde_json::from_value(json!({ "method": "search/updated", "params": { "sessionId": id, "query": query, "files": files } })).unwrap()
    }

    #[test]
    fn an_answer_belongs_to_the_last_question() {
        let mut search = FileSearch::new("one".into());
        let [a, b] = ["a", "b"].map(|query| answer("one", query, json!([{ "path": format!("{query}.rs"), "matchType": "file" }])));
        assert_eq!(search.read(&a), None, "nothing was asked");
        assert_eq!(search.ask("a"), json!({ "sessionId": "one", "query": "a" }));
        search.ask("b");
        assert_eq!(search.read(&a), None);
        assert_eq!(search.read(&b), Some(vec!["b.rs".to_owned()]));
        assert_eq!(search.read(&answer("two", "b", json!([]))), None, "another search");
        assert_eq!(search.feed(), "search:one");
    }

    #[test]
    fn an_answer_names_files_and_folders() {
        let mut search = FileSearch::new("one".into());
        search.ask("");
        let files = json!([{ "path": "docs/설계 문서", "matchType": "directory" }, { "path": "첫 화면.md", "matchType": "file" }, {}]);
        assert_eq!(search.read(&answer("one", "", files)), Some(vec!["docs/설계 문서/".to_owned(), "첫 화면.md".to_owned()]));
        let done = serde_json::from_value(json!({ "method": "search/completed", "params": { "sessionId": "one", "query": "" } })).unwrap();
        assert_eq!(search.read(&done), None);
    }

    #[test]
    fn a_name_matches_as_the_core_matches_it() {
        let tier = |path: &str, query: &str| matched(path, query).map(|found| found.tier);
        assert_eq!(tier("src/Main.rs", "main"), Some(0));
        assert_eq!(tier("src/main.test.rs", "main"), Some(1));
        assert_eq!(tier("src/main_loop.rs", "main"), Some(1));
        assert_eq!(tier("src/app-main.rs", "main"), Some(2));
        assert_eq!(tier("src/appMain.rs", "main"), Some(2));
        assert_eq!(tier("src/xmainx.rs", "main"), Some(3));
        assert_eq!(tier("main/x.rs", "main"), Some(4));
        assert_eq!(tier("amain/x.rs", "main"), Some(5));
        assert_eq!(tier("src/main/", "main"), Some(0));
        assert_eq!(tier("a/b.rs", "mn"), None);
        assert_eq!(tier("a.rs", "a.rs.bak"), None);
        assert_eq!(tier("anything", " "), Some(0));
    }

    #[test]
    fn the_matched_part_is_a_part_of_the_path() {
        for (path, query, part) in
            [("docs/설계 문서/첫 화면.md", "화면", "화면"), ("src/Main.rs", "MAIN", "Main"), ("src/lib.rs", "src\\l", "src/l"), ("끝", "끝", "끝")]
        {
            assert_eq!(&path[matched(path, query).unwrap().range], part);
        }
    }

    #[test]
    fn the_best_match_comes_first() {
        let mut paths = ["b/c/main.rs", "src/app-main.rs", "main.rs", "lib/main.rs", "main/x.rs"];
        paths.sort_by(|a, b| compare((a, &matched(a, "main").unwrap()), (b, &matched(b, "main").unwrap())));
        assert_eq!(paths, ["main.rs", "lib/main.rs", "b/c/main.rs", "src/app-main.rs", "main/x.rs"]);
    }
}
