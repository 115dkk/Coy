//! Keeps the transfers going: hears from the core how things stand, tells it what the person wants, makes the connections, and makes them
//! again. Nothing here waits for a file or for an answer: whoever does is a task or a thread of its own and sends a [`Message`].

use std::sync::Arc;
use std::time::Duration;

use mixdog_app_protocol::error::ErrorData;
use mixdog_app_server_client::{CallOptions, ClientError, ClientEvent, ConnectionStatus, Json, ProtocolClient, engine::Client};
use mixdog_parcel::{Ended, Facts, Landed, OfferId, Why};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::carry::{Seat, carry};
use super::notes::Sending;
use super::table::{Heard, Work};
use super::{FileFailure, Seen, Shared, Wish, now_ms, on_a_thread};

/// How long the end waits for the transfers. An app that is ended has five seconds.
const LETTING_GO: Duration = Duration::from_secs(4);

/// Between two lists for whoever watches. With a thousand photos each takes its time, and nobody sees more of them than that.
const SHOW_AFTER: Duration = Duration::from_millis(50);

/// Between two questions for the list, when the core answers the first with an error.
const LIST_AGAIN: Duration = Duration::from_secs(5);

enum Message {
    /// What the core has, and the last news before it was asked.
    List(Result<List, ClientError>, u64),
    /// Somebody looked at a file that is to be sent. `None` when it cannot be read.
    Looked(OfferId, Option<Facts>),
    /// The same just before it is offered, which goes on.
    Renewed(OfferId, Facts),
    Offered(OfferId, Heard, u64),
    Told(OfferId, u64, Heard, u64),
    /// What the notes say now of a file nobody here knows.
    Found(OfferId, Option<Sending>),
    /// A connection for a file ended, or was never made.
    Ended(OfferId, Result<Option<Landed>, Ended>),
    /// These were thrown away, and may be forgotten.
    Tidied(Vec<OfferId>),
}

/// The transfers that read, and the ids of those that do not: a later core has states this phone has no word for.
struct List {
    transfers: Vec<Seen>,
    odd: Vec<OfferId>,
}

impl List {
    /// An answer that is no list says nothing, least of all that there are no files.
    fn read(answer: Json) -> Result<Self, ClientError> {
        #[derive(Deserialize)]
        struct Answer {
            transfers: Vec<Json>,
        }
        let Answer { transfers } = Answer::deserialize(answer).map_err(|error| ClientError::ProtocolViolation(error.to_string()))?;
        let mut list = Self { transfers: Vec::new(), odd: Vec::new() };
        for transfer in transfers {
            let id: Option<OfferId> = transfer["id"].as_str().and_then(|id| id.parse().ok());
            match serde_json::from_value(transfer) {
                Ok(transfer) => list.transfers.push(transfer),
                Err(_) => list.odd.extend(id),
            }
        }
        Ok(list)
    }
}

struct Keeper {
    shared: Arc<Shared>,
    tell: mpsc::UnboundedSender<Message>,
    /// Once the first connection stood.
    client: Option<Arc<Client>>,
    list_at: Option<Instant>,
    /// A shelf is throwing something away, and there may be more by now.
    is_tidying: bool,
    is_behind: bool,
    /// The whole list has come since the last time.
    is_whole: bool,
    /// When whoever watches may hear again, and whether there may be something to hear.
    show_at: Instant,
    is_shown: bool,
}

