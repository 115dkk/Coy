//! The way to GitHub. Nothing else is asked, and nothing about the person or the computer is told.
use crate::releases::{self, System};
use crate::{Answer, Asked, Asset, Error, Home, Release, Version};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use ureq::Agent;
use ureq::http::{HeaderMap, Response, StatusCode};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use url::Url;

/// Between two questions when all is well.
const EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// When GitHub could not be reached. The computer may just have woken up.
const SOON: Duration = Duration::from_secs(10 * 60);
/// GitHub counts the questions of an address by the hour.
const LIMIT_IS_OVER: Duration = Duration::from_secs(60 * 60);
/// Thirty releases with their notes have half a megabyte.
const LIST_AT_MOST: u64 = 16 << 20;
const REDIRECTS: usize = 5;

/// GitHub, and what it said last.
#[derive(Debug, Default)]
pub struct GitHub {
    pub(crate) wire: Wire,
    said: Option<Said>,
}

#[derive(Debug)]
struct Said {
    address: &'static str,
    /// By this GitHub knows whether its answer is still the same.
    mark: String,
    releases: Vec<Release>,
}

impl GitHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// What comes after the version that is to be started in `home`, which is the running one or an update that waits for the next start. A Coy
    /// that lies in no home has [`ask_from`](Self::ask_from).
    ///
    /// In a shared home it is what comes after the version of all accounts, also for somebody who went back from that: nothing older ever gets
    /// there.
    pub fn ask(&mut self, home: &Home, running: &Version) -> Asked {
        let state = home.state().unwrap_or_default();
        let current = if home.is_shared() { home.for_everybody().unwrap_or_default().current() } else { state.current() };
        let from = current.filter(|current| home.has(current)).unwrap_or_else(|| running.clone());
        self.ask_from(&from, &state.failed())
    }

    /// What comes after `from`. `failed` are versions that this person does not get.
    pub fn ask_from(&mut self, from: &Version, failed: &[Version]) -> Asked {
        match self.releases(releases::asked_at(from)) {
            Ok(releases) => {
                let next = releases::next(releases, from, failed);
                Asked { answer: next.cloned().map_or(Answer::Newest, Answer::Newer), again: EVERY }
            }
            Err((error, again)) => Asked { answer: Answer::Unknown(error), again },
        }
    }

    /// What a setup of version `own` puts in: what somebody with that version would be offered, and otherwise that version itself. So a setup
    /// that has lain in a folder for months is still right. `None` if GitHub has neither.
    pub fn to_install(&mut self, own: &Version, failed: &[Version]) -> Result<Option<Release>, Error> {
        match self.releases(releases::asked_at(own)) {
            Ok(releases) => Ok(releases::next(releases, own, failed).or_else(|| releases.iter().find(|release| release.version == *own)).cloned()),
            Err((Error::TooManyQuestions, _)) => self.without_the_list(own),
            Err((error, _)) => Err(error),
        }
    }

    /// The release of this very version. GitHub counts how often an address asks for the list, and many people can share one. It does not count
    /// who downloads. The size of the archive comes with its first byte.
    fn without_the_list(&self, version: &Version) -> Result<Option<Release>, Error> {
        let archive = Asset { name: self.wire.system.archive(version), size: 0 };
        let proof = Asset { name: releases::proof(version), size: crate::work::PROOF_AT_MOST };
        let mut release = Release { trial: releases::tries(version), archive, proof, version: version.clone() };
        let answer = self.wire.get(&self.wire.agent(), &release.address(&release.archive), &[("range", "bytes=0-0")], Some(self.wire.small))?;
        match (answer.status(), text(answer.headers(), "content-range").and_then(crate::work::content_range)) {
            (StatusCode::PARTIAL_CONTENT, Some((0, size))) => release.archive.size = size,
            (StatusCode::NOT_FOUND, _) => return Ok(None),
            (status, _) => return Err(refused(&release.archive.name, status.as_str())),
        }
        Ok(Some(release))
    }

    fn releases(&mut self, address: &'static str) -> Result<&[Release], (Error, Duration)> {
        self.said.take_if(|said| said.address != address);
        let known = self.said.as_ref().map(|said| said.mark.as_str());
        let headers = [("accept", "application/vnd.github+json"), ("x-github-api-version", "2022-11-28")];
        let headers: Vec<_> = headers.into_iter().chain(known.map(|mark| ("if-none-match", mark))).collect();
        let answer = self.wire.get(&self.wire.agent(), address, &headers, Some(self.wire.small)).map_err(|error| (error, SOON))?;
        match answer.status() {
            StatusCode::NOT_MODIFIED if known.is_some() => {}
            StatusCode::OK => {
                let mark = text(answer.headers(), "etag").unwrap_or_default().to_owned();
                let list = whole(answer, LIST_AT_MOST).map_err(|error| (error, SOON))?;
                let releases = releases::read(&list, address, self.wire.system).map_err(|error| {
                    log::warn!("GitHub's list of the releases cannot be read: {error}");
                    (Error::Unreachable, EVERY)
                })?;
                self.said = Some(Said { address, mark, releases });
            }
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
                let again = text(answer.headers(), "retry-after").and_then(|seconds| seconds.parse().ok()).map_or(LIMIT_IS_OVER, Duration::from_secs);
                log::info!("GitHub takes no more questions from this address: {}", answer.status());
                return Err((Error::TooManyQuestions, again.clamp(Duration::from_secs(60), 24 * LIMIT_IS_OVER)));
            }
            status => {
                log::info!("GitHub's list of the releases: {status}");
                // A server in trouble is soon well again. One that says no says it to every Coy that there is, each time that it asks.
                return Err((Error::Unreachable, if status.is_client_error() { EVERY } else { SOON }));
            }
        }
        Ok(self.said.as_ref().map_or(&[], |said| &said.releases))
    }
}

