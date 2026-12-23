use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use mixdog_reach_wire::Invitation;
use mixdog_reach_wire::pairing::{PairingError as WireError, PhoneCompares, PhoneSide, RefusedReason};
use mixdog_reach_wire::tls::Alpn;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

use super::{Address, Association, ComparisonCode, DialFailure, PhoneDescription, Signer, dial, hosts};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PairingError {
    #[error("not a Coy invitation")]
    Invitation,
    #[error("the invitation expired")]
    Expired,
    #[error("no address answered with the host's key")]
    Unreachable,
    #[error("the person refused the pairing")]
    Refused,
    #[error("another phone took the invitation")]
    Used,
    #[error("the numbers were not confirmed in time")]
    TimedOut,
    #[error("the connection was lost")]
    Lost,
    #[error("the pairing was cancelled")]
    Cancelled,
    #[error("the host speaks another pairing version")]
    Version,
    #[error("the host could not finish pairing")]
    HostFailed,
    #[error("the key did not sign: {0}")]
    Signer(String),
    #[error("the pairing is not at this step")]
    WrongStep,
    #[error("the pairing failed: {0}")]
    Protocol(String),
}

impl From<WireError> for PairingError {
    fn from(error: WireError) -> Self {
        match error {
            WireError::Refused(reason) => match reason {
                RefusedReason::Expired => Self::Expired,
                RefusedReason::Different => Self::Refused,
                RefusedReason::Used => Self::Used,
                RefusedReason::Cancelled => Self::Cancelled,
                RefusedReason::Failed => Self::HostFailed,
                RefusedReason::Version => Self::Version,
            },
            other => Self::Protocol(other.to_string()),
        }
    }
}

struct Waiting {
    opened: dial::Opened,
    compares: PhoneCompares,
    until: Instant,
}

enum Step {
    Start(Arc<dyn Signer>, PhoneDescription),
    Comparing(Box<Waiting>),
    Taken,
}

/// One invitation, one try. Taking the step before awaiting anything keeps two callers from spending it twice.
pub struct Pairing {
    invitation: Invitation,
    step: Mutex<Step>,
    stop: CancellationToken,
}

impl Pairing {
    pub fn begin(text: &str, signer: Arc<dyn Signer>, description: PhoneDescription) -> Result<Self, PairingError> {
        let invitation = Invitation::from_text(text).map_err(|_| PairingError::Invitation)?;
        Ok(Self { invitation, step: Mutex::new(Step::Start(signer, description)), stop: CancellationToken::new() })
    }

    fn step(&self) -> MutexGuard<'_, Step> {
        self.step.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn cancel(&self) {
        self.stop.cancel();
        *self.step() = Step::Taken;
    }

    pub async fn compare(&self) -> Result<ComparisonCode, PairingError> {
        let (signer, description) = {
            let mut step = self.step();
            if self.stop.is_cancelled() {
                return Err(PairingError::Cancelled);
            }
            if !matches!(*step, Step::Start(..)) {
                return Err(PairingError::WrongStep);
            }
            let Step::Start(signer, description) = std::mem::replace(&mut *step, Step::Taken) else { unreachable!() };
            (signer, description)
        };
        let waiting = self.stop.run_until_cancelled(self.exchange(signer, description)).await.ok_or(PairingError::Cancelled)??;
        let code = waiting.compares.code().clone();
        let mut step = self.step();
        if self.stop.is_cancelled() {
            return Err(PairingError::Cancelled);
        }
        *step = Step::Comparing(Box::new(waiting));
        Ok(code)
    }

    async fn exchange(&self, signer: Arc<dyn Signer>, description: PhoneDescription) -> Result<Waiting, PairingError> {
        let invitation = &self.invitation;
        let race = dial::race(invitation.endpoints().collect(), invitation.host(), signer, Alpn::Pairing, |_| {});
        let mut opened = timeout(dial::ALL, race).await.map_err(|_| PairingError::Unreachable)?.map_err(|why| match why {
            DialFailure::Signer(reason) => PairingError::Signer(reason),
            _ => PairingError::Unreachable,
        })?;
        // The invitation has one try: only the winner of the race gets the hello.
        let compares = timeout(Duration::from_secs(10), async {
            let (side, hello) = PhoneSide::begin(invitation, &opened.phone, &description)?;
            opened.socket.send(Message::text(hello)).await.map_err(|_| PairingError::Lost)?;
            let reveal = side.challenge(&hear(&mut opened.socket).await?)?;
            opened.socket.send(Message::text(reveal.reveal())).await.map_err(|_| PairingError::Lost)?;
            Ok::<_, PairingError>(reveal.sent())
        })
        .await
        .map_err(|_| PairingError::Lost)??;
        Ok(Waiting { opened, compares, until: Instant::now() + Duration::from_secs(120) })
    }

    pub async fn finish(&self) -> Result<Association, PairingError> {
        let Waiting { mut opened, compares, until } = {
            let mut step = self.step();
            if self.stop.is_cancelled() {
                return Err(PairingError::Cancelled);
            }
            if !matches!(*step, Step::Comparing(_)) {
                return Err(PairingError::WrongStep);
            }
            let Step::Comparing(waiting) = std::mem::replace(&mut *step, Step::Taken) else { unreachable!() };
            *waiting
        };
        let answer = self.stop.run_until_cancelled(timeout_at(until, hear(&mut opened.socket))).await.ok_or(PairingError::Cancelled)?;
        let paired = compares.answer(&answer.map_err(|_| PairingError::TimedOut)??)?;
        let mut host = Association {
            id: paired.association_id,
            host: self.invitation.host(),
            host_name: paired.host_name,
            name: None,
            addresses: self.invitation.endpoints().map(|endpoint| Address { endpoint, last_worked: None }).collect(),
            paired_at: hosts::now(),
            last_online: None,
        };
        host.worked(opened.endpoint, host.paired_at);
        Ok(host)
    }
}

async fn hear(socket: &mut dial::Socket) -> Result<String, PairingError> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => return Ok(text.to_string()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return Err(PairingError::Lost),
        }
    }
}
