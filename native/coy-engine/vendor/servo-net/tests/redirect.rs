/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release.

//! `cargo test -p servo-net`, in the folder above `vendor`.

mod scaffold;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use content_security_policy::Destination;
use crossbeam_channel::unbounded;
use embedder_traits::{WebResourceResponse, WebResourceResponseMsg};
use http::StatusCode;
use net::async_runtime::init_async_runtime;
use net::embedder::NetToEmbedderMsg;
use net_traits::request::RequestMode;

/// Sends whoever asks for `/from...` on to the same address with `/to` in it, and says what it was asked for.
fn serves() -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let (tell, asked) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut said = [0; 4096];
            let length = stream.read(&mut said).unwrap_or(0);
            let said = String::from_utf8_lossy(&said[..length]).into_owned();
            let path = said.split(' ').nth(1).unwrap_or_default().to_owned();
            let head = match path.strip_prefix("/from") {
                Some(rest) => format!("302 Found\r\nLocation: /to{rest}"),
                None => "200 OK".into(),
            };
            let _ = write!(stream, "HTTP/1.1 {head}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
            let _ = tell.send(path);
        }
    });
    (origin, asked)
}

#[test]
fn a_redirect_is_told_by_where_it_leads_and_can_be_refused_before_anybody_is_asked() {
    let _runtime = init_async_runtime();
    let (embedder, messages) = unbounded();
    let (tell, told) = channel();
    // The program that embeds Servo: it answers for the server of whatever has `refused` in its address, as Coy's engine does.
    std::thread::spawn(move || {
        while let Ok(message) = messages.recv() {
            let NetToEmbedderMsg::WebResourceRequested(_, request, answer) = message else {
                continue;
            };
            if request.url.path().contains("refused") && request.is_redirect {
                let empty = WebResourceResponse::new(request.url.clone().into_url())
                    .status_code(StatusCode::NO_CONTENT);
                let _ = answer.send(WebResourceResponseMsg::Start(empty));
                let _ = answer.send(WebResourceResponseMsg::FinishLoad);
            } else {
                let _ = answer.send(WebResourceResponseMsg::DoNotIntercept);
            }
            let path = request.url.path().to_owned();
            tell.send((path, request.is_for_main_frame, request.is_redirect))
                .unwrap();
        }
    });
    let context = scaffold::context(embedder);
    let (origin, asked) = serves();
    let loads = |path: &str| {
        let request = scaffold::request(&format!("{origin}{path}"))
            .destination(Destination::Document)
            .mode(RequestMode::Navigate);
        let response = scaffold::load(request, &context);
        // The embedder and the server have said all that they say before the answer is there.
        std::thread::sleep(Duration::from_millis(100));
        let status = response.actual_response().status.raw_code();
        let (told, asked): (Vec<_>, Vec<_>) = (told.try_iter().collect(), asked.try_iter().collect());
        (status, told, asked)
    };
    let step = |path: &str, is_redirect| (path.to_owned(), true, is_redirect);
    let whole = vec![step("/from", false), step("/to", true)];
    assert_eq!(loads("/from"), (200, whole, vec!["/from".into(), "/to".into()]));
    // The one that was refused is told of, and its server is not asked.
    let cut = vec![step("/from/refused", false), step("/to/refused", true)];
    assert_eq!(loads("/from/refused"), (204, cut, vec!["/from/refused".into()]));
}
