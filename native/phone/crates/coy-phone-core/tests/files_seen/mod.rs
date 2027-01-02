use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use coy_phone_core::{SeenFailure::*, SeenFile, SeenKind, SeenPage, SeenPicture, SeenText};

fn file() -> SeenFile {
    SeenFile {
        root: "/w".into(),
        rel: "name.md".into(),
        path: "/w/name.md".into(),
        name: "name.md".into(),
        folder: "/w".into(),
        kind: SeenKind::Markdown,
        size: 50,
        changed: Some(4),
    }
}

#[tokio::test]
async fn the_session_checkout_comes_first_then_another_registered_project() {
    let (_, phone, _, mut core) = online().await;
    for path in [r"file:///c:/WORK/src/my%20notes.md", r"src\my notes.md", r"C:\work\src\my notes.md"] {
        let host = async {
            let call = core.asked("thread/read").await;
            assert_eq!(call["params"]["threadId"], "other");
            core.answer(&call, json!({"thread":summary("other", 1, json!({"projectPath":"C:/main", "cwd":r"C:\work"}))}));
            let call = core.asked("projectFs/stat").await;
            assert_eq!(call["params"], json!({"root":r"C:\work", "rel":"src/my notes.md"}));
            core.answer(&call, json!({"directory":false,"mtimeMs":123.75,"size":50}));
        };
        let (_, found) = tokio::join!(host, phone.find_file("other", path));
        assert_eq!(
            found.unwrap(),
            SeenFile {
                root: r"C:\work".into(),
                rel: "src/my notes.md".into(),
                path: r"C:\work\src\my notes.md".into(),
                name: "my notes.md".into(),
                folder: r"C:\work\src".into(),
                changed: Some(123),
                ..file()
            }
        );
    }
    let host = async {
        let call = core.asked("thread/read").await;
        core.answer(&call, json!({"thread":summary("other", 1, json!({"projectPath":"C:/main", "cwd":r"c:\MAIN\sub"}))}));
        let call = core.asked("projectFs/stat").await;
        assert_eq!(call["params"]["root"], "C:/main", "a folder of the project is no checkout");
        core.answer(&call, json!({"directory":false,"mtimeMs":4,"size":50}));
    };
    assert!(tokio::join!(host, phone.find_file("other", "a.md")).1.is_ok());
    // Git names a file from the root of the repository. A percent sign stands for itself outside an address.
    let host = async {
        let call = core.asked("thread/read").await;
        core.answer(&call, json!({"thread":summary("other", 1, json!({"projectPath":"/repo/app", "cwd":"/repo/app"}))}));
        let call = core.asked("projectFs/stat").await;
        assert_eq!(call["params"]["rel"], "app/100%25.md");
        core.refuse(&call, json!({"reason":"domainError","domain":"workspace","code":"ENOENT"}));
        let call = core.asked("projectFs/stat").await;
        core.answer(&call, json!({"directory":false,"mtimeMs":4,"size":50}));
        call["params"]["rel"].clone()
    };
    let (rel, found) = tokio::join!(host, phone.find_file("other", "app/100%25.md"));
    assert_eq!((rel, found.unwrap().path), (json!("100%25.md"), "/repo/app/100%25.md".into()));
    let host = async {
        let call = core.asked("project/list").await;
        core.answer(&call, json!({"projects":[{"path":"/w", "name":"w"}]}));
        let call = core.asked("projectFs/stat").await;
        assert_eq!(call["params"], json!({"root":"/w", "rel":"name.md"}));
        core.answer(&call, json!({"directory":false,"mtimeMs":4,"size":50}));
    };
    let (_, found) = tokio::join!(host, phone.find_file("a", "/w/name.md"));
    assert_eq!(found, Ok(file()));
    for path in ["/wrong/name.md", "file:///w/%2e%2e/name.md", "/w/sub/../../w/name.md"] {
        let host = async {
            let call = core.asked("project/list").await;
            core.answer(&call, json!({"projects":[{"path":"/w", "name":"w"}]}));
        };
        let (_, found) = tokio::join!(host, phone.find_file("a", path));
        assert_eq!(found, Err(Outside));
    }
    assert_eq!(phone.find_file("a", "relative.rs").await, Err(Outside));
    assert_eq!(phone.find_file("a", "file://remote/name.md").await, Err(Outside));
}