/// How requests go out. There is one way in a program, and the tests have another end for it: a server on their own computer that shows a
/// certificate for GitHub's names. The rules for addresses are the same there.
#[derive(Clone, Debug)]
pub(crate) struct Wire {
    pub system: System,
    /// A connection that says nothing for so long is dead.
    pub silence: Duration,
    /// The list and a proof come within this time.
    pub small: Duration,
    /// In each `span` at least so many bytes have to come.
    pub span: Duration,
    pub least: u64,
    #[cfg(any(test, feature = "stand-in"))]
    pub here: Option<crate::stand_in::Here>,
}

impl Default for Wire {
    fn default() -> Self {
        Self {
            system: System::HERE,
            silence: Duration::from_secs(30),
            small: Duration::from_secs(60),
            span: Duration::from_secs(120),
            least: 64 * 1024,
            #[cfg(any(test, feature = "stand-in"))]
            here: None,
        }
    }
}

impl Wire {
    /// One that can be shut down without ending anybody else's requests.
    pub fn agent(&self) -> Agent {
        #[allow(deprecated, reason = "it has nothing against quantum computers, and what comes down here is public (Cargo.toml says why this one)")]
        let cryptography = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(cryptography)
            // The system's, as in the person's browser: the certificate of a company's proxy is among them.
            .root_certs(RootCerts::PlatformVerifier);
        #[cfg(any(test, feature = "stand-in"))]
        let tls = tls.root_certs(self.here.as_ref().map_or(RootCerts::PlatformVerifier, crate::stand_in::Here::roots));
        let config = Agent::config_builder()
            .tls_config(tls.build())
            .https_only(true)
            .http_status_as_error(false)
            // Each one is looked at first.
            .max_redirects(0)
            .max_redirects_will_error(false)
            // GitHub answers nobody without a name. This one is the same for everybody.
            .user_agent("Coy")
            .accept_encoding("identity")
            // Each question has a connection of its own. Whoever sends a whole answer and hangs up without a word leaves one that looks alive for a
            // moment, and the next question would be lost on it.
            .max_idle_connections(0)
            .timeout_resolve(Some(Duration::from_secs(20)))
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(self.silence))
            .timeout_per_read(Some(self.silence))
            .timeout_per_write(Some(self.silence));
        #[cfg(any(test, feature = "stand-in"))]
        if let Some(here) = &self.here {
            return here.agent(config.proxy(None).build());
        }
        Agent::new_with_config(config.build())
    }

    /// Asks for `address`, and for where that leads. The answer may have any status but that of a redirect. All of it has to come `within` this
    /// time, if one is given.
    pub fn get(&self, agent: &Agent, address: &str, headers: &[(&str, &str)], within: Option<Duration>) -> Result<Response<ureq::Body>, Error> {
        let mut address = Url::parse(address).map_err(|error| refused(address, &error.to_string()))?;
        for _ in 0..=REDIRECTS {
            if !is_githubs(&address) {
                return Err(refused(address.as_str(), "this is not GitHub"));
            }
            let request = agent.get(address.as_str()).config().timeout_per_call(within).build();
            let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
            let answer = request.call().map_err(|error| said(&address, error))?;
            if !answer.status().is_redirection() || answer.status() == StatusCode::NOT_MODIFIED {
                return Ok(answer);
            }
            let to = text(answer.headers(), "location").unwrap_or_default();
            address = address.join(to).map_err(|error| refused(to, &error.to_string()))?;
        }
        Err(refused(address.as_str(), "it goes round in circles"))
    }

    /// All of a small file.
    pub fn get_whole(&self, agent: &Agent, address: &str, at_most: u64) -> Result<Vec<u8>, Error> {
        let answer = self.get(agent, address, &[], Some(self.small))?;
        if answer.status() != StatusCode::OK {
            return Err(refused(address, answer.status().as_str()));
        }
        whole(answer, at_most)
    }
}

