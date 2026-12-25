use super::*;
use crate::{Answer, Asked};
use serde_json::{Value, json};

/// A release as GitHub lists it, with all its files.
fn listed(tag: &str, trial: bool) -> Value {
    let version = tag.trim_start_matches('v');
    let asset = |name: String, size: u64| json!({ "name": name, "size": size, "state": "uploaded", "browser_download_url": "https://evil.example/" });
    json!({
        "tag_name": tag, "draft": false, "prerelease": trial, "body": "What is new",
        "assets": [
            asset(format!("coy-{version}-linux-x64.tar.gz"), 100), asset(format!("coy-{version}-win32-x64.zip"), 200),
            asset(format!("coy-{version}.sigstore.json"), 10), asset("SHA256SUMS".into(), 1),
        ],
    })
}

fn read(list: Value) -> Vec<Release> {
    releases::read(list.to_string().as_bytes(), releases::asked_at(&v("0.1.0-pre.1")), LINUX).unwrap()
}

#[test]
fn what_follows_depends_on_what_the_person_has() {
    let trials = ["v0.1.0-pre.9", "v0.1.0-pre.10", "v0.1.0-pre.2", "v1.3.0-pre.1"].map(|tag| listed(tag, true));
    let stable = ["v1.1.0", "v1.2.0", "v1.1.1"].map(|tag| listed(tag, false));
    let all = read(json!([&trials[..], &stable[..]].concat()));
    let only_trials = read(json!(trials[..3]));
    let next = |releases: &[Release], from: &str, failed: &[&str]| {
        let failed: Vec<_> = failed.iter().map(|failed| v(failed)).collect();
        releases::next(releases, &v(from), &failed).map(|release| release.version.to_string())
    };
    let is = |version: &str| Some(version.to_owned());
    // The list is in no order: GitHub puts 0.1.0-pre.10 behind 0.1.0-pre.2.
    assert_eq!(next(&only_trials, "0.1.0-pre.2", &[]), is("0.1.0-pre.10"));
    assert_eq!(next(&only_trials, "0.1.0-pre.10", &[]), None, "never back");
    assert_eq!(next(&only_trials, "0.1.0-pre.11", &[]), None);
    assert_eq!(next(&only_trials, "0.1.0-pre.2", &["0.1.0-pre.10"]), is("0.1.0-pre.9"), "one that failed here is none");
    assert_eq!(next(&all, "0.1.0-pre.10", &[]), is("1.3.0-pre.1"));
    assert_eq!(next(&all, "0.1.0-pre.10", &["1.3.0-pre.1"]), is("1.2.0"), "from a trial to a stable one");
    assert_eq!(next(&all, "1.1.0", &[]), is("1.2.0"), "from a stable one to stable ones only");
    assert_eq!(next(&all, "1.2.0", &[]), None);
    // The owner took a stable one back by calling it a trial.
    let back = read(json!([listed("v1.2.0", false), listed("v1.2.1", true)]));
    assert_eq!(next(&back, "1.1.0", &[]), is("1.2.0"));
    // Below 1.0.0 all of them are trials, with -pre or without, and nobody is left behind on one.
    let early = read(json!(["v0.1.0-pre.28", "v0.1.0", "v0.2.0"].map(|tag| listed(tag, true))));
    for from in ["0.1.0-pre.28", "0.1.0", "0.1.1"] {
        assert_eq!(next(&early, from, &[]), is("0.2.0"), "{from}");
    }
    assert_eq!(next(&all, "0.2.0", &["1.3.0-pre.1"]), is("1.2.0"));
    let asked = |from: &str| releases::asked_at(&v(from)).ends_with("/latest");
    assert_eq!(["0.1.0-pre.28", "0.2.0", "1.0.0-pre.1", "1.0.0"].map(asked), [false, false, false, true]);
}

