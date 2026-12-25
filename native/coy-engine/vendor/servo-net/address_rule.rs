/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release (../README.md).

//! A rule for the addresses that a page's load may connect to. The program sets it once, before it starts Servo. Without one every
//! address may be connected to.
//!
//! The rule is asked where a connection is made, for an address that is written out as well as for those that a name leads to, and the
//! connection goes to an address that it was asked for. So a name that leads somewhere else a moment later gains nothing by it.

use std::error::Error;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};
use std::{fmt, io, vec};

use http::uri::Uri;
use hyper_util::client::legacy::connect::dns::{GaiResolver, Name};
use tokio::net::{TcpStream, lookup_host};
use tokio::runtime::Builder;
use tower::Service;
use url::Url;

use crate::connector::ServoHttpConnector;
use crate::hosts::replace_host;

static RULE: OnceLock<fn(IpAddr) -> bool> = OnceLock::new();

/// Sets the rule, which answers whether an address may be connected to. False if there is one already: that one stays.
pub fn set_address_rule(rule: fn(IpAddr) -> bool) -> bool {
    RULE.set(rule).is_ok()
}

fn allows(address: IpAddr) -> bool {
    RULE.get().is_none_or(|rule| rule(address))
}

/// No address of a host is one that may be connected to.
#[derive(Debug)]
pub struct Refused;

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the rule for addresses does not let a page connect there")
    }
}

impl Error for Refused {}

/// A name that leads to no address, for [`crate::failed_load`].
#[derive(Debug)]
pub(crate) struct NoSuchName(pub(crate) io::Error);

impl fmt::Display for NoSuchName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Error for NoSuchName {}

/// Judges a host that is an address written out, read as hyper reads one. A name passes: it is judged by what it leads to.
pub(crate) fn judge_written_out(host: &str) -> Result<(), Refused> {
    let bare = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    match bare.parse() {
        Ok(address) if !allows(address) => Err(Refused),
        _ => Ok(()),
    }
}

/// What the rule leaves of the addresses that a name leads to. If that is none of them, it is an error.
fn judge_found(found: impl Iterator<Item = SocketAddr>) -> io::Result<vec::IntoIter<SocketAddr>> {
    let found: Vec<_> = found.collect();
    let left: Vec<_> = found
        .iter()
        .copied()
        .filter(|address| allows(address.ip()))
        .collect();
    if left.is_empty() && !found.is_empty() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, Refused));
    }
    Ok(left.into_iter())
}

/// hyper's own resolver, which passes on what the rule leaves of its answer.
#[derive(Clone)]
pub(crate) struct Resolver {
    inner: GaiResolver,
    judges: bool,
}

impl Resolver {
    /// One that does not judge passes on everything.
    pub(crate) fn new(judges: bool) -> Self {
        Self {
            inner: GaiResolver::new(),
            judges,
        }
    }
}

impl Service<Name> for Resolver {
    type Response = vec::IntoIter<SocketAddr>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Self::Response>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, name: Name) -> Self::Future {
        let (found, judges) = (self.inner.call(name), self.judges);
        Box::pin(async move {
            let found = found
                .await
                .map_err(|error| io::Error::new(error.kind(), NoSuchName(error)))?;
            if judges {
                judge_found(found)
            } else {
                Ok(found.collect::<Vec<_>>().into_iter())
            }
        })
    }
}

/// Connects for a web socket, which does not go through hyper.
pub(crate) async fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    judge_written_out(host)
        .map_err(|refused| io::Error::new(io::ErrorKind::PermissionDenied, refused))?;
    let addresses = judge_found(lookup_host((host, port)).await?)?;
    TcpStream::connect(addresses.as_slice()).await
}

/// Opens a connection as the load of a page does (`http`, `https`) or its web socket (`ws`, `wss`), and closes it without a word. It is
/// for a program that wants to see its rule hold.
///
/// Servo has to run already. What this looks up of Servo's options would otherwise be what they are from then on.
pub fn try_to_connect(url: &Url) -> Result<(), Box<dyn Error + Send + Sync>> {
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;
    runtime.block_on(async {
        if matches!(url.scheme(), "ws" | "wss") {
            let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else {
                return Err("the address has no host".into());
            };
            connect(&replace_host(host), port).await?;
        } else {
            let address: Uri = url.as_str().parse()?;
            ServoHttpConnector::new().call(address).await?;
        }
        Ok(())
    })
}
