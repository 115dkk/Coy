use mixdog_app_server_client::{ClientError, ErrorData};

/// Why something asked of the core did not happen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PhoneError {
    /// The connection ended while the core had the request, which changes nothing there: it can be asked again.
    #[error("the connection was lost")]
    Lost,
    /// The phone is not connected to this core any more and does not try to be ([`crate::LinkState::Closed`]).
    #[error("the connection is closed")]
    Closed,
    /// The connection ended while the core had the message, and it cannot tell whether it took it. When it did, the conversation has a
    /// row or a waiting message of this name. It is not sent again by itself: the turn could run twice.
    #[error("it is not known whether the core has the message")]
    Unknown { name: String },
    /// The request is answered already, here or on another device, or its turn is over.
    #[error("nothing is asked here any more")]
    NotAsked,
    /// The answer does not fit what is asked.
    #[error("this cannot be answered that way")]
    WrongAnswer,
    /// The core refuses, in its own words; `code` is its name for the reason, when it has one.
    #[error("{message}")]
    Refused { code: Option<String>, message: String },
    /// The core and the phone do not understand each other.
    #[error("the core answered in a way this app does not know: {0}")]
    Protocol(String),
}

impl From<ClientError> for PhoneError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::ConnectionLost | ClientError::StaleAttachment => Self::Lost,
            ClientError::ClientClosed | ClientError::VersionRefused { .. } => Self::Closed,
            ClientError::OpOutcomeUnknown { op_id, .. } => Self::Unknown { name: op_id },
            ClientError::Rpc(body) => match ErrorData::from_body(&body) {
                Some(ErrorData::DomainError { code, message, .. }) => Self::Refused { code, message: message.unwrap_or(body.message) },
                data => Self::Refused { code: data.map(|data| data.reason()), message: body.message },
            },
            other => Self::Protocol(other.to_string()),
        }
    }
}
