//! The messages: a line of JSON each, told apart by `type`.
use serde::{Deserialize, Serialize};

/// What the desktop says to the engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ToEngine {
    /// The first line of a connection, which [`crate::PageClient`] writes by itself.
    Hello {
        token: String,
    },
    /// Go there. What this engine does not show comes back as [`ToDesktop::Elsewhere`].
    Navigate {
        url: String,
    },
    Back,
    Forward,
    Reload,
    Stop,
    /// Whether anybody can see the page: a hidden one is not painted, and its frame channel does not beat. It is visible once a desktop has
    /// come.
    Visible {
        on: bool,
    },
    /// Whether the keyboard is the page's.
    Focus {
        on: bool,
    },
    /// The clipboard's text, put in where the caret is. The engine never reads the clipboard: send this in place of the key that pastes.
    Paste {
        text: String,
    },
    /// To [`ToDesktop::Dialog`]. `text` is what stands in the field of a prompt.
    Answer {
        id: u64,
        accept: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// To [`ToDesktop::Choice`]: all options that are chosen from now on, by their place among the options that were told. A heading has no
    /// place.
    Choose {
        id: u64,
        options: Vec<u32>,
    },
    /// To [`ToDesktop::Files`]: what the person has picked, by whole paths.
    Picked {
        id: u64,
        paths: Vec<String>,
    },
    /// To [`ToDesktop::Menu`]: what is to be done with the text there. A paste is none of these: leave the menu and send [`ToEngine::Paste`].
    Edit {
        id: u64,
        edit: Edit,
    },
    /// To a choice, files or a menu: the person has left it, and the page stays as it is.
    Leave {
        id: u64,
    },
    /// The page is to show this place in its left upper corner, as [`Extent`] counts it. It is answered with an [`Extent`], whether the page has
    /// moved or not. Of several that come faster than the page moves the last one counts.
    ScrollTo {
        x: f32,
        y: f32,
    },
    /// The page lays itself out anew at this size, in percent. It keeps the size wherever it goes, until it is told another.
    Zoom {
        percent: u16,
    },
    /// The frame channel holds input. The channel itself wakes nobody, so this is what an engine at rest hears
    /// ([`crate::PageClient::input_waits`]). `sent` is how many events the desktop has put in since it came. The engine takes that many and no
    /// more, so that a key pressed after a paste does not overtake it.
    Input {
        sent: u64,
    },
    /// The tab is gone, and so is the page. Without this it waits a few seconds for the desktop to come back.
    Close,
    /// One of a later version. A link skips it, so it never arrives.
    #[serde(other)]
    Unknown,
}

/// What the engine says to the desktop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ToDesktop {
    /// The first message. `frames` is the name to open the frame channel by, and no frame is larger than the two sizes, in device pixels.
    Ready { page_id: String, frames: String, max_width: u32, max_height: u32 },
    /// All of them, each time one has changed.
    Facts(Facts),
    /// The pointer's shape by its CSS name (`default`, `pointer`, `ew-resize`); `none` is no pointer.
    Cursor { kind: String },
    /// Where the page takes text, in logical pixels of the page: the input method's window goes beside it.
    Caret { x: f32, y: f32, width: f32, height: f32 },
    /// The page no longer takes text.
    CaretGone,
    /// How large the page is and what of it is seen, each time that one of the two has changed.
    Extent(Extent),
    /// The page wants an address in a tab of its own. Either engine may be the one that shows it.
    Open { url: String },
    /// The page was to go to an address that its engine does not show, or wants a tab for one that no engine shows, and did not get there: always
    /// `http` or `https`.
    Elsewhere { url: String },
    /// The page copied or cut this. The engine never writes the clipboard.
    Copied { text: String },
    /// A script waits for a person. The page wrote the message, so it is not to look like the desktop's own.
    Dialog(Dialog),
    /// Nobody waits for the answer any more: to a dialog, a choice, files or a menu.
    DialogGone { id: u64 },
    /// The person has pressed a `<select>`, and chooses in a list that the desktop shows. Each of these three is answered once: with what the
    /// person did, or with [`ToEngine::Leave`].
    Choice(Choice),
    /// The page wants files of the person, which the system's own dialog picks.
    Files(Files),
    /// The person has pressed the right button in a place where the page has no menu of its own.
    Menu(Menu),
    /// The page has died or cannot be painted. It takes the next address, or a reload.
    Failed { url: String, why: String },
    /// One of a later version. A link skips it, so it never arrives.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// Whether there is a page to go back to, and one to go forward to.
    pub back: bool,
    pub forward: bool,
    /// A PNG as a `data:` address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// There is no page at the address. What the engine paints then is its own words, for nobody but itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<Missing>,
}

/// A page that could not be loaded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Missing {
    /// Who was asked last, as an address without a path. After a redirect that is not who was asked first.
    pub at: String,
    pub why: Why,
}

