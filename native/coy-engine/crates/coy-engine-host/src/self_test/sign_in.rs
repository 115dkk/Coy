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

fn asked(server: &Server, data: &Data, what: &str, deadline: Instant) -> Probe<Value> {
    if Instant::now() >= deadline {
        return Err("sign-in guest deadline");
    }
    let profile = data.folders(Shows::Here).profile();
    let guest = Process::start(Part::Here, &format!("{}/?{what}", server.origin), &profile, None)?;
    answer_from(guest, what, deadline)
}

/// An engine that says it has written must not get a chance to write at shutdown instead.
fn answer_from(mut guest: Process, what: &str, deadline: Instant) -> Probe<Value> {
    guest.deadline = Some(deadline);
    let remaining = || deadline.saturating_duration_since(Instant::now());
    while Instant::now() < deadline {
        match guest.messages.recv_timeout(remaining()) {
            Ok(message) if message[what].is_object() => {
                guest.finish(deadline, message["kept"] == true)?;
                return Ok(message[what].clone());
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("no answer"),
            Err(RecvTimeoutError::Timeout) => break,
        }
    }
    Err("sign-in guest deadline")
}

/// The guest's part. None for an address that asks for something else.
pub fn guest(engine: &mut impl Engine, url: &Url) -> Option<Result<(), EngineError>> {
    let until = Instant::now() + Duration::from_secs(20);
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
    loop {
        engine.turn();
        if let Some(answer) = answer.take() {
            return Some(answer.and_then(|answer| {
                if engine.keeps_at_once() {
                    emit(json!({what:answer, "kept":true}));
                    // The parent must kill us. A clean exit here could hide a missing write.
                    std::thread::sleep(until.saturating_duration_since(Instant::now()));
                    return Err(failed("the guest was not killed"));
                }
                emit(json!({what:answer}));
                Ok(())
            }));
        }
        if engine.ended().is_some() || Instant::now() >= until {
            return Some(Err(failed("the engine did not answer")));
        }
        std::thread::sleep(until.saturating_duration_since(Instant::now()).min(Duration::from_millis(10)));
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::tests::StandIn;

    #[test]
    fn only_a_guest_that_keeps_at_once_is_killed_after_its_answer() {
        const ROLE: &str = "COY_TEST_SIGN_IN_GUEST";
        if let Ok(role) = std::env::var(ROLE) {
            let (what, kept) = role.split_once(':').unwrap();
            let mut engine = StandIn::new(Shows::Web);
            engine.kept = kept == "true";
            // The test runner may have left its own line unfinished.
            emit(json!({}));
            let url = Url::parse(&format!("https://one.test/?{what}")).unwrap();
            guest(&mut engine, &url).unwrap().unwrap();
            assert!(!engine.keeps_at_once());
            return;
        }
        for kept in [false, true] {
            for (what, expected) in [(PUT, json!({"put":1})), (FORGET, json!({}))] {
                let mut command = Command::new(std::env::current_exe().unwrap());
                command.args(["--exact", std::thread::current().name().unwrap(), "--nocapture"]).env(ROLE, format!("{what}:{kept}"));
                let child = Process::spawn(command, String::new()).unwrap();
                let deadline = Instant::now() + Duration::from_secs(10);
                assert_eq!(answer_from(child, what, deadline), Ok(expected));
            }
        }
    }
}