pub(super) async fn keep(shared: Arc<Shared>) {
    let (tell, mut told) = mpsc::unbounded_channel();
    let (is_tidying, is_behind, is_whole, show_at) = (false, false, false, Instant::now());
    let mut keeper = Keeper { shared: shared.clone(), tell, client: None, list_at: None, is_tidying, is_behind, is_whole, show_at, is_shown: true };
    let mut network = shared.pinned.network();
    let mut connecting = std::pin::pin!(shared.inner.client());
    let mut events: Option<broadcast::Receiver<ClientEvent>> = None;
    loop {
        keeper.look();
        if shared.with(|table| table.is_closing) {
            break;
        }
        let show_at = (!keeper.is_shown).then_some(keeper.show_at);
        let look = shared.with(|table| table.next_look()).into_iter().chain(keeper.list_at).chain(show_at).min();
        tokio::select! {
            // What the core said before it answered comes first.
            biased;
            event = async { events.as_mut().expect("guarded").recv().await }, if events.is_some() => keeper.happened(event),
            client = &mut connecting, if keeper.client.is_none() => match client {
                Ok(client) => {
                    events = Some(client.events());
                    keeper.client = Some(client);
                    keeper.read_list();
                }
                // It is over, and only a new connection connects again.
                Err(_) => shared.with(|table| table.close()),
            },
            Some(message) = told.recv() => keeper.heard(message),
            Ok(()) = network.changed() => shared.with(|table| table.is_elsewhere()),
            () = shared.wake.notified() => {}
            () = tokio::time::sleep_until(look.unwrap_or_else(Instant::now)), if look.is_some() => {}
        }
    }
    // The lines are cut; each transfer writes down what it has, if its shelf lets it.
    let letting_go = async {
        while shared.with(|table| {
            table.close();
            table.is_at_work()
        }) && let Some(message) = told.recv().await
        {
            keeper.heard(message);
        }
    };
    let _ = tokio::time::timeout(LETTING_GO, letting_go).await;
    shared.scribe.is_done().await;
}

