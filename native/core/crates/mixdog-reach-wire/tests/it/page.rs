use mixdog_reach_wire::page;
use mixdog_reach_wire::page::No;

#[test]
fn just_one_line_then_the_page() {
    let mut bytes = b"{\"port\":5173,\"later\":1}\nX".iter().copied();
    let mut line = page::Line::default();
    while !line.push(bytes.next().unwrap()).unwrap() {}
    assert_eq!(line.port().unwrap(), 5173);
    assert_eq!(bytes.next(), Some(b'X'));
    assert_eq!(page::request(5173).unwrap(), "{\"port\":5173}\n");
    assert!(page::request(0).is_none());
    for (answer, text) in [
        (Ok(()), "{\"ok\":true}\n"),
        (Err(No::Nobody), "{\"no\":\"nobody\"}\n"),
        (Err(No::Own), "{\"no\":\"own\"}\n"),
        (Err(No::Failed), "{\"no\":\"failed\"}\n"),
    ] {
        assert_eq!(page::answer(answer), text);
        assert_eq!(read(text).unwrap().answer(), Some(answer));
    }
}

fn read(text: &str) -> Option<page::Line> {
    let mut line = page::Line::default();
    for byte in text.bytes() {
        if line.push(byte)? {
            return Some(line);
        }
    }
    None
}

#[test]
fn the_line_feed_counts_and_only_json_objects_speak_for_a_page() {
    for port in [1, 65535] {
        let text = page::request(port).unwrap();
        assert_eq!(read(&format!("{text:>64}")).unwrap().port(), Some(port));
        assert!(read(&format!("{text:>65}")).is_none());
    }
    for bad in ["no", "[80]", "{}", "{\"port\":0}", "{\"port\":65536}", "{\"ok\":false}", "{\"no\":\"unknown\"}", "{\"ok\":true,\"no\":\"own\"}"] {
        let line = read(&format!("{bad}\n")).unwrap();
        assert!(line.port().is_none() && line.answer().is_none());
    }
}
