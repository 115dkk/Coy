//! Which language a file is written in, by its name or its first line, as the Kit's highlighter calls the language. A file that none of the
//! Kit's grammars reads is plain text. The Markdown element finds the language of a code block by itself, by what stands after the fence.

/// Over this many bytes a text is shown without colours, and its lines are not wrapped. The highlighter reads a megabyte in a second at
/// worst (without the compiler's optimisations), beside the interface; from there on what it holds grows to many times the text.
pub const COLOURED: usize = 2 << 20;

pub const PLAIN: &str = "text";

const BY_ENDING: &[(&str, &[&str])] = &[
    ("bash", &["sh", "bash", "zsh", "ksh", "bats", "ebuild", "envrc"]),
    ("c", &["c", "h"]),
    ("cpp", &["cc", "cpp", "cxx", "c++", "hh", "hpp", "hxx", "h++", "ipp", "inl", "ino", "cppm", "ixx"]),
    ("csharp", &["cs", "csx"]),
    ("css", &["css", "scss", "less", "pcss"]),
    ("diff", &["diff", "patch"]),
    ("go", &["go"]),
    ("html", &["html", "htm", "xhtml", "vue", "svelte", "xml", "svg", "xaml", "csproj", "vbproj", "fsproj", "props", "targets", "plist", "resx", "xsd", "xsl"]),
    ("java", &["java"]),
    ("javascript", &["js", "mjs", "cjs", "jsx"]),
    ("json", &["json", "jsonc", "json5", "jsonl", "ndjson", "geojson", "webmanifest", "ipynb", "map", "har", "code-workspace"]),
    ("kotlin", &["kt", "kts"]),
    ("markdown", &["md", "markdown", "mdx", "mdc"]),
    ("python", &["py", "pyi", "pyw", "pyx"]),
    ("rust", &["rs"]),
    ("sql", &["sql", "ddl", "psql"]),
    ("toml", &["toml"]),
    ("tsx", &["tsx"]),
    ("typescript", &["ts", "mts", "cts"]),
    ("yaml", &["yaml", "yml", "clangd", "clang-format"]),
];

const BY_NAME: &[(&str, &[&str])] = &[
    ("bash", &[".bashrc", ".bash_profile", ".bash_aliases", ".profile", ".zshrc", ".zprofile", ".zshenv", "pkgbuild", "apkbuild"]),
    ("json", &[".babelrc", ".eslintrc", ".prettierrc", ".swcrc", "composer.lock", "flake.lock", "bun.lock"]),
    ("python", &["sconstruct", "wscript"]),
    ("toml", &["cargo.lock", "poetry.lock", "uv.lock", "pdm.lock", "pipfile"]),
    ("yaml", &["podfile.lock", ".clang-tidy"]),
];

/// The first line of a script names what runs it.
const BY_SCRIPT: &[(&str, &[&str])] = &[
    ("bash", &["sh", "bash", "dash", "zsh", "ksh"]),
    ("python", &["python", "python2", "python3"]),
    ("javascript", &["node", "bun"]),
    ("typescript", &["deno", "tsx", "ts-node"]),
];

fn listed(table: &[(&'static str, &[&str])], what: &str) -> Option<&'static str> {
    table.iter().find(|(_, all)| all.contains(&what)).map(|(language, _)| *language)
}

/// The language of the file called `name`, which begins with `text`.
pub fn language(name: &str, text: &str) -> &'static str {
    let name = name.to_lowercase();
    let by_ending = || listed(BY_ENDING, name.rsplit_once('.')?.1);
    listed(BY_NAME, &name).or_else(by_ending).or_else(|| by_script(text)).unwrap_or(PLAIN)
}

fn by_script(text: &str) -> Option<&'static str> {
    let line = text.lines().next()?.strip_prefix("#!")?;
    let mut words = line.split_whitespace().map(|word| word.rsplit('/').next().unwrap_or(word));
    let program = words.find(|word| *word != "env" && !word.starts_with('-') && !word.contains('='))?;
    listed(BY_SCRIPT, program)
}

/// It can be read as a page, too.
pub fn is_markdown(name: &str) -> bool {
    language(name, "") == "markdown"
}

/// Its lines are sentences, which go on in the next line.
pub fn is_prose(name: &str) -> bool {
    let name = name.to_lowercase();
    is_markdown(&name) || [".txt", ".rst", ".adoc", ".org"].iter().any(|ending| name.ends_with(ending))
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use gpui_kit::component::highlighter::LanguageRegistry;

    use super::*;

    #[test]
    fn a_file_is_known_by_its_name_or_its_first_line() {
        let named = |name| language(name, "");
        assert_eq!(["main.rs", "App.TSX", "a.test.mjs", "Cargo.lock", ".bashrc"].map(named), ["rust", "tsx", "javascript", "toml", "bash"]);
        assert_eq!(["Makefile", "LICENSE", "a.unknown", "rs", ".rs."].map(named), [PLAIN; 5]);
        assert_eq!(language("run", "#!/usr/bin/env -S python3 -u\nprint()"), "python");
        assert_eq!(language("run", "#!/bin/sh"), "bash");
        assert_eq!(language("run", "#!/usr/bin/perl"), PLAIN);
        assert_eq!(language("run.js", "#!/bin/sh"), "javascript", "the name counts more");
        assert!(is_markdown("읽어 보기.MD") && !is_markdown("a.txt"));
        assert!(is_prose("a.txt") && !is_prose("a.rs"));
    }

    /// A language that the Kit was built without would be shown without colours, and say nothing about it.
    #[test]
    fn every_language_has_its_grammar() {
        for (language, _) in BY_ENDING.iter().chain(BY_NAME).chain(BY_SCRIPT) {
            assert!(LanguageRegistry::singleton().language(language).is_some_and(|known| known.has_grammar()), "{language}");
        }
        for (at, (_, endings)) in BY_ENDING.iter().enumerate() {
            let twice = BY_ENDING[at + 1..].iter().find(|(_, others)| others.iter().any(|other| endings.contains(other)));
            assert_eq!(twice, None);
        }
    }
}
