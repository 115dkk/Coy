use super::*;

/// Every sentence of a language, by the name of its field.
fn sentences(words: &Words) -> Vec<(String, String)> {
    // What Rust writes of a value for a person who looks for a mistake has all of it, and names each part.
    let text = format!("{words:#?}");
    let mut found = Vec::new();
    let mut name = String::new();
    for line in text.lines().map(str::trim) {
        let value = match line.split_once(": ") {
            Some((field, value)) if field.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_') => {
                name = field.into();
                value
            }
            _ => line,
        };
        if let Some(sentence) = value.strip_prefix('"').and_then(|value| value.strip_suffix("\",")) {
            let number = found.iter().filter(|(field, _): &&(String, String)| field.split(' ').next() == Some(&name)).count();
            found.push((format!("{name} {number}"), sentence.replace("\\n", "\n").replace("\\\"", "\"")));
        }
    }
    found
}

fn places(sentence: &str) -> Vec<&str> {
    let mut places: Vec<_> = sentence.split('{').skip(1).map(|rest| rest.split('}').next().unwrap()).collect();
    places.sort_unstable();
    places
}

#[test]
fn every_language_fills_in_what_the_english_one_does() {
    let english = sentences(&en::WORDS);
    assert_eq!(english.len(), 81, "all of them were read");
    for words in ALL {
        let sentences = sentences(words);
        assert_eq!(sentences.len(), english.len(), "{}", words.tag);
        for ((name, sentence), (same, model)) in sentences.iter().zip(&english) {
            assert_eq!((name, places(sentence)), (same, places(model)), "{}: {sentence}", words.tag);
            assert!(!sentence.trim().is_empty() && !sentence.contains("  ") || name.starts_with("switches"), "{} {name}: {sentence:?}", words.tag);
            assert!(!sentence.contains(['\u{2014}', '\u{2013}', '\t']), "{} {name}: {sentence:?}", words.tag);
            let is_question_of_a_terminal = name.starts_with("go_on");
            assert_eq!(sentence.ends_with(' '), is_question_of_a_terminal, "{} {name}: {sentence:?}", words.tag);
        }
    }
}

/// A sentence that nobody translated says the same as the English one.
#[test]
fn no_sentence_is_left_in_english() {
    let same_everywhere = ["megabytes", "gigabytes", "folder", "version", "details", "tag"];
    let english = sentences(&en::WORDS);
    for words in ALL.into_iter().skip(1) {
        for ((name, sentence), (_, model)) in sentences(words).iter().zip(&english) {
            let field = name.split(' ').next().unwrap();
            assert!(sentence != model || same_everywhere.contains(&field), "{} {name}: {sentence:?}", words.tag);
        }
    }
}

#[test]
fn the_first_language_that_is_here_is_taken() {
    let tag = |preferred: &[&str]| negotiate(preferred.iter().copied()).tag;
    assert_eq!(tag(&["ko-KR", "en-US"]), "ko");
    assert_eq!(tag(&["ko_KR.UTF-8"]), "ko");
    assert_eq!(tag(&["nl-NL", "de_AT@euro"]), "de");
    assert_eq!((tag(&["zh-Hans-HK"]), tag(&["zh-HK"]), tag(&["zh_TW.UTF-8"]), tag(&["zh"])), ("zh-CN", "zh-TW", "zh-TW", "zh-CN"));
    assert_eq!((tag(&["pt-PT"]), tag(&["C.UTF-8"]), tag(&["", "nl"]), tag(&[])), ("pt-BR", "en", "en", "en"));
}

#[test]
fn a_folder_that_is_called_like_a_place_is_no_place() {
    assert_eq!(fill("{folder}: {size}", &[("folder", "/home/{size}"), ("size", "3 MB")]), "/home/{size}: 3 MB");
    assert_eq!(fill("nothing", &[]), "nothing");
}

#[test]
fn a_size_is_written_as_the_language_does_it() {
    let size = |bytes| (en::WORDS.size(bytes), fr::WORDS.size(bytes));
    assert_eq!(size(201_149_657), ("201 MB".into(), "201 Mo".into()));
    assert_eq!(size(999_600_000), ("1.0 GB".into(), "1,0 Go".into()));
    assert_eq!(size(2_460_000_000), ("2.5 GB".into(), "2,5 Go".into()));
    // Whoever has freed what the page asked for must not be asked for more.
    let at_least = |bytes| ko::WORDS.at_least(bytes);
    assert_eq!([at_least(1), at_least(100_000_001), at_least(1_230_000_000)], ["100 MB", "200 MB", "1.3 GB"]);
}
