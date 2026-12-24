#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use coy_page_link::{End, Facts, Heard, Incoming, LONGEST_LINE, PageClient, PageServer, SendError, ToDesktop, ToEngine};
use futures::StreamExt;
use futures::executor::block_on;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(5);

fn server() -> (PageServer, Receiver<Heard>) {
    let (tell, heard) = mpsc::channel();
    (PageServer::start(move |what| drop(tell.send(what))).unwrap(), heard)
}

fn linked() -> (PageServer, Receiver<Heard>, PageClient, Incoming) {
    let (server, heard) = server();
    let (client, incoming) = PageClient::connect(&server.address().to_string(), server.token());
    assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Attached)));
    (server, heard, client, incoming)
}

fn said(heard: &Receiver<Heard>) -> ToEngine {
    match heard.recv_timeout(SOON) {
        Ok(Heard::Said(message)) => message,
        other => panic!("{other:?}"),
    }
}

/// An engine without a `PageServer`: the client's side of the connection as it is on the wire.
fn by_hand() -> (PageClient, Incoming, TcpStream, impl FnMut() -> String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (client, incoming) = PageClient::connect(&listener.local_addr().unwrap().to_string(), "secret");
    let (stream, _) = listener.accept().unwrap();
    stream.set_read_timeout(Some(SOON)).unwrap();
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
    (client, incoming, stream, move || lines.next().unwrap().unwrap())
}

#[test]
fn both_ends_say_what_they_mean() {
    let (server, heard, client, mut incoming) = linked();
    client.send(&ToEngine::Navigate { url: "http://localhost:3000/한글".into() }).unwrap();
    client.input_waits(1).unwrap();
    client.input_waits(2).unwrap();
    assert_eq!(said(&heard), ToEngine::Navigate { url: "http://localhost:3000/한글".into() });
    while said(&heard) != (ToEngine::Input { sent: 3 }) {}
    let facts = ToDesktop::Facts(Facts { url: "http://localhost:3000/".into(), title: "제목\n둘".into(), ..Facts::default() });
    server.send(&facts).unwrap();
    assert_eq!(block_on(incoming.next()), Some(facts));
    assert_eq!(incoming.end(), None);
}

#[test]
fn what_is_said_before_the_connection_stands_comes_after_the_token() {
    let (client, _incoming, _stream, mut line) = by_hand();
    client.send(&ToEngine::Back).unwrap();
    assert_eq!(line(), r#"{"type":"hello","token":"secret"}"#);
    assert_eq!(line(), r#"{"type":"back"}"#);
}

#[test]
fn a_wrong_token_an_address_elsewhere_and_a_closed_port_end_the_stream() {
    let (server, heard) = server();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let address = server.address().to_string();
    for (address, token) in [(address.as_str(), "wrong"), ("192.0.2.1:80", "x"), ("localhost:80", "x"), ("", "x"), (&port, "x")] {
        let start = Instant::now();
        let (client, mut incoming) = PageClient::connect(address, token);
        assert!(start.elapsed() < Duration::from_secs(1), "the caller waited");
        assert_eq!(block_on(incoming.next()), None, "{address}");
        assert_eq!(incoming.end(), Some(&End::NotLet), "{address}");
        assert_eq!(client.send(&ToEngine::Back), Err(SendError::Ended));
    }
    assert!(heard.try_recv().is_err());
}

#[test]
fn a_message_of_a_later_version_is_skipped_and_nonsense_ends_the_link() {
    let (_client, mut incoming, mut stream, _line) = by_hand();
    stream.write_all(b"{\"type\":\"hologram\",\"depth\":3}\n{\"type\":\"caretGone\",\"why\":\"later\"}\n").unwrap();
    assert_eq!(block_on(incoming.next()), Some(ToDesktop::CaretGone));
    stream.write_all(b"nonsense\n{\"type\":\"caretGone\"}\n").unwrap();
    assert_eq!(block_on(incoming.next()), None);
    assert_eq!(incoming.end(), Some(&End::NoMessage));

    let (server, heard) = server();
    let mut desktop = TcpStream::connect(server.address()).unwrap();
    writeln!(desktop, "{{\"type\":\"hello\",\"token\":\"{}\"}}", server.token()).unwrap();
    writeln!(desktop, "{{\"type\":\"hologram\"}}\n{{\"type\":\"back\"}}\n{{\"type\":\"navigate\"}}\n{{\"type\":\"back\"}}").unwrap();
    assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Attached)));
    assert_eq!(said(&heard), ToEngine::Back);
    assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Ended(End::NoMessage))));
    assert!(matches!(heard.recv_timeout(SOON), Err(RecvTimeoutError::Disconnected)));
}

#[test]
fn a_line_may_have_a_megabyte_and_no_more() {
    let (_server, heard, client, _incoming) = linked();
    let frame = serde_json::to_vec(&ToEngine::Paste { text: String::new() }).unwrap().len();
    let longest = ToEngine::Paste { text: "x".repeat(LONGEST_LINE - frame) };
    client.send(&longest).unwrap();
    assert_eq!(said(&heard), longest);
    assert_eq!(client.send(&ToEngine::Paste { text: "x".repeat(LONGEST_LINE - frame + 1) }), Err(SendError::TooLong));
    client.send(&ToEngine::Back).unwrap();
    assert_eq!(said(&heard), ToEngine::Back);

    // One that does not come from this crate.
    let (_client, mut incoming, stream, _line) = by_hand();
    std::thread::spawn(move || {
        let part = [b'x'; 4096];
        while (&stream).write_all(&part).is_ok() {}
    });
    assert_eq!(block_on(incoming.next()), None);
    assert_eq!(incoming.end(), Some(&End::NoMessage));
}

#[test]
fn dropping_the_client_says_the_last_word_and_ends_every_thread() {
    let (server, heard, client, mut incoming) = linked();
    client.send(&ToEngine::Close).unwrap();
    drop(client);
    assert_eq!(said(&heard), ToEngine::Close);
    assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Ended(End::Closed))));
    assert!(matches!(heard.recv_timeout(SOON), Err(RecvTimeoutError::Disconnected)));
    // The stream ends when the reading thread lets go of its other half.
    assert_eq!(block_on(incoming.next()), None);
    assert_eq!(server.send(&ToDesktop::CaretGone), Err(SendError::Ended));
}

#[test]
fn a_window_that_does_not_read_makes_the_engine_wait_and_loses_nothing() {
    let (server, _heard, _client, mut incoming) = linked();
    let count = 2000;
    for id in 0..count {
        server.send(&ToDesktop::DialogGone { id }).unwrap();
    }
    drop(server);
    for id in 0..count {
        assert_eq!(block_on(incoming.next()), Some(ToDesktop::DialogGone { id }));
    }
    assert_eq!(block_on(incoming.next()), None);
    assert_eq!(incoming.end(), Some(&End::Closed));
}
