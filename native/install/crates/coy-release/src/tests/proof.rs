use super::*;
use serde_json::{Value, json};
use sigstore_verify::crypto::sha256;
use sigstore_verify::trust_root::{SIGSTORE_PRODUCTION_TRUSTED_ROOT, TrustedRoot};

/// The proof of v0.1.0-pre.23, as it lies beside its archives, and what that release's `SHA256SUMS` says of two of them.
const REAL: &[u8] = include_bytes!("../../fixtures/coy-0.1.0-pre.23.sigstore.json");
const REAL_LINUX: &str = "450d2d3c74b2e6ab6899676a6567e126b7a001cd97a5a99dd303ea16fddce1b1";
const REAL_WINDOWS: &str = "fa99ab47a95066e5e6a7d03a6bb43fb4e8504413b9083907d65bece4b514d424";

#[test]
fn the_real_proof_holds_for_its_archives() {
    let checker = Checker::new();
    for (system, sha256) in [(LINUX, REAL_LINUX), (WINDOWS, REAL_WINDOWS)] {
        let proven = checker.check_for(REAL, &v("0.1.0-pre.23"), system).unwrap();
        assert_eq!((proven.sha256.to_hex(), proven.made), (sha256.to_owned(), 1_798_135_435));
    }
}

#[test]
fn the_real_proof_holds_for_nothing_else() {
    let checker = Checker::new();
    let check = |proof: &[u8], version: &str| checker.check_for(proof, &v(version), LINUX);
    // An older version cannot pass for a newer one: the proof names it.
    for other in ["0.1.0-pre.24", "0.1.0-pre.2", "0.1.0", "9.9.9"] {
        assert_eq!(check(REAL, other), Err(Error::Unproven), "{other}");
    }
    assert_eq!(checker.check_for(REAL, &v("0.1.0-pre.23"), System { key: "linux-arm64", ending: "tar.gz" }), Err(Error::Unproven));
    for length in [0, 1, 100, REAL.len() / 2, REAL.len() - 2] {
        assert_eq!(check(&REAL[..length], "0.1.0-pre.23"), Err(Error::Unproven), "{length} bytes of it");
    }
    assert_eq!(check(b"{}", "0.1.0-pre.23"), Err(Error::Unproven));

    // Whatever part of it is changed, and still can be read, it is not taken.
    let real: Value = serde_json::from_slice(REAL).unwrap();
    let mut tried = 0;
    each_text(&real, &mut Vec::new(), &mut |path, text| {
        // These two say in which form the rest is, and another form is refused before anything else.
        if text.len() < 20 && text.parse::<u64>().is_err() {
            return;
        }
        for part in [1, 5, 9] {
            let (at, letter) = text.char_indices().nth(text.chars().count() * part / 10).unwrap();
            // Two things say nothing that is not signed elsewhere: the log's name before its signature, and the last digit of the size of its
            // tree, for a tree that is a little smaller has the same way from this entry to its root.
            let label = text.find('\u{2014}').is_some_and(|label| (label..text.rfind(' ').unwrap()).contains(&at));
            if label || path.last().unwrap() == "treeSize" && at + 1 == text.len() {
                continue;
            }
            let mut changed = real.clone();
            let place = path.iter().fold(&mut changed, |value, step| match step.parse::<usize>() {
                Ok(index) if value.is_array() => &mut value[index],
                _ => &mut value[step.as_str()],
            });
            *place = json!(format!("{}{}{}", &text[..at], if letter == '1' { '2' } else { '1' }, &text[at + letter.len_utf8()..]));
            assert_eq!(check(changed.to_string().as_bytes(), "0.1.0-pre.23"), Err(Error::Unproven), "{} at {at}", path.join("."));
            tried += 1;
        }
    });
    assert!(tried > 60, "only {tried} places were tried");
}

/// Calls `with` for each text in it and the way there.
fn each_text(value: &Value, path: &mut Vec<String>, with: &mut dyn FnMut(&[String], &str)) {
    let inner: Vec<(String, &Value)> = match value {
        Value::String(text) => return with(path, text),
        Value::Array(list) => list.iter().enumerate().map(|(index, value)| (index.to_string(), value)).collect(),
        Value::Object(map) => map.iter().map(|(name, value)| (name.clone(), value)).collect(),
        _ => return,
    };
    for (step, value) in inner {
        path.push(step);
        each_text(value, path, with);
        path.pop();
    }
}

