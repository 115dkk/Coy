//! Reads of sessions that leave the ordinary list and its place alone.

use coy_presentation::listing::SessionIndex;
use mixdog_app_protocol::v2::thread::ThreadListResponse;
use mixdog_app_server_client::{CallOptions, ClientError, Json, ProtocolClientExt, engine::Client};
use mixdog_protocol::ThreadSummary;
use serde::Deserialize;
use serde_json::json;
use unicode_normalization::UnicodeNormalization;

use std::collections::{HashMap, HashSet};

use super::{Connection, PAGE, READ, lock};
use crate::sessions::{SessionList, is_persons};
use crate::{Found, FoundSession, Passage, PhoneError};

/// How many sessions a call reads for whoever needs them all. The core ends a page early that would grow too large.
const MANY: usize = 200;

impl Connection {
    /// The person's sessions as they come from the core, the newest first, archived ones among them: to be read to the end by whoever looks
    /// for one of them by its title, of which the ordinary list holds only the first.
    pub async fn all_sessions(&self, after: Option<&str>) -> Result<Found, PhoneError> {
        let client = self.inner.client().await?;
        let mut next = after.map(str::to_owned);
        loop {
            let mut params = json!({ "limit": MANY });
            if let Some(cursor) = &next {
                params["cursor"] = json!(cursor);
            }
            let page: ThreadListResponse = read(&client, "thread/list", params).await?;
            next = page.next_cursor.filter(|cursor| !cursor.is_empty() && next.as_ref() != Some(cursor));
            let sessions: Vec<_> = page.data.iter().filter(|summary| is_persons(summary)).map(FoundSession::of).collect();
            if next.is_none() || !sessions.is_empty() {
                return Ok(Found { sessions, next });
            }
        }
    }

    /// Archived sessions, the newest first.
    pub async fn archived_sessions(&self, after: Option<&str>) -> Result<Found, PhoneError> {
        let client = self.inner.client().await?;
        let mut index = SessionIndex::default();
        let mut next = after.map(str::to_owned);
        loop {
            let mut params = json!({ "archived": true, "limit": READ });
            if let Some(cursor) = &next {
                params["cursor"] = json!(cursor);
            }
            let page: ThreadListResponse = read(&client, "thread/list", params).await?;
            for summary in page.data {
                index.upsert(summary);
            }
            next = page.next_cursor.filter(|cursor| !cursor.is_empty() && next.as_ref() != Some(cursor));
            let archived = index.archived();
            if next.is_none() || archived.len() >= PAGE {
                return Ok(Found { sessions: archived.into_iter().map(FoundSession::of).collect(), next });
            }
        }
    }

    /// Sessions in which this was said, archived ones among them, in the order of the core.
    pub async fn search(&self, words: &str) -> Result<Vec<FoundSession>, PhoneError> {
        let query: String = words.trim().nfc().collect();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let client = self.inner.client().await?;
        let answer: Json = read(&client, "thread/search", json!({ "query": query })).await?;
        let hits = answer.as_array().ok_or_else(cannot_search)?;
        let mut matches = Matches::of(hits, &lock(&self.inner.list));
        matches.complete(&client).await?;
        Ok(matches.in_order(hits))
    }
}

#[derive(Default)]
struct Matches<'a> {
    known: HashMap<String, FoundSession>,
    missing: HashSet<&'a str>,
    next: Option<String>,
}

fn id_of(hit: &Json) -> Option<&str> {
    hit["sessionId"].as_str().filter(|id| !id.is_empty())
}

impl<'a> Matches<'a> {
    fn of(hits: &'a [Json], list: &SessionList) -> Self {
        let mut found = Self { next: list.cursor(), ..Self::default() };
        for hit in hits {
            let Some(id) = id_of(hit) else { continue };
            let given = ThreadSummary::deserialize(&hit["thread"]).ok().filter(|thread| thread.id.as_str() == id);
            if let Some(summary) = given.as_ref().or_else(|| list.get(id)) {
                found.keep(summary);
            } else {
                found.missing.insert(id);
            }
        }
        found
    }

    fn keep(&mut self, summary: &ThreadSummary) {
        if is_persons(summary) {
            self.known.insert(summary.id.to_string(), FoundSession::of(summary));
        }
    }

    async fn complete(&mut self, client: &Client) -> Result<(), PhoneError> {
        // One unfiltered page can answer several hits, archived or not. Do not walk the catalog for a lone hit.
        while self.missing.len() > 1
            && let Some(cursor) = self.next.take()
        {
            let params = json!({ "limit": 1000, "cursor": cursor });
            let page: ThreadListResponse = read(client, "thread/list", params).await?;
            self.next = page.next_cursor.filter(|next| !next.is_empty() && next != &cursor);
            let before = self.missing.len();
            for summary in page.data {
                if self.missing.remove(summary.id.as_str()) {
                    self.keep(&summary);
                }
            }
            if self.missing.len() == before {
                break;
            }
        }
        for id in std::mem::take(&mut self.missing) {
            match read_session(client, id).await {
                Ok(summary) => self.keep(&summary),
                Err(PhoneError::Refused { code: Some(code), .. }) if code == "threadNotFound" => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn in_order(mut self, hits: &[Json]) -> Vec<FoundSession> {
        hits.iter()
            .filter_map(|hit| {
                let mut session = self.known.remove(id_of(hit)?)?;
                session.passage = passage(hit);
                Some(session)
            })
            .collect()
    }
}

pub(super) fn cannot_search() -> PhoneError {
    PhoneError::Refused { code: Some("searchUnavailable".into()), message: "The core cannot search right now.".into() }
}

pub(super) async fn read_session(client: &Client, id: &str) -> Result<ThreadSummary, PhoneError> {
    // Without a window the core would send the whole conversation with the summary.
    #[derive(Deserialize)]
    struct Read {
        thread: ThreadSummary,
    }
    let params = json!({ "threadId": id, "window": { "lastItems": 1 } });
    let read: Read = read(client, "thread/read", params).await?;
    Ok(read.thread)
}

pub(super) async fn read<T: serde::de::DeserializeOwned>(client: &Client, method: &str, params: Json) -> Result<T, PhoneError> {
    loop {
        match client.call_typed(method, &params, CallOptions::default()).await {
            Err(ClientError::ConnectionLost) => continue,
            answer => return Ok(answer?),
        }
    }
}

fn passage(hit: &Json) -> Option<Passage> {
    let snippet = hit["snippet"].as_str()?;
    let mut text = String::new();
    // Keep the stars inside code, as the desktop does.
    for (at, part) in snippet.split('`').enumerate() {
        if at % 2 == 1 { text.push_str(part) } else { text.push_str(&part.replace("**", "")) }
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| Passage { text, by_person: hit["role"] == "user" })
}