#[tokio::test]
async fn stat_needs_the_host_fields_and_refuses_a_directory_or_an_outside_link() {
    let (_, phone, _, mut core) = online().await;
    for (answer, expected) in [
        (json!({"directory":true,"mtimeMs":4,"size":0}), NotAFile),
        (json!({"isDirectory":false,"mtimeMs":4,"size":0}), Failed),
        (json!({"reason":"permissionDenied","method":"projectFs/stat","origin":"relay"}), Outside),
        (json!({"reason":"methodNotFound","method":"projectFs/stat"}), OldComputer),
    ] {
        let host = async {
            let call = core.asked("project/list").await;
            core.answer(&call, json!({"projects":[{"path":"/w", "name":"w"}]}));
            let call = core.asked("projectFs/stat").await;
            if answer.get("reason").is_some() {
                core.refuse(&call, answer);
            } else {
                core.answer(&call, answer);
            }
        };
        let (_, found) = tokio::join!(host, phone.find_file("a", "/w/name.md"));
        assert_eq!(found, Err(expected));
    }
}

#[tokio::test]
async fn a_text_continues_on_the_same_read_at_a_code_point() {
    let (_, phone, _, mut core) = online().await;
    let file = file();
    let host = async {
        let call = core.asked("projectFs/readText").await;
        assert_eq!(call["params"], json!({"root":"/w","rel":"name.md","authorized":true,"fromChar":0,"maxChars":200000}));
        core.answer(&call, json!({"content":"가🍎","binary":false,"tooLarge":false,"nextChar":2,"readId":"the read"}));
        let call = core.asked("projectFs/readText").await;
        assert_eq!(call["params"], json!({"root":"/w","rel":"name.md","authorized":true,"fromChar":2,"maxChars":200000,"readId":"the read"}));
        core.answer(&call, json!({"content":"end","binary":false,"tooLarge":false}));
    };
    let read = async {
        let first = phone.file_text(&file, 0).await.unwrap();
        assert_eq!(first, SeenText { text: "가🍎".into(), next: Some(2), is_binary: false });
        assert_eq!(phone.file_text(&file, first.next.unwrap()).await.unwrap(), SeenText { text: "end".into(), next: None, is_binary: false });
    };
    tokio::join!(host, read);
    for (answer, expected) in [
        (json!({"content":"","binary":false,"tooLarge":true}), Err(TooLarge)),
        (json!({"content":"","binary":true,"tooLarge":false}), Ok(SeenText { text: String::new(), next: None, is_binary: true })),
        (json!({"text":"wrong field","binary":false,"tooLarge":false}), Err(Failed)),
    ] {
        let host = async {
            let call = core.asked("projectFs/readText").await;
            core.answer(&call, answer);
        };
        let (_, result) = tokio::join!(host, phone.file_text(&file, 0));
        assert_eq!(result, expected);
    }
}

#[tokio::test]
async fn the_screen_size_goes_to_the_computer_and_only_one_version_comes_back() {
    let (_, phone, _, mut core) = online().await;
    let file = file();
    let bytes = b"RIFF....WEBP".to_vec();
    let host = async {
        let call = core.asked("projectFs/previewFile").await;
        assert_eq!(call["params"], json!({"root":"/w","rel":"name.md","fit":{"width":600,"height":400,"drawn":true}}));
        let answer = json!({"size":400000,"version":"a","width":1000,"height":800,"fitted":"image/webp","data":STANDARD.encode(&bytes)});
        core.answer(&call, answer);
    };
    let (_, picture) = tokio::join!(host, phone.file_picture(&file, 600, 400));
    assert_eq!(picture, Ok(SeenPicture { bytes, width: 1000, height: 800 }));
    let mut png = vec![0; (1 << 20) + 1];
    png[..4].copy_from_slice(b"\x89PNG");
    png[19] = 2;
    png[23] = 3;
    for changed in [true, false] {
        let host = async {
            let call = core.asked("projectFs/previewFile").await;
            core.answer(&call, json!({"size":png.len(),"version":"a"}));
            for (offset, length) in [(0, 1 << 20), (1 << 20, 1)] {
                let call = core.asked("projectFs/previewRange").await;
                assert_eq!(call["params"], json!({"root":"/w","rel":"name.md","offset":offset,"length":length}));
                let data = STANDARD.encode(&png[offset..offset + length]);
                let version = if changed && offset > 0 { "b" } else { "a" };
                core.answer(&call, json!({"version":version,"offset":offset,"size":png.len(),"data":data}));
            }
        };
        let (_, picture) = tokio::join!(host, phone.file_picture(&file, 100, 100));
        if changed {
            assert_eq!(picture.unwrap_err(), Failed);
        } else {
            let picture = picture.unwrap();
            assert_eq!((picture.width, picture.height), (2, 3));
            assert!(picture.bytes == png);
        }
    }
}