/// Why a page could not be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// The name leads nowhere, or nobody could be asked for it.
    Name,
    /// There is a computer, and no program listens on it.
    Refused,
    /// Nobody has answered in time.
    Silent,
    /// No network leads there.
    NoWay,
    /// It is an address of this computer or of the house, where no page of the web goes.
    Home,
    /// The proxy that the person has set is not there, or did not get through.
    Proxy,
    /// The certificate was good once.
    Expired,
    /// The certificate is not good yet.
    NotYetValid,
    /// The certificate is that of another address.
    OtherName,
    /// Nobody who is trusted has given the certificate.
    UnknownIssuer,
    /// Something else is wrong with the certificate.
    Certificate,
    /// The connection could not be encrypted.
    Unencrypted,
    /// The other side hung up before it had answered.
    Broken,
    /// Each address led to another one, without an end.
    Redirects,
    /// Anything else, and one of a later version.
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dialog {
    pub id: u64,
    pub kind: DialogKind,
    pub message: String,
    /// What stands in the field of a prompt at first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
}

/// How large a page is and what of it is seen. All lengths are in the page's own pixels, and of those a page at 200 % has half as many in the same
/// room. A page that cannot be scrolled, because its content fits or because it does not let itself be, is as large as what is seen of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extent {
    /// The left upper corner of what is seen, from the left upper corner of the page on. A page that is read from right to left begins at its right
    /// end, and is counted from the left all the same.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// What is seen of it.
    pub view_width: f32,
    pub view_height: f32,
    /// The size at which all this holds, in percent. The page may have been told another one since.
    pub percent: u16,
}

/// The places are in logical pixels of the page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: u64,
    /// The field that was pressed.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Any number of options may be chosen, not one.
    #[serde(default, skip_serializing_if = "is_not")]
    pub multiple: bool,
    pub rows: Vec<Row>,
}

/// A line of a choice: an option, or the heading of those that are `within` its group. There may be thousands, so only what is so is said.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub label: String,
    #[serde(default, skip_serializing_if = "is_not")]
    pub heading: bool,
    #[serde(default, skip_serializing_if = "is_not")]
    pub within: bool,
    #[serde(default, skip_serializing_if = "is_not")]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "is_not")]
    pub chosen: bool,
}

