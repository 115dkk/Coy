//! GitHub on this computer: every name leads here, and the certificate is for GitHub's names and for one that is not GitHub's. So the rules for
//! addresses, the redirects and TLS work in a test as they do in a program.
use base64::Engine as _;
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use std::io::{BufRead as _, BufReader, ErrorKind, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ureq::Agent;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::tls::{Certificate, RootCerts};
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// The tests' end of [`Wire`](crate::net::Wire).
#[derive(Clone, Debug)]
pub(crate) struct Here {
    pub port: u16,
    /// The root of the server's certificate.
    pub root: Vec<u8>,
}

impl Here {
    pub fn roots(&self) -> RootCerts {
        RootCerts::new_with_certs(&[Certificate::from_der(&self.root).to_owned()])
    }

    pub fn agent(&self, config: Config) -> Agent {
        Agent::with_parts(config, DefaultConnector::default(), self.clone())
    }

    /// For a test that runs as a program of its own.
    pub fn to_text(&self) -> String {
        format!("{} {}", self.port, base64::prelude::BASE64_STANDARD.encode(&self.root))
    }

    pub fn from_text(text: &str) -> Self {
        let (port, root) = text.split_once(' ').unwrap();
        Self { port: port.parse().unwrap(), root: base64::prelude::BASE64_STANDARD.decode(root).unwrap() }
    }
}

impl Resolver for Here {
    fn resolve(&self, _: &Uri, _: &Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut here = self.empty();
        here.push(([127, 0, 0, 1], self.port).into());
        Ok(here)
    }
}

#[derive(Clone, Debug)]
pub struct Question {
    pub host: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
}

impl Question {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(header, _)| header == name).map(|(_, value)| value.as_str())
    }

    /// Where a download goes on.
    pub fn from(&self) -> usize {
        self.header("range").map_or(0, |range| range.strip_prefix("bytes=").unwrap().split_once('-').unwrap().0.parse().unwrap())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// Without a length, so the end is where the connection ends.
    pub endless: bool,
    /// The connection breaks after so many bytes of the body.
    pub cut: Option<usize>,
    /// After so many bytes there is this pause before each further one.
    pub slow: Option<(usize, Duration)>,
}

pub fn ok(body: impl Into<Vec<u8>>) -> Reply {
    Reply { status: 200, body: body.into(), ..Reply::default() }
}

pub fn status(status: u16) -> Reply {
    Reply { status, ..Reply::default() }
}

pub fn redirect(to: impl Into<String>) -> Reply {
    Reply { status: 302, headers: vec![("location", to.into())], ..Reply::default() }
}

/// The part of `body` that was asked for.
pub fn part(question: &Question, body: &[u8]) -> Reply {
    let from = question.from();
    if question.header("range").is_none() {
        return ok(body);
    }
    if from >= body.len() {
        return Reply { headers: vec![("content-range", format!("bytes */{}", body.len()))], ..status(416) };
    }
    let range = format!("bytes {from}-{}/{}", body.len() - 1, body.len());
    Reply { status: 206, headers: vec![("content-range", range)], body: body[from..].to_vec(), ..Reply::default() }
}

pub type Answers = dyn Fn(&Question) -> Reply + Send + Sync;

pub struct Server {
    pub here: Here,
    asked: Arc<Mutex<Vec<Question>>>,
}

impl Server {
    pub fn with(answers: impl Fn(&Question) -> Reply + Send + Sync + 'static) -> Self {
        Self::valid(-1, 1, answers)
    }

