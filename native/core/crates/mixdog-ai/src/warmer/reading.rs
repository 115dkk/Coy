//! The quota reading a refresh of a resting conversation is judged on. The account gate lets nothing out without a reading of
//! the last hour, and a conversation that rests sends nothing that would bring one: an hour's entry would be refreshed once
//! and never again. So the reading is taken anew first; the usage endpoint costs no model tokens, and the gate judges as
//! strictly as before.

use super::gate::{AccountGate, GateTarget};
use crate::accounts::ACCOUNT_PROVIDERS;
use crate::accounts::policy::quota_reading_fresh;

/// The account a provider without a roster is read under.
const SINGLE_ACCOUNT: &str = "default";

impl AccountGate {
    /// Takes the reading of `target`'s account anew when the one on record is too old to say anything.
    pub async fn read_anew(&self, target: &GateTarget) {
        if !ACCOUNT_PROVIDERS.contains(&target.provider.as_str()) || !self.scope.plan_meters_apply(&target.provider).await {
            return;
        }
        let Ok(pool) = self.store.pool(&target.provider).await else { return };
        let (account, checked_at) = if pool.accounts.is_empty() {
            (SINGLE_ACCOUNT, self.snapshots.cached(&target.provider).await.map_or(0, |(_, at)| at))
        } else {
            let read = pool.account(&target.account_id).and_then(|row| row.usage.as_ref()).map_or(0, |usage| usage.checked_at);
            (target.account_id.as_str(), read)
        };
        if !quota_reading_fresh(checked_at, (self.now_ms)()) && !account.is_empty() {
            self.rotation.measure(&target.provider, account).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;

    use super::super::gate::{HostSeams, OwnServices, ProviderSwitch, QuotaResumes, UsageSnapshots};
    use super::*;
    use crate::accounts::rotation::{AccountRotation, UsageProbe};
    use crate::accounts::{AccountStore, QuotaWindowInput, Window};
    use crate::admission::{Admission, LaneSettings};
    use crate::oauth::CredentialIo;
    use crate::oauth::pace::SystemPace;

    const PROVIDER: &str = "anthropic-oauth";
    const ACCOUNT: &str = "11111111-1111-4111-8111-111111111111";
    const HOUR: i64 = 3_600_000;

    fn window(used_pct: f64) -> Vec<QuotaWindowInput> {
        vec![QuotaWindowInput { label: "5H".into(), used_pct: Some(used_pct), reset_at: Some(4_000_000_000_000), ..QuotaWindowInput::default() }]
    }

    /// The usage endpoint: what it says now, and how often it was asked.
    struct Endpoint {
        store: AccountStore,
        used: f64,
        asked: Mutex<usize>,
    }
    #[async_trait]
    impl UsageProbe for Endpoint {
        async fn measure(&self, provider: &str, account_id: &str, _: bool) {
            *self.asked.lock().unwrap() += 1;
            self.store.record_usage(provider, account_id, window(self.used)).await.unwrap();
        }
    }

    struct Open;
    impl ProviderSwitch for Open {
        fn available(&self, _: &str) -> bool {
            true
        }
    }
    impl QuotaResumes for Open {
        fn paused(&self, _: &str) -> bool {
            false
        }
    }
    #[async_trait]
    impl UsageSnapshots for Open {
        async fn cached(&self, _: &str) -> Option<(Vec<Window>, i64)> {
            None
        }
    }

    /// A conversation that rested for two hours has no reading of the last hour. The reading is taken anew once, and what it
    /// says decides: room lets the refresh out, a spent window does not.
    #[tokio::test]
    async fn a_resting_conversation_is_judged_on_a_reading_of_now() {
        for (used, blocked) in [(20.0, false), (100.0, true)] {
            let dir = tempfile::tempdir().unwrap();
            let tokens = mixdog_rt::testing::tokens();
            let store = AccountStore::new(dir.path().to_path_buf(), CredentialIo { read: tokens.interactive_io, write: tokens.durability_io });
            store.register(PROVIDER, ACCOUNT, "A", false).await.unwrap();
            store.record_usage(PROVIDER, ACCOUNT, window(20.0)).await.unwrap();
            let endpoint = Arc::new(Endpoint { store: store.clone(), used, asked: Mutex::new(0) });
            let rotation = Arc::new(AccountRotation::new(store.clone(), endpoint.clone(), Arc::new(SystemPace)));
            let seams = HostSeams { switch: Arc::new(Open), resumes: Arc::new(Open), snapshots: Arc::new(Open), scope: Arc::new(OwnServices) };
            let mut gate = AccountGate::new(Arc::new(Admission::new()), Arc::new(|_| LaneSettings::default()), store, rotation, seams);
            let target = GateTarget { provider: PROVIDER.into(), account_id: ACCOUNT.into(), model: "claude-opus-4-7".into(), session_id: "s".into() };

            gate.read_anew(&target).await;
            assert_eq!(*endpoint.asked.lock().unwrap(), 0, "the reading is of the last hour");
            let now = (gate.now_ms)();
            assert_eq!(gate.block_at(&target, now + 2 * HOUR).await.as_deref(), Some("no fresh quota reading"));
            gate.now_ms = Arc::new(move || now + 2 * HOUR);
            gate.read_anew(&target).await;
            assert_eq!(*endpoint.asked.lock().unwrap(), 1);
            assert_eq!(gate.block_at(&target, now).await.is_some(), blocked, "{used} percent used");
        }
    }
}
