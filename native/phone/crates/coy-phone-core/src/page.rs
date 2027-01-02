//! A page keeps its address in the browser. Only its way to the computer changes (ADR 0066).

mod proxy;
pub use proxy::in_code;

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hyper::body::Incoming;
use hyper::client::conn::http1::SendRequest;
use mixdog_reach_wire::page::{self, No};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;
use tokio_util::sync::CancellationToken;

use crate::Connection;
use crate::reach::PinnedConnector;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageRefusal {
    Nobody,
    Own,
    TooOld,
    Unreachable,
    Failed,
}

use PageRefusal::{Failed, Unreachable};

pub struct PageWay {
    port: u16,
    password: String,
    realm: String,
    end: CancellationToken,
    places: Arc<Places>,
    owner: Arc<()>,
}

impl PageWay {
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn user(&self) -> &str {
        "coy"
    }
    pub fn password(&self) -> &str {
        &self.password
    }

    /// The name under which the proxy asks for the password, new for each way. A WebView does not say whether the proxy or a page
    /// asks, and a page that guessed a fixed name would be given the password.
    pub fn realm(&self) -> &str {
        &self.realm
    }
}

impl Drop for PageWay {
    fn drop(&mut self) {
        self.end.cancel();
        self.places.idle.lock().unwrap_or_else(PoisonError::into_inner).retain(|idle| !Arc::ptr_eq(&idle.owner, &self.owner));
    }
}

impl Connection {
    /// Opens the way to the pages of the computer's `localhost`. Connects once to `port`, so that what is in the way is known
    /// before anything is shown.
    pub async fn open_page(&self, port: u16) -> Result<PageWay, PageRefusal> {
        let pinned = self.pinned.clone().ok_or(Unreachable)?;
        let (mut secret, mut name) = ([0; 16], [0; 8]);
        getrandom::fill(&mut secret).and_then(|()| getrandom::fill(&mut name)).map_err(|_| Failed)?;
        let password = format!("{:032x}", u128::from_be_bytes(secret));
        let realm = format!("Coy {:016x}", u64::from_be_bytes(name));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map_err(|_| Failed)?;
        let way = PageWay {
            port: listener.local_addr().map_err(|_| Failed)?.port(),
            password,
            realm,
            end: CancellationToken::new(),
            places: pinned.pages.clone(),
            owner: Arc::new(()),
        };
        let proxy = Arc::new(Proxy {
            pinned,
            last: tokio::sync::RwLock::new(None),
            end: way.end.clone(),
            owner: way.owner.clone(),
            basic: STANDARD.encode(format!("{}:{}", way.user(), way.password())),
            asks: format!("Basic realm=\"{}\"", way.realm()),
        });
        let place = way.places.take(None).await;
        let Place::Free(permit) = place else { unreachable!() };
        drop(proxy.open(port).await?);
        drop(permit);
        proxy.run(proxy::listen(listener, proxy.clone()));
        Ok(way)
    }
}

struct Proxy {
    pinned: Arc<PinnedConnector>,
    last: tokio::sync::RwLock<Option<SocketAddr>>,
    end: CancellationToken,
    owner: Arc<()>,
    basic: String,
    asks: String,
}

type Line = TlsStream<TcpStream>;

impl Proxy {
    fn run(&self, work: impl Future<Output = ()> + Send + 'static) {
        let end = self.end.clone();
        tokio::spawn(async move {
            tokio::select! { biased; () = end.cancelled() => (), () = work => () }
        });
    }

    async fn dial(&self) -> Result<Line, PageRefusal> {
        loop {
            let last = *self.last.read().await;
            if last.is_some()
                && let Ok((_, line)) = self.pinned.open_for_page(last).await
            {
                return Ok(line);
            }
            // Only one of a burst of requests needs to race again when the network changes.
            let mut current = self.last.write().await;
            if *current != last {
                continue;
            }
            let (address, line) = self.pinned.open_for_page(None).await?;
            *current = Some(address);
            return Ok(line);
        }
    }

    async fn open(&self, port: u16) -> Result<Line, PageRefusal> {
        let request = page::request(port).ok_or(Failed)?;
        // Until the answer: only that says that the computer has let the socket in.
        let _turn = self.pinned.pages.proving.acquire().await.map_err(|_| Failed)?;
        let mut line = self.dial().await?;
        let ask = async {
            line.write_all(request.as_bytes()).await.map_err(|_| Unreachable)?;
            line.flush().await.map_err(|_| Unreachable)?;
            let mut reply = page::Line::default();
            while !reply.push(line.read_u8().await.map_err(|_| Unreachable)?).ok_or(Failed)? {}
            reply.answer().ok_or(Failed)?.map_err(|no| match no {
                No::Own => PageRefusal::Own,
                No::Nobody => PageRefusal::Nobody,
                No::Failed => Failed,
            })
        };
        timeout(Duration::from_secs(25), ask).await.map_err(|_| Unreachable)??;
        Ok(line)
    }
}

/// All the pages of one connection share the limit. Never lend a browser's stream to another PageWay.
pub(crate) struct Places {
    free: Arc<Semaphore>,
    // The computer cuts one of five sockets of an address that have not proved their key yet, and a browser wants six at once. One is
    // left for the conversation, which may be coming back just then.
    proving: Semaphore,
    idle: Mutex<VecDeque<Idle>>,
    returned: Notify,
}

struct Idle {
    owner: Arc<()>,
    port: u16,
    send: SendRequest<Incoming>,
}

enum Place {
    Reuse(SendRequest<Incoming>),
    Free(OwnedSemaphorePermit),
}

impl Places {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self { free: Arc::new(Semaphore::new(24)), proving: Semaphore::new(3), idle: Mutex::default(), returned: Notify::new() })
    }

    async fn take(&self, wanted: Option<(&Arc<()>, u16)>) -> Place {
        let free = self.free.clone().acquire_owned();
        tokio::pin!(free);
        loop {
            let returned = self.returned.notified();
            tokio::pin!(returned);
            returned.as_mut().enable();
            {
                let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
                idle.retain(|entry| !entry.send.is_closed());
                if let Some((owner, port)) = wanted
                    && let Some(at) = idle.iter().position(|entry| Arc::ptr_eq(&entry.owner, owner) && entry.port == port)
                    && let Some(entry) = idle.remove(at)
                {
                    return Place::Reuse(entry.send);
                }
                if self.free.available_permits() == 0 {
                    idle.pop_front();
                }
            }
            tokio::select! {
                permit = &mut free => return Place::Free(permit.expect("never closed")),
                () = &mut returned => (),
            }
        }
    }

    fn keep(&self, proxy: &Proxy, port: u16, send: SendRequest<Incoming>) {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        if !proxy.end.is_cancelled() {
            idle.push_back(Idle { owner: proxy.owner.clone(), port, send });
            self.returned.notify_one();
        }
    }
}
