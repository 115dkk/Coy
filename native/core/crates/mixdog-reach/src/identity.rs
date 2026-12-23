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
    let kept = match store.get(ACCOUNT).await {
        Ok(kept) => kept,
        // A computer without a keyring (a server, WSL) and without the private file that stands in for one: the first use makes that file. With
        // phones paired the key was kept somewhere, and a keyring that is only missing now may be back later.
        Err(error) if error.no_provider && !has_phones => None,
        Err(error) => return Err(unavailable(error)),
    };
    if let Some(kept) = kept {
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

    /// A computer without a keyring: reading says so until the private file is there.
    #[derive(Default)]
    struct NoKeyring(MemoryStore);

    #[async_trait]
    impl SecretStore for NoKeyring {
        async fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
            match self.0.get(account).await? {
                None => Err(SecretError { no_provider: true, ..SecretError::new("[keychain] no provider") }),
                kept => Ok(kept),
            }
        }

        async fn set(&self, account: &str, value: &str) -> Result<(), SecretError> {
            self.0.set(account, value).await
        }

        async fn delete(&self, account: &str) -> Result<(), SecretError> {
            self.0.delete(account).await
        }
    }

    #[tokio::test]
    async fn a_computer_without_a_keyring_keeps_the_key_in_the_private_file() {
        let store = NoKeyring::default();
        let first = load_or_make(&store, false).await.unwrap();
        assert_eq!(load_or_make(&store, true).await.unwrap().public_key(), first.public_key());
        store.delete(ACCOUNT).await.unwrap();
        assert!(matches!(load_or_make(&store, true).await, Err(IdentityError::Unavailable(_))), "phones know a key: no other is made");
        assert_eq!(store.0.get(ACCOUNT).await, Ok(None));
    }

    #[tokio::test]
    async fn without_the_store_there_is_no_key() {
        assert_eq!(load_or_make(&Broken::Read, false).await.unwrap_err(), IdentityError::Unavailable("[keychain] locked".to_owned()));
        assert_eq!(load_or_make(&Broken::Write, false).await.unwrap_err(), IdentityError::Unavailable("[keychain] locked".to_owned()));
        assert!(matches!(load_or_make(&Broken::Forgets, false).await, Err(IdentityError::Unavailable(_))));
    }
}