impl Keeper {
    fn happened(&mut self, event: Result<ClientEvent, RecvError>) {
        #[derive(Deserialize)]
        struct News {
            transfer: Seen,
        }
        match event {
            Ok(ClientEvent::Notification(news)) if news.method == "files/changed" => {
                // One that does not read is of a later core's kind, and nothing this phone could do anything about.
                if let Some(News { transfer }) = news.params.and_then(|params| News::deserialize(params).ok()) {
                    self.shared.with(|table| table.hear(transfer));
                }
            }
            Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) => {
                self.shared.with(|table| table.is_elsewhere());
                self.read_list();
            }
            Ok(ClientEvent::Status(ConnectionStatus::Reconnecting { .. })) => self.shared.with(|table| table.is_current = false),
            Err(RecvError::Lagged(_)) => self.read_list(),
            Ok(ClientEvent::Status(ConnectionStatus::Closed { .. })) | Err(RecvError::Closed) => self.shared.with(|table| table.close()),
            Ok(_) => {}
        }
    }

    fn heard(&mut self, message: Message) {
        let mut asks_again = false;
        match message {
            Message::List(Ok(list), since) => {
                self.shared.with(|table| {
                    table.hear_all(list.transfers, list.odd, since, now_ms());
                    table.is_untidy = true;
                });
                self.is_whole = true;
            }
            Message::List(Err(ClientError::Rpc(body)), _) if body.code == METHOD_NOT_FOUND => self.shared.with(|table| table.is_too_old()),
            // It is asked again when the connection is back.
            Message::List(Err(ClientError::ConnectionLost | ClientError::ClientClosed), _) => {}
            Message::List(Err(_), _) => self.list_at = Some(Instant::now() + LIST_AGAIN),
            Message::Looked(id, facts) => self.shared.with(|table| table.looked(id, facts)),
            Message::Renewed(id, facts) => self.shared.with(|table| table.renewed(id, facts)),
            Message::Offered(id, heard, since) => asks_again = self.shared.with(|table| table.offered(id, heard, since)),
            Message::Told(id, nth, heard, since) => asks_again = self.shared.with(|table| table.told(id, nth, heard, since)),
            Message::Found(id, noted) => self.shared.with(|table| table.found(id, noted)),
            Message::Ended(id, outcome) => self.shared.with(|table| {
                let why = outcome.as_ref().err().and_then(FileFailure::of);
                // A cancel says it over the bytes' own line, and there is nothing left here to throw away.
                if outcome.as_ref().is_err_and(|ended| ended.why() == Some(Why::Cancelled)) {
                    table.thrown_away(&id);
                }
                table.ended(id, outcome.ok().flatten(), why);
            }),
            Message::Tidied(gone) => {
                self.is_tidying = false;
                let is_behind = std::mem::take(&mut self.is_behind);
                self.shared.with(|table| {
                    table.forget(gone);
                    table.is_untidy |= is_behind;
                });
            }
        }
        if asks_again {
            self.read_list();
        }
    }

    /// Does everything there is to do now.
    fn look(&mut self) {
        let shared = self.shared.clone();
        if self.list_at.is_some_and(|at| at <= Instant::now()) {
            self.read_list();
        }
        shared.with(|table| {
            if table.is_old {
                table.is_too_old();
            }
            table.cut_the_stale();
            table.steer();
        });
        self.tidy();
        self.obey();
        self.dial();
        self.send();
        self.ask();
        self.is_shown = self.show_at <= Instant::now();
        if self.is_shown {
            let list = shared.with(|table| table.show());
            shared.list.send_if_modified(|last| {
                let changed = *last != list;
                *last = list;
                changed
            });
            self.show_at = Instant::now() + SHOW_AFTER;
        }
    }

    /// Reads the list beside everything else.
    fn read_list(&mut self) {
        self.list_at = None;
        let Some(client) = self.client.clone() else { return };
        let (tell, since) = (self.tell.clone(), self.shared.with(|table| table.heard));
        tokio::spawn(async move {
            let answer = client.call_raw("files/list", json!({}), CallOptions::default()).await;
            let _ = tell.send(Message::List(answer.and_then(List::read), since));
        });
    }

    /// Throws away what nobody goes on with. A shelf may take its time for that, or never answer.
    fn tidy(&mut self) {
        let is_whole = self.is_whole;
        let over = self.shared.with(|table| {
            if !std::mem::take(&mut table.is_untidy) {
                return Vec::new();
            }
            let (over, forgotten) = table.leftovers(is_whole);
            table.forget(forgotten);
            over
        });
        if self.is_tidying || over.is_empty() {
            self.is_behind |= !over.is_empty();
            return;
        }
        (self.is_tidying, self.is_whole) = (true, false);
        let (shelf, tell) = (self.shared.shelf.clone(), self.tell.clone());
        tokio::spawn(async move {
            let thrown = on_a_thread(move || {
                Ok(over.iter().filter(|offer| shelf.store(offer).and_then(|mut store| store.discard()).is_ok()).map(|offer| offer.id).collect())
            });
            let thrown: Vec<OfferId> = thrown.await.unwrap_or_default();
            let _ = tell.send(Message::Tidied(thrown));
        });
    }

    /// Lets go of the lines that are not allowed any more. The app is asked without the table in hand: it may call back.
    fn obey(&self) {
        let forbidden = self.shared.with(|table| table.at_work()).into_iter().filter(|(_, shown)| !(self.shared.carries)(shown));
        for (id, _) in forbidden {
            self.shared.with(|table| table.cut(&id));
        }
    }

    /// Makes the connections that are due.
    fn dial(&self) {
        for due in self.shared.with(|table| table.due()) {
            let is_word = matches!(due.work, Work::TellOfLanding | Work::GiveUp(_));
            // That a file is here the core may always hear.
            if !matches!(due.work, Work::TellOfLanding) && !(self.shared.carries)(&due.shown) {
                continue;
            }
            let (tell, id) = (self.tell.clone(), due.id);
            if matches!(due.work, Work::GiveUp(FileFailure::UnknownOffer)) && self.shared.with(|table| table.searches(&id)) {
                let (shared, notes) = (self.shared.clone(), self.shared.notes.clone());
                tokio::spawn(async move {
                    // What was just taken back must not be found there.
                    shared.scribe.is_done().await;
                    let noted = on_a_thread(move || Ok(notes.read()?.sends.remove(&id))).await;
                    let _ = tell.send(Message::Found(id, noted.ok().flatten()));
                });
                continue;
            }
            let is_small = is_word || due.shown.size <= super::table::SMALL;
            let Some((control, progress, cut)) = self.shared.with(|table| table.sit(&id, is_small)) else { continue };
            let (shared, seat) = (self.shared.clone(), Seat { id, way: due.way, work: due.work, control, progress, cut });
            tokio::spawn(async move {
                let outcome = carry(&shared, seat).await;
                let _ = tell.send(Message::Ended(id, outcome));
            });
        }
    }

    /// Looks at the files that are to be sent, and offers them.
    fn send(&self) {
        for (id, source) in self.shared.with(|table| table.next_looks()) {
            let (shared, tell) = (self.shared.clone(), self.tell.clone());
            tokio::spawn(async move {
                let _ = tell.send(Message::Looked(id, shared.look_at(source).await));
            });
        }
        let Some(client) = &self.client else { return };
        for (id, mut sending, is_fresh) in self.shared.with(|table| table.next_offers()) {
            let (shared, tell, client) = (self.shared.clone(), self.tell.clone(), client.clone());
            tokio::spawn(async move {
                if !is_fresh {
                    // It may have waited for days, and what is offered is what is there now.
                    let Some(facts) = shared.look_at(sending.source.clone()).await else {
                        return drop(tell.send(Message::Looked(id, None)));
                    };
                    let _ = tell.send(Message::Renewed(id, facts.clone()));
                    sending.facts = Some(facts);
                }
                // Before the core hears of it, so that nobody asks where a file comes from that the core knows.
                shared.scribe.is_done().await;
                let since = shared.with(|table| table.heard);
                let answer = client.call_raw("files/offer", offer_of(id, &sending), CallOptions::default()).await;
                let _ = tell.send(Message::Offered(id, heard(answer), since));
            });
        }
    }

    /// Tells the core what the person wants.
    fn ask(&self) {
        let Some(client) = &self.client else { return };
        for (id, wish, nth) in self.shared.with(|table| table.next_wishes()) {
            let (method, params) = match wish {
                Wish::Accept => ("files/answer", json!({ "id": id, "accept": true })),
                Wish::Refuse => ("files/answer", json!({ "id": id, "accept": false })),
                Wish::Pause => ("files/pause", json!({ "id": id })),
                Wish::Resume => ("files/resume", json!({ "id": id })),
                Wish::Cancel => ("files/cancel", json!({ "id": id })),
            };
            let (tell, client, since) = (self.tell.clone(), client.clone(), self.shared.with(|table| table.heard));
            tokio::spawn(async move {
                let answer = client.call_raw(method, params, CallOptions::default()).await;
                let _ = tell.send(Message::Told(id, nth, heard(answer), since));
            });
        }
    }
}