    /// With a certificate that is valid from `from` to `to` days after now.
    pub fn valid(from: i64, to: i64, answers: impl Fn(&Question) -> Reply + Send + Sync + 'static) -> Self {
        let key = || KeyPair::generate().unwrap();
        let mut root = CertificateParams::new([]).unwrap();
        root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root = CertifiedIssuer::self_signed(root, key()).unwrap();
        let names = ["github.com", "api.github.com", "objects.githubusercontent.com", "evil.example"].map(str::to_owned);
        let mut leaf = CertificateParams::new(names).unwrap();
        let now = time::OffsetDateTime::now_utc();
        (leaf.not_before, leaf.not_after) = (now + time::Duration::days(from), now + time::Duration::days(to));
        let leaf_key = key();
        let leaf = leaf.signed_by(&leaf_key, &root).unwrap();

        #[allow(deprecated, reason = "the same as in net.rs")]
        let cryptography = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(cryptography).with_safe_default_protocol_versions().unwrap().with_no_client_auth();
        let leaf = CertificateDer::from(leaf.der().to_vec());
        let config = Arc::new(config.with_single_cert(vec![leaf], PrivatePkcs8KeyDer::from(leaf_key.serialize_der()).into()).unwrap());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let here = Here { port: listener.local_addr().unwrap().port(), root: root.der().to_vec() };
        let asked = Arc::<Mutex<Vec<Question>>>::default();
        let answers: Arc<Answers> = Arc::new(answers);
        // It ends with the test, which is a process or as good as one.
        std::thread::spawn({
            let asked = asked.clone();
            move || {
                for stream in listener.incoming().flatten() {
                    let (config, asked, answers) = (config.clone(), asked.clone(), answers.clone());
                    std::thread::spawn(move || {
                        // Whoever breaks off is part of the tests.
                        let _ = serve(stream, config, &asked, &*answers);
                    });
                }
            }
        });
        Self { here, asked }
    }

    /// What was asked since the last time.
    pub fn asked(&self) -> Vec<Question> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    /// The same as `host/path`, with where a download went on.
    pub fn paths(&self) -> Vec<String> {
        let name = |question: Question| match question.from() {
            0 => format!("{}{}", question.host, question.path),
            from => format!("{}{} from {from}", question.host, question.path),
        };
        self.asked().into_iter().map(name).collect()
    }
}

fn serve(stream: TcpStream, config: Arc<rustls::ServerConfig>, asked: &Mutex<Vec<Question>>, answers: &Answers) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let tls = rustls::ServerConnection::new(config).map_err(std::io::Error::other)?;
    let mut stream = BufReader::new(rustls::StreamOwned::new(tls, stream));
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let path = line.split(' ').nth(1).ok_or(ErrorKind::InvalidData)?.to_owned();
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            stream.read_line(&mut line)?;
            let Some((name, value)) = line.trim_end().split_once(": ") else { break };
            headers.push((name.to_ascii_lowercase(), value.to_owned()));
        }
        let host = headers.iter().find(|(name, _)| name == "host").map(|(_, host)| host.clone()).unwrap_or_default();
        let question = Question { host, path, headers };
        asked.lock().unwrap().push(question.clone());
        let reply = answers(&question);
        let stream = stream.get_mut();
        write!(stream, "HTTP/1.1 {} Whatever\r\n", reply.status)?;
        for (name, value) in &reply.headers {
            write!(stream, "{name}: {value}\r\n")?;
        }
        let says_length = reply.headers.iter().any(|(name, _)| *name == "content-length");
        if !reply.endless && !says_length && reply.status != 304 {
            write!(stream, "content-length: {}\r\n", reply.body.len())?;
        }
        stream.write_all(b"\r\n")?;
        let fast = reply.slow.map_or(reply.body.len(), |(fast, _)| fast.min(reply.body.len()));
        let cut = reply.cut.unwrap_or(usize::MAX);
        stream.write_all(&reply.body[..fast.min(cut)])?;
        stream.flush()?;
        for byte in &reply.body[fast..] {
            std::thread::sleep(reply.slow.map_or(Duration::ZERO, |(_, pause)| pause));
            stream.write_all(&[*byte])?;
            stream.flush()?;
        }
        if reply.cut.is_some() || reply.endless || says_length {
            // It hangs up after a whole answer, and a moment late: whoever asks again on this connection finds nobody.
            if reply.cut.is_some_and(|cut| cut >= reply.body.len()) {
                std::thread::sleep(Duration::from_millis(60));
            }
            return Ok(());
        }
    }
}