#[test]
fn only_whole_versions_of_coy_are_on_the_list() {
    let mut draft = listed("v0.9.0", false);
    draft["draft"] = json!(true);
    let mut without_proof = listed("v0.1.0-pre.22", true);
    without_proof["assets"].as_array_mut().unwrap().remove(2);
    let mut unfinished = listed("v0.9.1", false);
    unfinished["assets"][0]["state"] = json!("starter");
    let odd = json!({ "tag_name": null, "draft": "no" });
    let others = ["voice-runtime-v1.10.2", "runtime-v0.4.2", "v1", "0.9.2", "v0.9.3+build", "v../../x", "vv0.9.4"].map(|tag| listed(tag, false));
    let list = [&[draft, without_proof, unfinished, odd, json!(7)], &others[..], &[listed("v0.1.0-pre.23", true)]].concat();
    let read = read(json!(list));
    let [release] = &read[..] else { panic!("{read:?}") };
    assert_eq!(release.version, v("0.1.0-pre.23"));
    assert_eq!(release.archive, Asset { name: "coy-0.1.0-pre.23-linux-x64.tar.gz".into(), size: 100 });
    assert_eq!(release.page(), "https://github.com/115dkk/Coy/releases/tag/v0.1.0-pre.23");
    // Whatever address the list names, this one is asked.
    assert_eq!(release.address(&release.proof), "https://github.com/115dkk/Coy/releases/download/v0.1.0-pre.23/coy-0.1.0-pre.23.sigstore.json");
}

fn github(server: &Server) -> GitHub {
    let mut github = GitHub::new();
    github.wire = wire(&server.here);
    github
}

fn ask(github: &mut GitHub) -> Asked {
    github.ask_from(&v("0.1.0-pre.9"), &[])
}

#[test]
fn it_asks_once_and_then_only_whether_something_changed() {
    let server = Server::with(|question| match question.header("if-none-match") {
        Some("\"first\"") => status(304),
        _ => Reply { headers: vec![("etag", "\"first\"".into())], ..ok(json!([listed("v0.2.0", false)]).to_string()) },
    });
    let mut github = github(&server);
    for _ in 0..2 {
        let asked = ask(&mut github);
        let Answer::Newer(release) = asked.answer else { panic!("{asked:?}") };
        assert_eq!((release.version, asked.again), (v("0.2.0"), Duration::from_secs(4 * 3600)));
    }
    assert_eq!(github.ask_from(&v("0.3.0-pre.1"), &[]).answer, Answer::Newest);
    let asked = server.asked();
    assert_eq!(asked.iter().map(|question| question.header("if-none-match")).collect::<Vec<_>>(), [None, Some("\"first\""), Some("\"first\"")]);
    assert_eq!((&*asked[0].host, &*asked[0].path), ("api.github.com", "/repos/115dkk/Coy/releases?per_page=30"));
    // Nothing else goes out, and what does is the same for everybody.
    let mut sent = asked[0].headers.clone();
    sent.sort_unstable();
    let sent: Vec<_> = sent.iter().map(|(name, value)| format!("{name}: {value}")).collect();
    let all =
        ["accept-encoding: identity", "accept: application/vnd.github+json", "host: api.github.com", "user-agent: Coy", "x-github-api-version: 2022-11-28"];
    assert_eq!(
        {
            let mut sent = sent;
            sent.sort_unstable();
            sent
        },
        all
    );
}

#[test]
fn a_setup_puts_in_the_newest_version_or_its_own() {
    let trials = json!([listed("v0.1.0-pre.2", true), listed("v0.1.0-pre.3", true), listed("v0.1.0-pre.4", true)]).to_string();
    let server = Server::with(move |question| if question.path.ends_with("/latest") { ok(listed("v1.2.0", false).to_string()) } else { ok(trials.clone()) });
    let mut github = github(&server);
    let mut puts_in = |own: &str, failed: &[&str]| {
        let failed: Vec<_> = failed.iter().map(|failed| v(failed)).collect();
        github.to_install(&v(own), &failed).unwrap().map(|release| release.version.to_string())
    };
    assert_eq!(puts_in("0.1.0-pre.2", &[]).as_deref(), Some("0.1.0-pre.4"));
    assert_eq!(puts_in("0.1.0-pre.4", &[]).as_deref(), Some("0.1.0-pre.4"), "nothing is newer than its own");
    assert_eq!(puts_in("0.1.0-pre.3", &["0.1.0-pre.4"]).as_deref(), Some("0.1.0-pre.3"), "the newer one did not work here");
    assert_eq!(puts_in("1.1.0", &[]).as_deref(), Some("1.2.0"));
    assert_eq!(puts_in("1.2.0", &[]).as_deref(), Some("1.2.0"));
    assert_eq!(puts_in("0.1.0-pre.9", &[]), None, "its own was withdrawn");
}

