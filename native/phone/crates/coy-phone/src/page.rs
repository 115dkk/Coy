//! The way lives as long as the app keeps this object, or until it ends it.

use std::sync::{Arc, Mutex, PoisonError};

use crate::{CoreConnection, RUNTIME};

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum PageRefusal {
    #[error("nobody")]
    Nobody,
    #[error("own")]
    Own,
    #[error("too-old")]
    TooOld,
    #[error("unreachable")]
    Unreachable,
    #[error("failed")]
    Failed,
}

impl From<coy_phone_core::PageRefusal> for PageRefusal {
    fn from(no: coy_phone_core::PageRefusal) -> Self {
        use coy_phone_core::PageRefusal as No;
        match no {
            No::Nobody => Self::Nobody,
            No::Own => Self::Own,
            No::TooOld => Self::TooOld,
            No::Unreachable => Self::Unreachable,
            No::Failed => Self::Failed,
        }
    }
}

#[derive(uniffi::Object)]
pub struct PageWay(Mutex<Option<coy_phone_core::PageWay>>);

#[uniffi::export]
impl PageWay {
    pub fn port(&self) -> u16 {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(0, |way| way.port())
    }

    pub fn user(&self) -> String {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or_else(String::new, |way| way.user().to_owned())
    }

    pub fn password(&self) -> String {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or_else(String::new, |way| way.password().to_owned())
    }

    pub fn realm(&self) -> String {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or_else(String::new, |way| way.realm().to_owned())
    }

    /// Ends it with everything that goes through it. The generated classes have a `close` of their own.
    pub fn end(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

#[uniffi::export]
impl CoreConnection {
    pub async fn open_page(&self, port: u16) -> Result<Arc<PageWay>, PageRefusal> {
        let connection = self.connection.clone();
        let way = RUNTIME.spawn(async move { connection.open_page(port).await }).await.map_err(|_| PageRefusal::Failed)??;
        Ok(Arc::new(PageWay(Mutex::new(Some(way)))))
    }
}