#[tokio::test]
async fn a_page_is_one_based_on_the_wire_and_a_password_is_for_one_request_only() {
    let (_, phone, _, mut core) = online().await;
    let file = file();
    let host = async {
        let call = core.asked("document/previewPages").await;
        let options = json!({"pages":[2],"maxWidth":2400,"password":"test"});
        assert_eq!(call["params"], json!({"root":"/w","rel":"name.md","options":options}));
        let page = json!({"page":2,"width":1800,"height":1300,"base64":"YWJj"});
        core.answer(&call, json!({"pageCount":3,"mtimeMs":1.25,"size":42,"pages":[page]}));
    };
    let (_, page) = tokio::join!(host, phone.file_page(&file, 1, 2400, Some("test")));
    assert_eq!(page, Ok(SeenPage { count: 3, width: 1800, height: 1300, bytes: b"abc".to_vec(), revision: "1.25:42".into() }));
    let host = async {
        let call = core.asked("document/previewPages").await;
        assert_eq!(call["params"]["options"], json!({"pages":[1],"maxWidth":800}));
        let page = json!({"page":1,"width":800,"height":400,"data":"YWJj"});
        core.answer(&call, json!({"pageCount":3,"mtimeMs":1,"size":42,"pages":[page]}));
    };
    let (_, page) = tokio::join!(host, phone.file_page(&file, 0, 800, None));
    assert_eq!(page, Err(Failed));
}

#[tokio::test]
async fn the_refusals_of_the_workspace_and_the_document_worker() {
    let (_, phone, _, mut core) = online().await;
    let file = file();
    for (code, expected) in [
        ("ENOENT", Gone),
        ("ENOTDIR", Gone),
        ("EISDIR", NotAFile),
        ("PROJECT_UNAVAILABLE", Outside),
        ("EACCES", Denied),
        ("EPERM", Denied),
        ("tooLarge", TooLarge),
        ("other", Failed),
    ] {
        let host = async {
            let call = core.asked("projectFs/readText").await;
            core.refuse(&call, json!({"reason":"domainError","domain":"workspace","code":code}));
        };
        let (_, result) = tokio::join!(host, phone.file_text(&file, 0));
        assert_eq!(result, Err(expected), "{code}");
    }
    for (message, expected) in [
        ("The preview target is not a file.", NotAFile),
        ("Path resolves outside the project.", Outside),
        ("This file is too large to preview remotely.", TooLarge),
    ] {
        let host = async {
            let call = core.asked("document/previewPages").await;
            core.refuse(&call, json!({"reason":"domainError","domain":"workspace","message":message}));
        };
        let (_, result) = tokio::join!(host, phone.file_page(&file, 0, 800, None));
        assert_eq!(result, Err(expected));
    }
    for (code, message, expected) in [
        ("OFFICE_PREVIEW_UNAVAILABLE", "", NoOffice),
        ("OFFICE_PREVIEW_PASSWORD_PROTECTED", "", Password { wrong: false }),
        ("OFFICE_PREVIEW_WRONG_PASSWORD", "", Password { wrong: true }),
        ("OFFICE_PREVIEW_PASSWORD_UNSUPPORTED", "", Locked),
        ("OFFICE_PREVIEW_PASSWORD_NEEDS_OFFICE", "", Locked),
        ("OFFICE_PREVIEW_PASSWORD_CORRUPT", "", Damaged(String::new())),
        ("FAILED", "No password given", Locked),
        ("FAILED", "no page here", Damaged("no page here".into())),
        ("FAILED", "test password", Damaged(String::new())),
        ("NOT_A_FILE", "", NotAFile),
        ("PATH_OUTSIDE_PROJECT", "", Outside),
    ] {
        let host = async {
            let call = core.asked("document/previewPages").await;
            core.refuse(&call, json!({"reason":"domainError","domain":"document","code":code,"message":message}));
        };
        let password = (message == "test password").then_some(message);
        let (_, result) = tokio::join!(host, phone.file_page(&file, 0, 800, password));
        assert_eq!(result, Err(expected), "{code}");
    }
    let host = async {
        let call = core.asked("projectFs/previewFile").await;
        core.conn.server_send(&json!({"id":call["id"],"error":{"code":-32601,"message":"unknown method"}}));
    };
    let (_, result) = tokio::join!(host, phone.file_picture(&file, 100, 100));
    assert_eq!(result, Err(OldComputer));
    let host = async {
        core.asked("document/previewPages").await;
        core.conn.server_close(1006, "lost");
    };
    let (_, result) = tokio::join!(host, phone.file_page(&file, 0, 800, None));
    assert_eq!(result, Err(Away));
}