/// Everybody at an Internet café has one address, and GitHub answers it sixty times an hour.
#[test]
fn a_setup_finds_its_own_version_when_github_takes_no_more_questions() {
    let released = Released::new(&Sigstore::new(), "0.1.0-pre.2");
    let expected = released.release.clone();
    let server = Server::with(move |question| if question.host == "api.github.com" { status(403) } else { released.answer(question) });
    let mut github = github(&server);
    let found = github.to_install(&v("0.1.0-pre.2"), &[]).unwrap().unwrap();
    assert_eq!((found.version, found.archive, found.proof.name), (expected.version, expected.archive, expected.proof.name));
    assert_eq!(server.asked().last().unwrap().header("range"), Some("bytes=0-0"), "no more than that is asked for");
    assert_eq!(github.to_install(&v("0.1.0-pre.3"), &[]), Ok(None));
    let server = Server::with(|question| status(if question.host == "api.github.com" { 403 } else { 500 }));
    assert_eq!(self::github(&server).to_install(&v("0.1.0-pre.2"), &[]), Err(Error::Unreachable));
}

/// The list is full of trials, so somebody who has a stable version asks for the newest of those by itself.
#[test]
fn from_a_stable_version_only_the_newest_stable_one_is_asked_for() {
    let server = Server::with(|question| match (&*question.path, question.header("if-none-match")) {
        ("/repos/115dkk/Coy/releases/latest", None) => ok(listed("v1.2.0", false).to_string()),
        ("/repos/115dkk/Coy/releases?per_page=30", None) => ok(json!([listed("v1.3.0-pre.40", true)]).to_string()),
        // It would be the other answer.
        _ => status(304),
    });
    let mut github = github(&server);
    let mut next = |from: &str, failed: &[Version]| match github.ask_from(&v(from), failed).answer {
        Answer::Newer(release) => Some(release.version.to_string()),
        answer => {
            assert_eq!(answer, Answer::Newest, "{from}");
            None
        }
    };
    assert_eq!(next("1.1.0", &[]).as_deref(), Some("1.2.0"));
    assert_eq!(next("1.3.0-pre.1", &[]).as_deref(), Some("1.3.0-pre.40"));
    assert_eq!(next("0.2.0", &[]).as_deref(), Some("1.3.0-pre.40"));
}

#[test]
fn a_home_asks_from_the_version_that_waits_for_the_next_start() {
    let server = Server::with(|_| ok(json!([listed("v0.1.0-pre.2", true), listed("v0.1.0-pre.3", true)]).to_string()));
    let mut github = github(&server);
    let trial = Trial::with(&["0.1.0-pre.1", "0.1.0-pre.2"]);
    let newer = |asked: Asked| if let Answer::Newer(release) = asked.answer { Some(release.version) } else { None };
    assert_eq!(newer(github.ask(&trial.0, &v("0.1.0-pre.1"))), Some(v("0.1.0-pre.3")));
    // Its program is gone, so the older one was started in its place, and there is nothing newer than that one but these.
    std::fs::remove_file(trial.0.program(&v("0.1.0-pre.2"))).unwrap();
    let mut held = trial.0.hold(Duration::from_secs(5)).unwrap();
    held.state.go_back(&trial.0).unwrap();
    held.keep().unwrap();
    drop(held);
    assert_eq!(newer(github.ask(&trial.0, &v("0.1.0-pre.1"))), Some(v("0.1.0-pre.3")));
}

