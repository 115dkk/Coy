//! The desktop takes a sign-in over through the real server: the method table, the claim of the engine, and the one connection over which it is
//! asked. Nobody else gets anywhere.
#![allow(clippy::disallowed_types, reason = "a test writes the database of its Firefox")]

use super::*;
use mixdog_app_server_daemon::sign_ins::firefox::Places;
use mixdog_fsio as fs;
use mixdog_fsio::Unlaned;

const READ: &str = "browser/signIns/read";
const TAKE: &str = "browser/signIns/take";
const FORGET: &str = "browser/signIns/forget";

/// A Firefox that is signed in at `a.test`.
fn firefox(home: &Path) -> Places {
    let folder = home.join(".mozilla/firefox");
    fs::create_dir_all(&Unlaned, folder.join("p")).unwrap();
    fs::write(&Unlaned, folder.join("profiles.ini"), "[Install1]\nDefault=p\n").unwrap();
    let db = rusqlite::Connection::open(folder.join("p/cookies.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE moz_cookies (host, name, value, path, expiry, isSecure, isHttpOnly);
         INSERT INTO moz_cookies VALUES ('.a.test', 'user', 'secret-value', '/', 4000000000000, 1, 1);",
    )
    .unwrap();
    Places { home: Some(home.to_owned()), ..Places::default() }
}

async fn signing(harness: &Harness, data: &Path) {
    let places = firefox(&data.join("home"));
    let lane = mixdog_rt::testing::tokens().maintenance_io;
    let service = SignIns::open(&data.join("coy"), harness.outgoing.clone(), harness.engine.clone(), places, lane).await;
    assert!(harness.sign_ins.set(service).is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desktop_takes_a_sign_in_over_and_gives_it_back() {
    let harness = Harness::start().await;
    let data = tempfile::tempdir().unwrap();
    signing(&harness, data.path()).await;
    let (mut desktop, _) = Client::desktop(harness.local, &[], json!({})).await;
    assert_eq!(desktop.call(READ, json!({})).await["result"], json!({ "firefox": true, "taken": [] }));
    let taken = desktop.call(TAKE, json!({ "site": "https://a.test/login", "targets": ["agents"] })).await;
    assert_eq!(taken["result"], json!({ "site": "a.test", "cookies": 1, "targets": ["agents"] }), "{taken}");
    assert_eq!((harness.starts(), &harness.line(1).await["shows"]), (1, &json!("agent")));
    let rows = desktop.call(READ, json!({})).await["result"]["taken"].clone();
    assert!(rows[0]["at"].is_i64() && rows[0].get("pending").is_none(), "{rows}");
    assert_eq!((&rows[0]["site"], &rows[0]["targets"]), (&json!("a.test"), &json!(["agents"])));
    assert_eq!(desktop.call(FORGET, json!({ "site": "a.test", "target": "agents" })).await["result"], json!({}));
    assert_eq!(desktop.call(READ, json!({})).await["result"]["taken"], json!([]));

    for (site, code, word) in [("co.kr", "badSite", json!("suffix")), ("b.test", "nothing", Value::Null)] {
        let refused = desktop.call(TAKE, json!({ "site": site, "targets": ["person"] })).await;
        let why = &refused["error"]["data"];
        assert_eq!((&why["domain"], &why["code"]), (&json!("browser/signIns"), &json!(code)), "{refused}");
        assert_eq!(why.get("message").cloned().unwrap_or_default(), word, "{refused}");
        assert!(!refused.to_string().contains("secret"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn neither_a_program_beside_the_desktop_nor_a_window_nor_another_computer_reaches_it() {
    let harness = Harness::start().await;
    let data = tempfile::tempdir().unwrap();
    signing(&harness, data.path()).await;
    let (mut window, _) = Client::desktop(harness.local, &[(WINDOW_HEADER, "w-1")], json!({})).await;
    let (mut remote, _) = Client::desktop(harness.ssh, &[], json!({})).await;
    // `coy` and the bridge of the tools for other agents come in so.
    let mut program = Client::dial(harness.local, TOKEN, &[]).await;
    let info = json!({ "name": "coy", "version": mixdog_rt::app_version(), "kind": "cli" });
    program.call("initialize", json!({ "clientInfo": info, "capabilities": {} })).await;
    for client in [&mut window, &mut remote, &mut program] {
        for (method, params) in
            [(READ, json!({})), (TAKE, json!({ "site": "a.test", "targets": ["agents"] })), (FORGET, json!({ "site": "a.test", "target": "agents" }))]
        {
            let answer = client.call(method, params).await;
            assert!(denied(&answer, method), "{answer}");
        }
    }
    assert_eq!(harness.starts(), 0);
}