/// What an old Coy does when the roots that it carries have been replaced meanwhile: it takes nothing any more, and says so.
#[test]
fn without_the_right_roots_nothing_is_taken() {
    let real: Value = serde_json::from_str(SIGSTORE_PRODUCTION_TRUSTED_ROOT).unwrap();
    for gone in ["tlogs", "certificateAuthorities", "ctlogs"] {
        let mut roots = real.clone();
        roots[gone] = json!([]);
        let checker = Checker::with(&TrustedRoot::from_json(&roots.to_string()).unwrap());
        assert_eq!(checker.check_for(REAL, &v("0.1.0-pre.23"), LINUX), Err(Error::Unproven), "{gone}");
    }
}

#[test]
fn a_run_of_anything_but_the_release_workflow_on_main_proves_nothing() {
    let sigstore = Sigstore::new();
    let checker = Checker::with(&sigstore.roots());
    let (version, name) = (v("0.2.0"), LINUX.archive(&v("0.2.0")));
    let run = Run::that_made(&name, b"archive");
    let check = |run: &Run| checker.check_for(&sigstore.prove(run), &version, LINUX);
    let good = check(&run).unwrap();
    assert_eq!((good.sha256, good.made), (sha256(b"archive"), run.logged_at as u64));

    let digest = |sha256: &str| json!({ "sha256": sha256 });
    let ours = run.workflow.clone();
    let (now, minute) = (coy_home::now() as i64, 60);
    for (what, run) in [
        ("a fork", Run { workflow: ours.replace("115dkk", "somebody"), repository: "https://github.com/somebody/Coy", ..run.clone() }),
        ("a fork that says it is Coy", Run { workflow: ours.replace("115dkk", "somebody"), ..run.clone() }),
        ("another workflow", Run { workflow: ours.replace("release.yml", "ci.yml"), ..run.clone() }),
        ("a branch", Run { workflow: ours.replace("/main", "/other"), branch: "refs/heads/other", ..run.clone() }),
        ("a tag", Run { workflow: ours.replace("heads/main", "tags/v0.2.0"), branch: "refs/tags/v0.2.0", ..run.clone() }),
        ("a pull request", Run { workflow: ours.replace("heads/main", "pull/7/merge"), branch: "refs/pull/7/merge", ..run.clone() }),
        ("Coy's workflow, called by somebody else's", Run { repository: "https://github.com/somebody/else", ..run.clone() }),
        ("another repository that got the name of Coy's", Run { number: "1476114461", ..run.clone() }),
        ("Coy's workflow, called from another branch", Run { branch: "refs/heads/other", ..run.clone() }),
        ("somebody who is no workflow", Run { issuer: "https://accounts.google.com", ..run.clone() }),
        ("a proof of something else", Run { kind: "https://openvex.dev/ns", ..run.clone() }),
        ("no such name", Run { files: vec![(LINUX.archive(&v("0.1.0")), run.files[0].1.clone())], ..run.clone() }),
        ("the name twice", Run { files: [run.files.clone(), vec![(name.clone(), digest(&"0".repeat(64)))]].concat(), ..run.clone() }),
        ("no digest", Run { files: vec![(name.clone(), json!({}))], ..run.clone() }),
        ("a digest of another kind", Run { files: vec![(name.clone(), json!({ "sha512": "0".repeat(128) }))], ..run.clone() }),
        ("logged after the certificate was over", Run { signed_at: now - 60 * minute, logged_at: now - 40 * minute, ..run.clone() }),
        ("logged before there was a certificate", Run { signed_at: now - minute, logged_at: now - 9 * minute, ..run.clone() }),
    ] {
        assert_eq!(check(&run), Err(Error::Unproven), "{what}");
    }
    assert_eq!(Checker::with(&Sigstore::new().roots()).check_for(&sigstore.prove(&run), &version, LINUX), Err(Error::Unproven), "other roots");
    assert_eq!(Checker::new().check_for(&sigstore.prove(&run), &version, LINUX), Err(Error::Unproven), "the real roots");
}

/// The clock of this computer is a day behind: from there the proof is of tomorrow.
#[test]
fn a_proof_from_the_future_means_that_the_clock_is_wrong() {
    let sigstore = Sigstore::new();
    let tomorrow = coy_home::now() as i64 + 24 * 60 * 60;
    let run = Run { signed_at: tomorrow, logged_at: tomorrow + 1, ..Run::that_made(&LINUX.archive(&v("0.2.0")), b"archive") };
    assert_eq!(Checker::with(&sigstore.roots()).check_for(&sigstore.prove(&run), &v("0.2.0"), LINUX), Err(Error::Clock));
}
