//! A paired computer that speaks the page protocol and forwards it to real loopback listeners.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use coy_phone_core::reach::{Address, Association, AssociationId, Hosts};
use coy_phone_core::{Connection, PageRefusal};
use mixdog_reach_wire::tls::{self, Alpn, ClientKeys};
use mixdog_reach_wire::{KeyDigest, Signer, SoftwareKey, page, rustls};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::time::timeout;
use tokio_rustls::LazyConfigAcceptor;

struct Known(KeyDigest);
impl ClientKeys for Known {
    fn allowed(&self, key: &KeyDigest) -> bool {
        *key == self.0
    }
}

async fn computer(old: bool, off: bool) -> Connection {
    paired(old, off, None).await
}

async fn paired(old: bool, off: bool, alternative: Option<SocketAddr>) -> Connection {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap();
    let key = Arc::new(SoftwareKey::generate().unwrap());
    let phone = Arc::new(SoftwareKey::generate().unwrap());
    let folder = tempfile::tempdir().unwrap();
    let hosts = Hosts::open(folder.path().join("hosts")).unwrap().0;
    let id = AssociationId::random().unwrap();
    let host = key.public_key().digest();
    let mut addresses = vec![Address { endpoint, last_worked: None }];
    if let Some(endpoint) = alternative {
        addresses.push(Address { endpoint, last_worked: None });
    }
    hosts.add(Association { id: id.clone(), host, host_name: None, name: None, addresses, ways: vec![], paired_at: 0, last_online: None }).unwrap();
    let config = Arc::new(tls::page_server_config(key, Arc::new(Known(phone.public_key().digest()))).unwrap());
    if !off {
        // As the gateway: of the sockets of one address that have not proved a key, it holds four.
        let strangers = Arc::new(Semaphore::new(4));
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let config = config.clone();
                let Ok(stranger) = strangers.clone().try_acquire_owned() else { continue };
                tokio::spawn(async move {
                    let Ok(start) = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), socket).await else { return };
                    if old || start.client_hello().alpn().unwrap().next() != Some(Alpn::Page.as_bytes()) {
                        return;
                    }
                    if alternative.is_some() {
                        tokio::time::sleep(Duration::from_millis(80)).await;
                    }
                    let mut stream = start.into_stream(config).await.unwrap();
                    drop(stranger);
                    let mut line = page::Line::default();
                    while !line.push(stream.read_u8().await.unwrap()).unwrap() {}
                    let port = line.port().unwrap();
                    let site = match port {
                        1 => Err(page::No::Own),
                        2 => Err(page::No::Failed),
                        3 => Err(page::No::Nobody),
                        _ => TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).await.map_err(|_| page::No::Nobody),
                    };
                    let answer = page::answer(site.as_ref().map(|_| ()).map_err(|no| *no));
                    stream.write_all(answer.as_bytes()).await.unwrap();
                    stream.flush().await.unwrap();
                    if let Ok(mut site) = site {
                        let _ = tokio::io::copy_bidirectional(&mut stream, &mut site).await;
                    }
                });
            }
        });
    }
    Connection::to_host(id.as_str(), hosts, phone, "Phone".into(), "app".into()).unwrap().0
}

#[tokio::test]
async fn a_page_tells_an_old_computer_from_one_that_is_off_and_reads_every_refusal() {
    let phone = computer(false, false).await;
    for (port, why) in [(1, PageRefusal::Own), (2, PageRefusal::Failed), (3, PageRefusal::Nobody)] {
        assert_eq!(phone.open_page(port).await.err(), Some(why));
    }
    assert_eq!(computer(true, false).await.open_page(80).await.err(), Some(PageRefusal::TooOld));
    assert_eq!(computer(false, true).await.open_page(80).await.err(), Some(PageRefusal::Unreachable));
}

#[path = "page/http.rs"]
mod http;
