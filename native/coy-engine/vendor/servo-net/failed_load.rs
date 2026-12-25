/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release (../README.md).

//! Tells the program why a page could not be loaded. Servo shows a page of its own then, and says there no more than that a client had an error.
//! The program sets a listener once, before it starts Servo. It hears of the page itself only, not of a frame in it nor of what a page loads.
//!
//! The listener is called on a thread of the network's, before the answer to the load is given. So whoever is told by Servo that the view is at
//! its page of an error has been told the reason already.

use std::error::Error;
use std::io::{self, ErrorKind};
use std::iter;
use std::sync::OnceLock;

use content_security_policy::Destination;
use net_traits::NetworkError;
use net_traits::request::Request;
use rustls::{CertificateError, Error as TlsError};
use servo_base::id::WebViewId;
use servo_url::ServoUrl;
use url::Url;

use crate::address_rule::{NoSuchName, Refused};
use crate::connector::ConnectionError;

/// Why a page could not be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The name leads nowhere, or nobody could be asked for it.
    Name,
    /// There is a computer, and no program listens on it.
    Refused,
    /// Nobody has answered in time.
    Silent,
    /// No network leads there.
    NoWay,
    /// The rule for addresses does not let a page connect there.
    Rule,
    /// The proxy that the person has set is not there, or did not get through.
    Proxy,
    Certificate(Fault),
    /// The two did not come to a connection that is encrypted.
    Unencrypted,
    /// The other side hung up before it had answered.
    Broken,
    /// Each address led to another one, without an end.
    Redirects,
    Other,
}

/// What is wrong with a certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Expired,
    NotYetValid,
    OtherName,
    UnknownIssuer,
    Other,
}

/// A page that could not be loaded.
#[derive(Clone, Debug)]
pub struct FailedLoad {
    pub view: WebViewId,
    /// Who was asked last. After a redirect that is not who was asked first.
    pub url: Url,
    pub reason: Reason,
}

type Listener = Box<dyn Fn(FailedLoad) + Send + Sync>;

static LISTENER: OnceLock<Listener> = OnceLock::new();

/// Sets the listener. False if there is one already: that one stays.
pub fn set_listener(listener: impl Fn(FailedLoad) + Send + Sync + 'static) -> bool {
    LISTENER.set(Box::new(listener)).is_ok()
}

/// The load of a page that somebody wants to hear of.
pub(crate) struct Watched {
    view: WebViewId,
    url: ServoUrl,
}

/// None unless this is the load of a page itself and there is a listener.
pub(crate) fn watch(request: &Request, url: &ServoUrl) -> Option<Watched> {
    LISTENER.get()?;
    let view = request
        .target_webview_id
        .filter(|_| request.destination == Destination::Document)?;
    Some(Watched {
        view,
        url: url.clone(),
    })
}

impl Watched {
    /// Nothing came of the connection.
    pub(crate) fn failed(self, error: &(dyn Error + 'static)) {
        self.tell(reason(error));
    }

    fn tell(self, reason: Reason) {
        if let Some(listener) = LISTENER.get() {
            listener(FailedLoad {
                view: self.view,
                url: self.url.into_url(),
                reason,
            });
        }
    }
}

/// A load has come to nothing. What comes of a connection has been told already, with all that is known of it.
pub(crate) fn ended(request: &Request, error: &NetworkError) {
    let reason = match error {
        NetworkError::HttpError(_) | NetworkError::SslValidation(..) => return,
        // The program did that itself.
        NetworkError::LoadCancelled => return,
        NetworkError::TooManyRedirects => Reason::Redirects,
        _ => Reason::Other,
    };
    if let Some(watched) = watch(request, &request.current_url()) {
        watched.tell(reason);
    }
}

/// Reads the reason out of an error of a connection and what caused it.
pub fn reason(error: &(dyn Error + 'static)) -> Reason {
    iter::successors(Some(error), |error| within(*error))
        .find_map(of_one)
        .unwrap_or(Reason::Other)
}

/// What caused an error. Two kinds name the cause of their cause and leave one out.
fn within<'a>(error: &'a (dyn Error + 'static)) -> Option<&'a (dyn Error + 'static)> {
    if let Some(ConnectionError::HttpError(inner) | ConnectionError::ProxyError(inner)) =
        error.downcast_ref()
    {
        return Some(inner.as_ref());
    }
    match error.downcast_ref::<io::Error>().and_then(io::Error::get_ref) {
        Some(inner) => Some(inner),
        None => error.source(),
    }
}

fn of_one(error: &(dyn Error + 'static)) -> Option<Reason> {
    if error.is::<Refused>() {
        return Some(Reason::Rule);
    }
    if error.is::<NoSuchName>() {
        return Some(Reason::Name);
    }
    if let Some(ConnectionError::ThroughProxy(_)) = error.downcast_ref() {
        return Some(Reason::Proxy);
    }
    if let Some(error) = error.downcast_ref::<TlsError>() {
        return Some(of_tls(error));
    }
    if let Some(error) = error.downcast_ref::<hyper::Error>() {
        return error.is_incomplete_message().then_some(Reason::Broken);
    }
    let error = error.downcast_ref::<io::Error>()?;
    // What it wraps knows more.
    if let Some(reason) = error.get_ref().and_then(|inner| of_one(inner)) {
        return Some(reason);
    }
    match error.kind() {
        ErrorKind::ConnectionRefused => Some(Reason::Refused),
        ErrorKind::TimedOut => Some(Reason::Silent),
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown => {
            Some(Reason::NoWay)
        },
        ErrorKind::ConnectionReset |
        ErrorKind::ConnectionAborted |
        ErrorKind::BrokenPipe |
        ErrorKind::UnexpectedEof => Some(Reason::Broken),
        _ => None,
    }
}

fn of_tls(error: &TlsError) -> Reason {
    let TlsError::InvalidCertificate(error) = error else {
        return Reason::Unencrypted;
    };
    Reason::Certificate(match error {
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => Fault::Expired,
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
            Fault::NotYetValid
        },
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            Fault::OtherName
        },
        CertificateError::UnknownIssuer => Fault::UnknownIssuer,
        _ => Fault::Other,
    })
}
