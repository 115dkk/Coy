/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release.

//! `cargo test -p servo-net`, in the folder above `vendor`. Only one test may set the listener, which is set once for the whole process.

mod scaffold;

use std::error::Error;
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::channel;
use std::time::Duration;

use content_security_policy::Destination;
use crossbeam_channel::unbounded;
use net::address_rule::Refused;
use net::async_runtime::init_async_runtime;
use net::connector::ConnectionError;
use net::embedder::NetToEmbedderMsg;
use net::failed_load::{FailedLoad, Fault, Reason, reason, set_listener};
use net_traits::request::RequestMode;
use rustls::{CertificateError, Error as TlsError};
use servo_base::id::TEST_WEBVIEW_ID;

/// A server that answers whoever comes with this, and hangs up.
fn answers(with: impl Fn(u16) -> String + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(with(port).as_bytes());
        }
    });
    port
}

#[test]
fn the_program_hears_why_a_page_could_not_be_loaded_and_of_nothing_else() {
    let _runtime = init_async_runtime();
    let (embedder, messages) = unbounded();
    // Nobody answers in place of the server.
    std::thread::spawn(move || messages.iter().for_each(drop::<NetToEmbedderMsg>));
    let context = scaffold::context(embedder);
    let (tell, told) = channel();
    let tell = std::sync::Mutex::new(tell);
    assert!(set_listener(move |failed| tell.lock().unwrap().send(failed).unwrap()));
    assert!(!set_listener(|_| {}), "a second listener takes the place of the first");

    let loads = |url: &str, destination| {
        let request = scaffold::request_of(Some(TEST_WEBVIEW_ID), url)
            .destination(destination)
            .mode(RequestMode::Navigate);
        scaffold::load(request, &context);
        // It is told before the answer is there.
        told.try_iter()
            .map(|FailedLoad { view, url, reason }| {
                assert_eq!(view, TEST_WEBVIEW_ID);
                (url.to_string(), reason)
            })
            .collect::<Vec<_>>()
    };
    let page = |url: &str| loads(url, Destination::Document);
    let failed = |url: &str, reason| vec![(url.to_owned(), reason)];

    let nobody = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let there = answers(|_| "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".into());
    let silent = answers(|_| String::new());
    let away = answers(move |_| format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{nobody}/there\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"));
    let around = answers(|port| format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"));

    assert_eq!(page(&format!("http://127.0.0.1:{there}/")), []);
    let url = format!("http://127.0.0.1:{nobody}/");
    assert_eq!(page(&url), failed(&url, Reason::Refused));
    assert_eq!(loads(&url, Destination::IFrame), [], "a frame is not the page");
    assert_eq!(loads(&url, Destination::Image), [], "a picture is not the page");
    let url = "http://nobody.has.this.name.invalid/";
    assert_eq!(page(url), failed(url, Reason::Name));
    let url = format!("http://127.0.0.1:{silent}/");
    assert_eq!(page(&url), failed(&url, Reason::Broken));
    // A server that speaks no TLS.
    let url = format!("https://127.0.0.1:{there}/");
    assert_eq!(page(&url), failed(&url, Reason::Unencrypted));
    // After a redirect it is the last one that was asked.
    let last = format!("http://127.0.0.1:{nobody}/there");
    assert_eq!(page(&format!("http://127.0.0.1:{away}/")), failed(&last, Reason::Refused));
    let url = format!("http://127.0.0.1:{around}/");
    assert_eq!(page(&url), failed(&url, Reason::Redirects));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(told.try_iter().count(), 0, "a reason came late");
}

/// As it comes out of the connector: each of these is wrapped a few times on the way.
fn wrapped(error: impl Into<Box<dyn Error + Send + Sync>>) -> ConnectionError {
    ConnectionError::ProxyError(ConnectionError::HttpError(error.into()).into())
}

#[test]
fn a_reason_is_found_however_deep_it_lies() {
    let of = |kind| reason(&wrapped(io::Error::from(kind)));
    assert_eq!(of(ErrorKind::ConnectionRefused), Reason::Refused);
    assert_eq!(of(ErrorKind::TimedOut), Reason::Silent);
    assert_eq!(of(ErrorKind::NetworkUnreachable), Reason::NoWay);
    assert_eq!(of(ErrorKind::ConnectionReset), Reason::Broken);
    assert_eq!(of(ErrorKind::Other), Reason::Other);
    // The kind of an error that wraps another says less than that one.
    let refused = io::Error::new(ErrorKind::ConnectionRefused, Refused);
    assert_eq!(reason(&wrapped(refused)), Reason::Rule);
    let proxy = ConnectionError::ThroughProxy(io::Error::from(ErrorKind::ConnectionRefused).into());
    assert_eq!(reason(&proxy), Reason::Proxy);
}

#[test]
fn a_certificate_says_what_is_wrong_with_it() {
    for (error, fault) in [
        (CertificateError::Expired, Fault::Expired),
        (CertificateError::NotValidYet, Fault::NotYetValid),
        (CertificateError::NotValidForName, Fault::OtherName),
        (CertificateError::UnknownIssuer, Fault::UnknownIssuer),
        (CertificateError::Revoked, Fault::Other),
    ] {
        // tokio-rustls wraps it once, and hyper-rustls once more.
        let error = io::Error::new(ErrorKind::InvalidData, TlsError::InvalidCertificate(error));
        assert_eq!(reason(&io::Error::other(error)), Reason::Certificate(fault));
    }
    let error = io::Error::new(ErrorKind::InvalidData, TlsError::HandshakeNotComplete);
    assert_eq!(reason(&io::Error::other(error)), Reason::Unencrypted);
}
