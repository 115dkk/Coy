use super::*;
use coy_phone_core::{FolderFailure, FolderInside, FolderPlace, FolderPlaceKind, FolderShown};

#[tokio::test]
async fn a_missing_call_and_a_refused_folder_are_different() {
    use FolderFailure::*;
    let (_, phone, mut app, mut core) = online().await;
    let before = phone.sessions();
    let old = async {
        let call = core.asked("projectFs/places").await;
        core.conn.server_send(&json!({"id":call["id"], "error":{"code":-32601, "message":"unknown method"}}));
    };
    let (_, answer) = tokio::join!(old, phone.folder_places());
    assert_eq!(answer, Err(OldComputer));
    for (data, expected) in [
        (json!({"reason":"methodNotFound", "method":"projectFs/look"}), OldComputer),
        (json!({"reason":"domainError", "domain":"workspace", "code":"pathMissing"}), Gone),
        (json!({"reason":"domainError", "domain":"workspace", "code":"notADirectory"}), Gone),
        (json!({"reason":"permissionDenied", "origin":"relay", "method":"projectFs/look"}), Denied),
        (json!({"reason":"domainError", "domain":"workspace", "code":"other"}), Failed),
    ] {
        let refuse = async {
            let call = core.asked("projectFs/look").await;
            core.refuse(&call, data);
        };
        let (_, answer) = tokio::join!(refuse, phone.look_into(Some("/work")));
        assert_eq!(answer, Err(expected));
    }
    for (code, expected) in [("alreadyExists", Taken), ("invalidName", BadName), ("notWritable", Unwritable), ("pathMissing", Gone)] {
        let refuse = async {
            let call = core.asked("projectFs/makeFolder").await;
            core.refuse(&call, json!({"reason":"domainError", "domain":"workspace", "code":code}));
        };
        let (_, answer) = tokio::join!(refuse, phone.make_folder("/work", "new"));
        assert_eq!(answer, Err(expected));
    }
    let gone = async {
        let call = core.asked("project/create").await;
        core.refuse(&call, json!({"reason":"domainError", "domain":"workspace", "code":"pathMissing"}));
    };
    let (_, answer) = tokio::join!(gone, phone.choose_folder("/work"));
    assert_eq!(answer, Err(Gone));
    assert_eq!(phone.sessions(), before);
    core.tell("app", 1, "thread/started", json!({"thread":summary("new", 2, json!({}))}));
    app.until("the next session", |app| app.sessions == ["new", "a"]).await;
}

