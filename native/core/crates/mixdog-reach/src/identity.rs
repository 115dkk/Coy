//! This PC's key: made at first use and kept in the core's secret store alone.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mixdog_reach_wire::SoftwareKey;
use mixdog_secrets::SecretStore;

/// The account of the key in the secret store.
pub const ACCOUNT: &str = "reach.identity";

/// Why there is no key to answer with, which is why no phone can connect.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum IdentityError {
    /// The store did not answer, or what it holds is no key. Another key would lock every phone out, so none is made.
    #[error("{0}")]
    Unavailable(String),
    /// The store has no key although phones are paired with one.
    #[error("the key that the paired phones know is no longer in the secret store")]
    Lost,
}

fn unavailable(error: impl std::fmt::Display) -> IdentityError {
    IdentityError::Unavailable(error.to_string())
}

/// The key of this PC. `has_phones`: phones are paired with it, so it cannot be a first use when there is none.
pub(crate) async fn load_or_make(store: &dyn SecretStore, has_phones: bool) -> Result<SoftwareKey, IdentityError> {
    if let Some(kept) = store.get(ACCOUNT).await.map_err(unavailable)? {
        let der = STANDARD.decode(kept.trim()).map_err(|_| unavailable("the secret store holds something else than a key"))?;
        return SoftwareKey::from_pkcs8(&der).map_err(unavailable);
    }
    if has_phones {
        return Err(IdentityError::Lost);
    }
    let key = SoftwareKey::generate().map_err(unavailable)?;
    let text = STANDARD.encode(key.to_pkcs8());
    store.set(ACCOUNT, &text).await.map_err(unavailable)?;
    // A key that the store forgets would let phones be paired that no later start of the core could answer.
    match store.get(ACCOUNT).await.map_err(unavailable)? {
        Some(kept) if kept.trim() == text => Ok(key),
        _ => Err(unavailable("the secret store did not keep the key")),
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use mixdog_reach_wire::Signer as _;
    use mixdog_secrets::MemoryStore;
    use mixdog_secrets::SecretError;

    use super::*;

    #[tokio::test]
    async fn the_key_is_made_once() {
        let store = MemoryStore::default();
        let first = load_or_make(&store, false).await.unwrap();
        for has_phones in [false, true] {
            assert_eq!(load_or_make(&store, has_phones).await.unwrap().public_key(), first.public_key());
        }
    }

    #[tokio::test]
    async fn no_second_key_is_made_over_one_that_is_lost_or_damaged() {
        let store = MemoryStore::default();
        assert_eq!(load_or_make(&store, true).await.unwrap_err(), IdentityError::Lost);
        assert_eq!(store.get(ACCOUNT).await, Ok(None));
        for damaged in ["", "not base64!", "AAAA"] {
            store.set(ACCOUNT, damaged).await.unwrap();
            assert!(matches!(load_or_make(&store, false).await, Err(IdentityError::Unavailable(_))), "{damaged:?}");
            assert_eq!(store.get(ACCOUNT).await, Ok(Some(damaged.to_owned())), "it is left as it is");
        }
    }

    /// A store that fails to read, or to write, or that forgets.
    #[derive(Clone, Copy, PartialEq)]
    enum Broken {
        Read,
        Write,
        Forgets,
    }

    #[async_trait]
    impl SecretStore for Broken {
        async fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
            if *self == Self::Read { Err(SecretError::new("[keychain] locked")) } else { Ok(None) }
        }

        async fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
            if *self == Self::Forgets { Ok(()) } else { Err(SecretError::new("[keychain] locked")) }
        }

        async fn delete(&self, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn without_the_store_there_is_no_key() {
        assert_eq!(load_or_make(&Broken::Read, false).await.unwrap_err(), IdentityError::Unavailable("[keychain] locked".to_owned()));
        assert_eq!(load_or_make(&Broken::Write, false).await.unwrap_err(), IdentityError::Unavailable("[keychain] locked".to_owned()));
        assert!(matches!(load_or_make(&Broken::Forgets, false).await, Err(IdentityError::Unavailable(_))));
    }
}