fn offer_of(id: OfferId, sending: &Sending) -> Json {
    let mut params = json!({ "id": id, "name": sending.name });
    if let Some(facts) = &sending.facts {
        (params["size"], params["stamp"]) = (json!(facts.size), json!(facts.stamp));
    }
    if let Some(note) = &sending.note {
        params["note"] = json!(note);
    }
    if let Some(session) = &sending.session {
        params["threadId"] = json!(session);
    }
    params
}

const METHOD_NOT_FOUND: i64 = -32601;

/// What the answer to a `files/` call means. All of them are safe to ask again.
fn heard(answer: Result<Json, ClientError>) -> Heard {
    #[derive(Deserialize)]
    struct News {
        transfer: Seen,
    }
    let body = match answer {
        Ok(answer) => return News::deserialize(answer).map_or(Heard::No(FileFailure::Protocol), |news| Heard::Yes(Box::new(news.transfer))),
        Err(ClientError::Rpc(body)) => body,
        Err(ClientError::UnknownMethod(_)) => return Heard::No(FileFailure::TooOld),
        Err(_) => return Heard::Lost,
    };
    match ErrorData::from_body(&body) {
        Some(ErrorData::DomainError { domain, code: Some(code), .. }) if domain == "files" => match &*code {
            "tooMany" => Heard::Full,
            "noSuchTransfer" => Heard::Unknown,
            "stopping" | "storage" => Heard::NotNow,
            "noSpace" => Heard::No(FileFailure::NoSpace),
            "noSuchSession" | "sessionArchived" => Heard::No(FileFailure::NoSession),
            "noDownloads" => Heard::No(FileFailure::NoDownloads),
            "unwritable" => Heard::No(FileFailure::Unwritable),
            _ => Heard::No(FileFailure::Refused),
        },
        Some(ErrorData::InvalidParams { .. }) => Heard::No(FileFailure::Refused),
        _ if body.code == METHOD_NOT_FOUND => Heard::No(FileFailure::TooOld),
        _ => Heard::NotNow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_is_no_list_is_not_an_empty_one() {
        assert!(List::read(json!({})).is_err() && List::read(json!(null)).is_err());
        let list = List::read(json!({ "transfers": [{ "id": "00".repeat(16), "state": "teleported" }, 5] })).unwrap();
        assert_eq!((list.transfers.len(), list.odd.len()), (0, 1));
    }
}
