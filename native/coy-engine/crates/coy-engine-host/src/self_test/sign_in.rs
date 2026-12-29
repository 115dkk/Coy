//! A sign-in that is put into an engine without a page lasts, and so does its end (docs/adr/0057): a guest takes a cookie and ends, the next one
//! shows the site with it, another one forgets the site, and the one after that shows it without, and without what its page had stored. An engine of
//! the core's is asked the same.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coy_page_link::Shows;
use serde_json::{Value, json};
use url::Url;

use super::Probe;
use super::child::{Data, Process, Session};
use super::fixture::Server;
use super::metrics::emit;
use super::reach::Part;
use crate::{Cookie, Engine, EngineError, SameSite};

const PUT: &str = "signIn";
const FORGET: &str = "signOut";
const COOKIE: &str = "signIn=yes";

pub(super) fn run(deadline: Instant) -> (bool, Value) {
    let seen = Data::create().and_then(|data| {
        // Its own, for the page of an earlier step may still be there and report to the other.
        let server = &Server::start().map_err(|_| "fixture unavailable")?;
        // The cookies and the storage that the page finds.
        let shows = |run| -> Probe<(bool, bool)> {
            let mut session = Session::new(server, &data, deadline);
            session.launch(run)?;
            session.wait(35, |s| s.reports.iter().any(|report| report.starts_with("localStorage ")))?;
            let signed_in = session.reports.iter().filter_map(|report| report.strip_prefix("cookie ")).any(|all| all.split("; ").any(|one| one == COOKIE));
            let stored = session.reports.iter().any(|report| report == "localStorage saved");
            session.close()?;
            Ok((signed_in, stored))
        };
        let put = asked(server, &data, PUT, deadline)?;
        // In its first run the page stores something itself, and in the fourth it only looks.
        let with = shows(1)?;
        let forgotten = asked(server, &data, FORGET, deadline)?;
        Ok((put, with, forgotten, shows(4)?))
    });
    match seen {
        Ok((put, with, forgotten, without)) => {
            let ok = put == json!({"put":1}) && with == (true, true) && forgotten == json!({}) && without == (false, false);
            let said = |(cookie, storage)| json!({"cookie":cookie,"storage":storage});
            (ok, json!({"asked":put,"after":said(with),"forgotten":forgotten,"at_last":said(without)}))
        }
        Err(error) => (false, json!({"error":error})),
    }
}

/// Starts a guest for this alone. It has to end well by itself, or nothing is written.
fn asked(server: &Server, data: &Data, what: &str, deadline: Instant) -> Probe<Value> {
    let profile = data.folders(Shows::Here).profile();
    let mut guest = Process::start(Part::Here, &format!("{}/?{what}", server.origin), &profile, None)?;
    let mut answer = None;
    loop {
        match guest.messages.recv_timeout(Duration::from_millis(50)) {
            Ok(message) if message[what].is_object() => answer = Some(message[what].clone()),
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(10)),
            _ => {}
        }
        match guest.ended_well()? {
            Some(true) => return answer.or_else(|| guest.messages.try_iter().find_map(|message| Some(message.get(what)?.clone()))).ok_or("no answer"),
            Some(false) => return Err("the guest did not end well"),
            None if Instant::now() >= deadline => return Err("sign-in guest deadline"),
            None => {}
        }
    }
}

/// The guest's part. None for an address that asks for something else.
pub fn guest(engine: &mut impl Engine, url: &Url) -> Option<Result<(), EngineError>> {
    let failed = |what: &str| EngineError(what.into());
    let answer: Rc<Cell<Option<Result<Value, EngineError>>>> = Rc::default();
    let told = answer.clone();
    let what = match url.query()? {
        PUT => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
            let cookie = Cookie {
                url: url.join("/").ok()?,
                name: "signIn".into(),
                value: "yes".into(),
                domain: None,
                path: "/".into(),
                expires: i64::try_from(now).ok()? + 3_600_000,
                // The site of the test has no encrypted connection, and its script reads the cookie.
                secure: false,
                http_only: false,
                same_site: Some(SameSite::Lax),
            };
            engine.put(vec![cookie], Box::new(move |put| told.set(Some(put.map(|put| json!({"put":put}))))));
            PUT
        }
        FORGET => {
            engine.forget(url.host_str()?, Box::new(move |forgotten| told.set(Some(forgotten.map(|()| json!({}))))));
            FORGET
        }
        _ => return None,
    };
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        engine.turn();
        if let Some(answer) = answer.take() {
            return Some(answer.map(|answer| emit(json!({what:answer}))));
        }
        if engine.ended().is_some() || Instant::now() >= until {
            return Some(Err(failed("the engine did not answer")));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