#[tokio::test]
async fn looking_from_home_to_the_drive_root_keeps_the_computers_paths() {
    let (_, phone, _, mut core) = online().await;
    let before = phone.sessions();
    let home = async {
        let call = core.asked("projectFs/look").await;
        assert_eq!(call["params"], json!({}));
        core.answer(
            &call,
            json!({"path":r"D:\work", "name":"work", "parent":r"D:\", "folders":[
                {"name":"coy", "path":r"D:\work\coy", "git":true},
                {"name":"notes", "path":r"D:\work\notes", "git":false}
            ], "truncated":true}),
        );
    };
    let (_, answer) = tokio::join!(home, phone.look_into(None));
    let shown = answer.unwrap();
    assert_eq!(
        shown,
        FolderShown {
            path: r"D:\work".into(),
            name: "work".into(),
            parent: Some(r"D:\".into()),
            folders: vec![
                FolderInside { name: "coy".into(), path: r"D:\work\coy".into(), is_repository: true },
                FolderInside { name: "notes".into(), path: r"D:\work\notes".into(), is_repository: false },
            ],
            has_more: true,
        }
    );
    let root = async {
        let call = core.asked("projectFs/look").await;
        assert_eq!(call["params"], json!({"path":r"D:\"}));
        core.answer(&call, json!({"path":r"D:\", "name":"Work", "parent":null, "folders":[], "truncated":false}));
    };
    let (_, answer) = tokio::join!(root, phone.look_into(shown.parent.as_deref()));
    assert_eq!(answer.unwrap(), FolderShown { path: r"D:\".into(), name: "Work".into(), parent: None, folders: vec![], has_more: false });
    assert_eq!(phone.sessions(), before);
}

#[tokio::test]
async fn an_unfamiliar_place_does_not_hide_the_folders_and_drives() {
    use FolderPlaceKind::*;
    let (_, phone, _, mut core) = online().await;
    let before = phone.sessions();
    let places = async {
        let call = core.asked("projectFs/places").await;
        assert_eq!(call["params"], json!({}));
        core.answer(
            &call,
            json!({"places":[
                {"kind":"home", "path":r"C:\Users\me", "name":"me"},
                {"kind":"desktop", "path":"/desk", "name":"Desktop"},
                {"kind":"future", "path":"/skip", "name":"Skip"},
                {"kind":"documents", "path":"/docs", "name":"Documents"},
                {"kind":"downloads", "path":"/down", "name":"Downloads"},
                {"kind":"drive", "path":r"D:\", "name":"Work"}
            ]}),
        );
    };
    let (_, answer) = tokio::join!(places, phone.folder_places());
    let place = |kind, path: &str, name: &str| FolderPlace { kind, path: path.into(), name: name.into() };
    assert_eq!(
        answer.unwrap(),
        [
            place(Home, r"C:\Users\me", "me"),
            place(Desktop, "/desk", "Desktop"),
            place(Documents, "/docs", "Documents"),
            place(Downloads, "/down", "Downloads"),
            place(Drive, r"D:\", "Work"),
        ]
    );
    assert_eq!(phone.sessions(), before);
}

#[tokio::test]
async fn a_new_folder_is_looked_into_at_once() {
    let (_, phone, _, mut core) = online().await;
    let make = async {
        let call = core.asked("projectFs/makeFolder").await;
        assert_eq!((&call["params"]["parent"], &call["params"]["name"]), (&json!(r"D:\work"), &json!("new")));
        assert!(call["params"]["opId"].is_string());
        core.answer(&call, json!({"path":r"D:\work\new", "name":"new", "parent":r"D:\work", "folders":[], "truncated":false}));
    };
    let (_, answer) = tokio::join!(make, phone.make_folder(r"D:\work", "new"));
    let made = answer.unwrap();
    assert_eq!((made.path.as_str(), made.folders.len()), (r"D:\work\new", 0));
}

#[tokio::test]
async fn a_lost_registration_checks_its_receipt_instead_of_registering_again() {
    for state in ["notApplied", "expired"] {
        let (net, phone, _, mut core) = online().await;
        let choosing = tokio::spawn({
            let phone = phone.clone();
            async move { phone.choose_folder("/work").await }
        });
        let call = core.asked("project/create").await;
        let id = &call["params"]["opId"];
        core.conn.server_close(1006, "gone");
        let mut next = Core::greet(&net).await;
        let status = next.asked("op/status").await;
        assert_eq!(status["params"]["opIds"], json!([id]));
        assert_eq!(status["params"]["fence"], true);
        next.answer(&status, json!({"ops":[{"opId":id, "state":state}]}));
        assert_eq!(next.serve(choosing).await.unwrap(), Err(FolderFailure::Away));
    }
}

#[tokio::test(start_paused = true)]
async fn a_silent_computer_does_not_keep_the_picker_waiting() {
    let (_, phone, _, mut core) = online().await;
    let start = tokio::time::Instant::now();
    let (_, answer) = tokio::join!(core.asked("projectFs/places"), phone.folder_places());
    assert_eq!(answer, Err(FolderFailure::Failed));
    assert_eq!(start.elapsed(), Duration::from_secs(20));
    let (_, answer) = tokio::join!(core.asked("projectFs/look"), phone.look_into(None));
    assert_eq!(answer, Err(FolderFailure::Failed));
    assert_eq!(start.elapsed(), Duration::from_secs(40));
}

#[tokio::test]
async fn a_read_needs_a_connection_and_ends_when_it_is_lost() {
    let (_net, offline, _) = phone();
    assert_eq!(soon("no connection", offline.folder_places()).await, Err(FolderFailure::Away));
    let (_, phone, _, mut core) = online().await;
    let lose = async {
        core.asked("projectFs/look").await;
        core.conn.server_close(1006, "gone");
    };
    let (_, answer) = tokio::join!(lose, soon("lost read", phone.look_into(None)));
    assert_eq!(answer, Err(FolderFailure::Away));
}

#[tokio::test]
async fn choosing_the_same_folder_twice_keeps_the_project_the_computer_names() {
    let (_, phone, _, mut core) = online().await;
    let before = phone.sessions();
    let mut last = None;
    for _ in 0..2 {
        let register = async {
            let call = core.asked("project/create").await;
            let id = uuid::Uuid::parse_str(call["params"]["opId"].as_str().unwrap()).unwrap();
            assert_ne!(last.replace(id), Some(id));
            assert_eq!(call["params"], json!({"opId":id.to_string(), "path":"/link"}));
            core.answer(&call, json!({"project":{"path":"/work/coy", "name":"My project", "hidden":false}}));
        };
        let (_, project) = tokio::join!(register, phone.choose_folder("/link"));
        let project = project.unwrap();
        assert_eq!((project.path.as_str(), project.name.as_str()), ("/work/coy", "My project"));
        assert_eq!(phone.sessions(), before);
    }
}