/// GitHub answers questions at the first two, and has the files of the releases at the third, under names that it has changed before. Whoever
/// has a page or a file there does not get further by it than the proof.
fn is_githubs(address: &Url) -> bool {
    let host = address.host_str().unwrap_or_default();
    address.scheme() == "https"
        && address.port().is_none()
        && address.username().is_empty()
        && address.password().is_none()
        && (host == "api.github.com" || host == "github.com" || host.ends_with(".githubusercontent.com"))
}

fn whole(answer: Response<ureq::Body>, at_most: u64) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    match answer.into_body().into_reader().take(at_most + 1).read_to_end(&mut bytes) {
        Ok(_) if bytes.len() as u64 <= at_most => Ok(bytes),
        Ok(_) => {
            log::warn!("GitHub sent more than {at_most} bytes where a small file was expected");
            Err(Error::Unreachable)
        }
        Err(error) => {
            log::info!("GitHub broke off: {error}");
            Err(Error::Unreachable)
        }
    }
}

pub(crate) fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn refused(address: &str, why: &str) -> Error {
    // What follows the question mark is a key that opens the file for half an hour.
    log::warn!("{}: {why}", address.split('?').next().unwrap_or_default());
    Error::Unreachable
}

/// A certificate that is not valid yet, or not any more, means a clock that is wrong: GitHub's own are renewed long before.
fn said(address: &Url, error: ureq::Error) -> Error {
    use rustls::CertificateError::{Expired, ExpiredContext, NotValidYet, NotValidYetContext};
    log::info!("{}: {error}", address.host_str().unwrap_or_default());
    let tls = match &error {
        ureq::Error::Rustls(error) => Some(error),
        ureq::Error::Io(error) => error.get_ref().and_then(|error| error.downcast_ref()),
        _ => None,
    };
    match tls {
        Some(rustls::Error::InvalidCertificate(Expired | ExpiredContext { .. } | NotValidYet | NotValidYetContext { .. })) => Error::Clock,
        _ => Error::Unreachable,
    }
}

/// Ends what another thread is doing here, at once also when that waits for GitHub. Only the lookup of a name and the first contact with a host
/// run on until their time is over, and on Windows a connection that has gone silent: there nothing wakes who waits for it but the end of the 30
/// seconds after which it counts as dead. Whoever has a window says that it stopped when it was asked to, and not when this comes back. It works
/// once: the next time takes a new one.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<Stopping>);

#[derive(Debug, Default)]
struct Stopping {
    asked: AtomicBool,
    agent: Mutex<Option<Agent>>,
}

impl Stop {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stop(&self) {
        // The flag comes first. Whoever has put down an agent looks at the flag afterwards, so one of the two sees the other.
        self.0.asked.store(true, Ordering::SeqCst);
        if let Some(agent) = self.0.agent.lock().unwrap_or_else(PoisonError::into_inner).take() {
            agent.shutdown();
        }
    }

    pub fn is_asked(&self) -> bool {
        self.0.asked.load(Ordering::SeqCst)
    }

    /// `Stopped` if somebody has asked for it.
    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.is_asked() { Err(Error::Stopped) } else { Ok(()) }
    }

    /// The requests of this agent end when it is asked for.
    pub(crate) fn ends(&self, agent: &Agent) -> Result<(), Error> {
        *self.0.agent.lock().unwrap_or_else(PoisonError::into_inner) = Some(agent.clone());
        self.check()
    }
}