fn is_not(so: &bool) -> bool {
    !so
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Files {
    pub id: u64,
    #[serde(default, skip_serializing_if = "is_not")]
    pub multiple: bool,
    /// A folder is wanted, with all that is in it.
    #[serde(default, skip_serializing_if = "is_not")]
    pub folder: bool,
    /// How the names of files end that the page has a use for (`png`). It is a wish: without one, and also with one, every file will do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
}

/// What lies under the pointer. Going back, forward and loading anew are the desktop's own to offer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Menu {
    pub id: u64,
    /// Where it was pressed, in logical pixels of the page.
    pub x: f32,
    pub y: f32,
    /// Where the link there leads, and where the picture there is from. The page wrote both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Text can be written there.
    #[serde(default, skip_serializing_if = "is_not")]
    pub writes: bool,
    /// Which edits would do something.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edit {
    Cut,
    Copy,
    SelectAll,
    /// One of a later version.
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_words_on_the_wire_are_the_ones_agreed_on() {
        for (message, expected) in [
            (ToEngine::Hello { token: "t".into() }, json!({"type": "hello", "token": "t"})),
            (ToEngine::Navigate { url: "u".into() }, json!({"type": "navigate", "url": "u"})),
            (ToEngine::Back, json!({"type": "back"})),
            (ToEngine::Visible { on: true }, json!({"type": "visible", "on": true})),
            (ToEngine::Paste { text: "한".into() }, json!({"type": "paste", "text": "한"})),
            (ToEngine::Answer { id: 3, accept: false, text: None }, json!({"type": "answer", "id": 3, "accept": false})),
            (ToEngine::Answer { id: 3, accept: true, text: Some("x".into()) }, json!({"type": "answer", "id": 3, "accept": true, "text": "x"})),
            (ToEngine::Choose { id: 4, options: vec![0, 7] }, json!({"type": "choose", "id": 4, "options": [0, 7]})),
            (ToEngine::Picked { id: 5, paths: vec!["/a".into()] }, json!({"type": "picked", "id": 5, "paths": ["/a"]})),
            (ToEngine::Edit { id: 6, edit: Edit::SelectAll }, json!({"type": "edit", "id": 6, "edit": "selectAll"})),
            (ToEngine::Leave { id: 6 }, json!({"type": "leave", "id": 6})),
            (ToEngine::ScrollTo { x: 0., y: 1200.5 }, json!({"type": "scrollTo", "x": 0.0, "y": 1200.5})),
            (ToEngine::Zoom { percent: 67 }, json!({"type": "zoom", "percent": 67})),
            (ToEngine::Input { sent: 7 }, json!({"type": "input", "sent": 7})),
        ] {
            assert_eq!(serde_json::to_value(&message).unwrap(), expected);
            assert_eq!(serde_json::from_value::<ToEngine>(expected).unwrap(), message);
        }
        let facts = Facts { url: "http://localhost/".into(), title: "T".into(), loading: true, back: true, ..Facts::default() };
        let missing =
            Facts { url: "https://a.example/".into(), missing: Some(Missing { at: "https://b.example".into(), why: Why::NotYetValid }), ..Facts::default() };
        for (message, expected) in [
            (
                ToDesktop::Ready { page_id: "p".into(), frames: "f".into(), max_width: 1, max_height: 2 },
                json!({"type": "ready", "pageId": "p", "frames": "f", "maxWidth": 1, "maxHeight": 2}),
            ),
            (ToDesktop::Facts(facts), json!({"type": "facts", "url": "http://localhost/", "title": "T", "loading": true, "back": true, "forward": false})),
            (
                ToDesktop::Facts(missing),
                json!({"type": "facts", "url": "https://a.example/", "title": "", "loading": false, "back": false, "forward": false,
                    "missing": {"at": "https://b.example", "why": "notYetValid"}}),
            ),
            (ToDesktop::Caret { x: 1., y: 2., width: 3., height: 4.5 }, json!({"type": "caret", "x": 1.0, "y": 2.0, "width": 3.0, "height": 4.5})),
            (ToDesktop::CaretGone, json!({"type": "caretGone"})),
            (
                ToDesktop::Extent(Extent { x: 5., y: 0., width: 1280., height: 4000., view_width: 640., view_height: 800.5, percent: 110 }),
                json!({"type": "extent", "x": 5.0, "y": 0.0, "width": 1280.0, "height": 4000.0, "viewWidth": 640.0, "viewHeight": 800.5, "percent": 110}),
            ),
            (
                ToDesktop::Dialog(Dialog { id: 1, kind: DialogKind::Prompt, message: "m".into(), value: Some("v".into()) }),
                json!({"type": "dialog", "id": 1, "kind": "prompt", "message": "m", "value": "v"}),
            ),
            (
                ToDesktop::Choice(Choice {
                    id: 4,
                    x: 1.,
                    y: 2.,
                    width: 3.,
                    height: 4.,
                    multiple: true,
                    rows: vec![
                        Row { label: "g".into(), heading: true, ..Row::default() },
                        Row { label: "a".into(), within: true, chosen: true, ..Row::default() },
                        Row { label: "b".into(), disabled: true, ..Row::default() },
                    ],
                }),
                json!({"type": "choice", "id": 4, "x": 1.0, "y": 2.0, "width": 3.0, "height": 4.0, "multiple": true, "rows": [
                    {"label": "g", "heading": true}, {"label": "a", "within": true, "chosen": true}, {"label": "b", "disabled": true},
                ]}),
            ),
            (
                ToDesktop::Files(Files { id: 5, multiple: true, folder: false, kinds: vec!["png".into()] }),
                json!({"type": "files", "id": 5, "multiple": true, "kinds": ["png"]}),
            ),
            (
                ToDesktop::Menu(Menu { id: 6, x: 1., y: 2., link: Some("l".into()), picture: None, writes: true, edits: vec![Edit::Copy, Edit::SelectAll] }),
                json!({"type": "menu", "id": 6, "x": 1.0, "y": 2.0, "link": "l", "writes": true, "edits": ["copy", "selectAll"]}),
            ),
            (ToDesktop::DialogGone { id: 6 }, json!({"type": "dialogGone", "id": 6})),
            (ToDesktop::Failed { url: "u".into(), why: "w".into() }, json!({"type": "failed", "url": "u", "why": "w"})),
        ] {
            assert_eq!(serde_json::to_value(&message).unwrap(), expected);
            assert_eq!(serde_json::from_value::<ToDesktop>(expected).unwrap(), message);
        }
    }

    #[test]
    fn a_word_of_a_later_version_is_unknown_and_a_known_one_said_wrongly_is_none() {
        let later = json!({"type": "teleport", "to": {"x": [1, 2]}});
        assert_eq!(serde_json::from_value::<ToEngine>(later.clone()).unwrap(), ToEngine::Unknown);
        assert_eq!(serde_json::from_value::<ToDesktop>(later).unwrap(), ToDesktop::Unknown);
        let menu = json!({"type": "menu", "id": 1, "x": 0, "y": 0, "edits": ["translate", "copy"]});
        assert_eq!(
            serde_json::from_value::<ToDesktop>(menu).unwrap(),
            ToDesktop::Menu(Menu { id: 1, edits: vec![Edit::Unknown, Edit::Copy], ..Menu::default() })
        );
        assert_eq!(serde_json::from_value::<Missing>(json!({"at": "https://a.example", "why": "bored"})).unwrap().why, Why::Other);
        // A later version may also say more with a word that is known.
        assert_eq!(serde_json::from_value::<ToEngine>(json!({"type": "back", "steps": 2})).unwrap(), ToEngine::Back);
        for wrong in [json!({"type": "navigate"}), json!({"type": "visible", "on": 1}), json!({"kind": "back"}), json!([]), json!("back"), json!({"type": 7})] {
            assert!(serde_json::from_value::<ToEngine>(wrong.clone()).is_err(), "{wrong}");
        }
    }
}
