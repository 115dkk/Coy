//! Until when the provider holds a conversation's prompt cache, and how that is known (ADR 0026, decision 1): one answer from
//! what the core has on record. The provider's usage proves an entry; without that the lifetime the route declares counts
//! from the last answered request; a route that declares none is unknown, never "for ever".

/// The lifetime of the entry a route's requests write.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lifetime {
    Named(u64),
    /// The provider names none (a subscription route that caches by itself).
    Unnamed,
}

/// A use of the entry that the provider's usage proved: a write or a read of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Entry {
    pub touched_at: i64,
    pub ttl_ms: u64,
}

/// Why an entry that was there is of no use to the next request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GoneWhy {
    /// Its lifetime ran out.
    Expired,
    /// The history was rewritten (a compaction, a rewind, an edit) and not sent since.
    Rewritten,
    /// The next request goes to another provider, model or account.
    Provider,
    Model,
    Account,
}

impl GoneWhy {
    pub fn name(self) -> &'static str {
        match self {
            Self::Expired => "expired",
            Self::Rewritten => "rewritten",
            Self::Provider => "provider",
            Self::Model => "model",
            Self::Account => "account",
        }
    }
}

/// What is on record of a conversation's entry (times in epoch milliseconds).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Facts {
    pub now: i64,
    /// When the conversation's last answered request was sent.
    pub last_send: Option<i64>,
    pub lifetime: Lifetime,
    pub proven: Option<Entry>,
    /// What parts the next request from the entry, whatever its age.
    pub broken: Option<GoneWhy>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Live,
    Gone(GoneWhy),
    /// Something was sent, and nobody says how long it is held.
    Unknown,
    /// Nothing was sent.
    None,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Proof {
    Usage,
    Declared,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status {
    pub state: State,
    /// The end of the lifetime: ahead while the entry lives, behind once it ran out; `None` where nothing says one.
    pub expires_at: Option<i64>,
    pub ttl_ms: Option<u64>,
    /// The last use the end is counted from.
    pub touched_at: Option<i64>,
    pub proof: Proof,
}

pub fn entry_status(facts: &Facts) -> Status {
    // A proven use counts unless a later request was answered that proved nothing: then only the declared lifetime speaks for it.
    let proven = facts.proven.filter(|entry| facts.last_send.is_none_or(|sent| entry.touched_at >= sent));
    let (touched_at, ttl_ms, proof) = match (proven, facts.last_send, facts.lifetime) {
        (Some(entry), _, _) => (Some(entry.touched_at), Some(entry.ttl_ms), Proof::Usage),
        (None, sent, Lifetime::Named(ttl_ms)) => (sent, sent.map(|_| ttl_ms), Proof::Declared),
        (None, sent, Lifetime::Unnamed) => (sent, None, Proof::Declared),
    };
    let expires_at = touched_at.zip(ttl_ms).map(|(at, ttl_ms)| at.saturating_add(i64::try_from(ttl_ms).unwrap_or(i64::MAX)));
    let state = match (touched_at, facts.broken, expires_at) {
        (None, _, _) => State::None,
        // The old tail's end says nothing about a rewritten history or its separately marked front.
        (Some(_), Some(GoneWhy::Rewritten), _) => State::Gone(GoneWhy::Rewritten),
        // What ran out is gone for that reason, whatever else changed since: its end is known.
        (Some(_), _, Some(end)) if facts.now >= end => State::Gone(GoneWhy::Expired),
        (Some(_), Some(why), _) => State::Gone(why),
        (Some(_), None, Some(_)) => State::Live,
        (Some(_), None, None) => State::Unknown,
    };
    Status { state, expires_at, ttl_ms, touched_at, proof }
}

impl Status {
    /// Nothing of the conversation can be read from the cache by its next request, so sending it whole costs the full price.
    pub fn is_gone(&self) -> bool {
        matches!(self.state, State::Gone(_) | State::None)
    }

    /// The whole minutes left, rounded down; `None` unless the entry lives.
    pub fn minutes_left(&self, now: i64) -> Option<i64> {
        self.expires_at.filter(|_| self.state == State::Live).map(|end| (end - now).max(0) / 60_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600_000;

    fn facts() -> Facts {
        Facts { now: 1_000_000, last_send: Some(400_000), lifetime: Lifetime::Named(HOUR), proven: None, broken: None }
    }

    #[test]
    fn a_proven_use_says_the_end_and_the_declared_lifetime_does_without_one() {
        let declared = entry_status(&facts());
        assert_eq!((declared.state, declared.expires_at, declared.proof), (State::Live, Some(4_000_000), Proof::Declared));
        // A refresh is a later use than the last request: the entry lives from it.
        let refreshed = entry_status(&Facts { proven: Some(Entry { touched_at: 900_000, ttl_ms: HOUR }), ..facts() });
        assert_eq!((refreshed.state, refreshed.expires_at, refreshed.touched_at, refreshed.proof), (State::Live, Some(4_500_000), Some(900_000), Proof::Usage));
        assert_eq!(refreshed.minutes_left(900_000), Some(60));
        // A request answered after the proven use, whose own usage proved nothing: the end is what the route declares.
        let later = entry_status(&Facts { proven: Some(Entry { touched_at: 100_000, ttl_ms: 300_000 }), ..facts() });
        assert_eq!((later.state, later.expires_at, later.proof), (State::Live, Some(4_000_000), Proof::Declared));
    }

    #[test]
    fn a_provider_that_names_no_lifetime_is_unknown_and_not_for_ever() {
        let status = entry_status(&Facts { lifetime: Lifetime::Unnamed, ..facts() });
        assert_eq!((status.state, status.expires_at, status.ttl_ms, status.touched_at), (State::Unknown, None, None, Some(400_000)));
        assert!(!status.is_gone(), "nobody knows that it is gone");
        let moved = entry_status(&Facts { lifetime: Lifetime::Unnamed, broken: Some(GoneWhy::Model), ..facts() });
        assert_eq!(moved.state, State::Gone(GoneWhy::Model), "another model has no entry of it all the same");
    }

    #[test]
    fn an_entry_is_gone_since_its_end_or_because_the_next_request_is_another() {
        let expired = entry_status(&Facts { now: 4_000_000, broken: Some(GoneWhy::Model), ..facts() });
        assert_eq!((expired.state, expired.expires_at), (State::Gone(GoneWhy::Expired), Some(4_000_000)));
        assert_eq!(expired.minutes_left(4_000_000), None);
        let rewritten = entry_status(&Facts { now: 4_000_001, broken: Some(GoneWhy::Rewritten), ..facts() });
        assert!(rewritten.is_gone() && rewritten.state == State::Gone(GoneWhy::Rewritten));
        let nothing = entry_status(&Facts { last_send: None, broken: Some(GoneWhy::Model), ..facts() });
        assert_eq!((nothing.state, nothing.expires_at, nothing.touched_at), (State::None, None, None));
        assert!(nothing.is_gone(), "an imported conversation has no entry");
    }
}