#[test]
fn a_bad_answer_is_no_error_and_says_when_to_ask_again() {
    let minutes = |minutes: u64| Duration::from_secs(minutes * 60);
    let limited = |code, wait: Option<&str>| Reply { headers: wait.map(|wait| ("retry-after", wait.to_owned())).into_iter().collect(), ..status(code) };
    let list = json!([listed("v0.2.0", false)]).to_string();
    for (reply, error, again) in [
        (limited(403, None), Error::TooManyQuestions, minutes(60)),
        (limited(429, Some("1800")), Error::TooManyQuestions, minutes(30)),
        (limited(429, Some("0")), Error::TooManyQuestions, minutes(1)),
        (limited(429, Some("99999999999")), Error::TooManyQuestions, minutes(24 * 60)),
        (limited(429, Some("Fri, 25 Dec 2026 00:00:00 GMT")), Error::TooManyQuestions, minutes(60)),
        (status(500), Error::Unreachable, minutes(10)),
        // It has moved, or is gone for good: in ten minutes the answer is the same.
        (status(404), Error::Unreachable, minutes(4 * 60)),
        (status(451), Error::Unreachable, minutes(4 * 60)),
        (status(304), Error::Unreachable, minutes(10)),
        (ok("<html>Sign in to this Wi-Fi</html>"), Error::Unreachable, minutes(4 * 60)),
        (ok("{}"), Error::Unreachable, minutes(4 * 60)),
        (Reply { cut: Some(20), ..ok(list.clone()) }, Error::Unreachable, minutes(10)),
        (Reply { endless: true, ..ok(vec![b' '; 17 << 20]) }, Error::Unreachable, minutes(10)),
    ] {
        let said = format!("{} {:?}", reply.status, reply.headers);
        let server = Server::with(move |_| reply.clone());
        assert_eq!(ask(&mut github(&server)), Asked { answer: Answer::Unknown(error), again }, "{said}");
    }
    // One that sends a letter now and then would keep it for days.
    let slow = Server::with(move |_| Reply { slow: Some((10, Duration::from_millis(20))), ..ok(list.clone()) });
    let mut patient = github(&slow);
    patient.wire.small = Duration::from_millis(500);
    assert_eq!(ask(&mut patient), Asked { answer: Answer::Unknown(Error::Unreachable), again: minutes(10) });
    // Nobody is there at all.
    let mut nobody = GitHub::new();
    nobody.wire = wire(&Here { port: 1, ..Server::with(|_| status(500)).here });
    assert_eq!(ask(&mut nobody), Asked { answer: Answer::Unknown(Error::Unreachable), again: minutes(10) });
}

#[test]
fn it_goes_nowhere_but_to_github() {
    let list = json!([listed("v0.2.0", false)]).to_string();
    let to = |address: &'static str| {
        let list = list.clone();
        let server = Server::with(move |question| if question.path.starts_with("/repos/") { redirect(address) } else { ok(list.clone()) });
        let asked = ask(&mut github(&server));
        (matches!(asked.answer, Answer::Newer(_)), server.paths()[1..].to_vec())
    };
    // GitHub sends whoever asks for a repository with an old name there.
    assert_eq!(to("https://api.github.com/repositories/1476114460/releases"), (true, vec!["api.github.com/repositories/1476114460/releases".into()]));
    assert_eq!(to("/repositories/1476114460/releases"), (true, vec!["api.github.com/repositories/1476114460/releases".into()]));
    for elsewhere in [
        "https://evil.example/list",
        "http://api.github.com/list",
        "https://api.github.com:8443/list",
        "https://somebody:secret@api.github.com/list",
        "https://api.github.com@evil.example/list",
        "https://githubusercontent.com.evil.example/list",
        "https://evilgithubusercontent.com/list",
        "//evil.example/list",
        "file:///etc/passwd",
        "",
        "https://",
    ] {
        let (found, asked) = to(elsewhere);
        assert!(!found, "{elsewhere}");
        assert!(asked.iter().all(|asked| asked.starts_with("api.github.com/repos/")), "{elsewhere}: {asked:?}");
    }
}

#[test]
fn a_clock_that_is_wrong_is_told_from_a_network_that_is_gone() {
    for (from, to) in [(-9, -2), (2, 9)] {
        let server = Server::valid(from, to, |_| ok("[]"));
        assert_eq!(ask(&mut github(&server)).answer, Answer::Unknown(Error::Clock));
        assert_eq!(server.asked().len(), 0);
    }
    // Somebody else's certificate is no matter of the clock.
    let server = Server::with(|_| ok("[]"));
    let mut github = github(&server);
    github.wire.here = Some(Here { root: Server::with(|_| ok("[]")).here.root, ..server.here.clone() });
    assert_eq!(ask(&mut github).answer, Answer::Unknown(Error::Unreachable));
}
