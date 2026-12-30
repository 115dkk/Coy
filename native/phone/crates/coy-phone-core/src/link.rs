use coy_presentation::computer_update::ComputerUpdate;
use mixdog_app_protocol::v1::{CapabilityState, InitializeResponse};
use mixdog_app_protocol::v2::reach::ReachWayKind;
use mixdog_app_server_client::{ClientError, ConnectionStatus, DialFailure};

/// How the connection to the core stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    /// The first connection is being made. `attempt` counts the tries that failed, `problem` says why the last one did.
    Connecting { attempt: u32, problem: Option<LinkProblem> },
    /// It stands. What the core says of itself can be another after each new connection, for it may have been updated meanwhile.
    Online(CoreInfo),
    /// The connection was lost and is being made again. What was there stays on the screen, as it was.
    Reconnecting { attempt: u32, problem: Option<LinkProblem> },
    /// It is over, and only a new [`crate::Connection`] connects again.
    Closed(Closed),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkProblem {
    #[error("no network")]
    NoNetwork,
    #[error("nobody answered at any address")]
    Unreachable,
    #[error("the key did not sign: {0}")]
    Signer(String),
    #[error("{0}")]
    Other(String),
}

impl From<DialFailure> for LinkProblem {
    fn from(why: DialFailure) -> Self {
        match why {
            DialFailure::NoNetwork => Self::NoNetwork,
            DialFailure::Unreachable => Self::Unreachable,
            DialFailure::Signer(reason) => Self::Signer(reason),
            other => Self::Other(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closed {
    /// The app closed it.
    ByApp,
    /// The core takes only its own version of Coy, and this is another one.
    OtherVersion {
        core: String,
        app: String,
    },
    Removed,
    Contract {
        ours: u32,
        oldest: u32,
        newest: u32,
        core_version: String,
    },
    Failed(String),
}

impl Closed {
    pub(crate) fn of(error: &ClientError, failure: Option<DialFailure>) -> Self {
        if let Some(why) = failure {
            match why {
                DialFailure::Removed => return Self::Removed,
                DialFailure::Contract { ours, oldest, newest, core_version } => return Self::Contract { ours, oldest, newest, core_version },
                _ => {}
            }
        }
        match error {
            ClientError::ClientClosed => Self::ByApp,
            ClientError::VersionRefused { server_version, client_version, .. } => {
                Self::OtherVersion { core: server_version.clone(), app: client_version.clone() }
            }
            other => Self::Failed(other.to_string()),
        }
    }
}

/// Which way the connection goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectedFrom {
    Home,
    Vpn,
    Outside,
    /// In a network that this phone makes (ADR 0043), over a USB cable.
    Cable,
    /// The same over its hotspot.
    Hotspot,
}

impl From<ReachWayKind> for ConnectedFrom {
    fn from(kind: ReachWayKind) -> Self {
        match kind {
            ReachWayKind::Home => Self::Home,
            ReachWayKind::Vpn => Self::Vpn,
            ReachWayKind::Outside => Self::Outside,
        }
    }
}

/// What a core says of itself when it is greeted. An app goes by what the core can do and not by the kind of device it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreInfo {
    pub connected_from: ConnectedFrom,
    pub version: String,
    /// The system it runs on, in the core's words (`windows`, `linux`).
    pub system: String,
    pub can: Abilities,
    /// The latest report from the desktop, if one is running and reports its updates.
    pub computer_update: Option<ComputerUpdate>,
}

/// What a core has beyond its sessions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Abilities {
    /// A browser that agents use.
    pub browser: bool,
    /// The screen, the mouse and the keyboard of its device, for agents.
    pub computer: bool,
    /// Speech to text.
    pub voice: bool,
    /// Documents, sheets and slides.
    pub office: bool,
    /// Its folders can be looked through, to pick one for a task.
    pub folders: bool,
    /// Its files can be fetched.
    pub downloads: bool,
}

impl Default for CoreInfo {
    fn default() -> Self {
        Self { version: String::new(), system: String::new(), connected_from: ConnectedFrom::Home, can: Abilities::default(), computer_update: None }
    }
}

impl From<&InitializeResponse> for CoreInfo {
    fn from(answer: &InitializeResponse) -> Self {
        let there = |state: &CapabilityState| *state == CapabilityState::Available;
        let can = &answer.capabilities;
        Self {
            connected_from: ConnectedFrom::Home,
            computer_update: None,
            version: answer.server_version.clone(),
            system: answer.platform_os.clone(),
            can: Abilities {
                browser: there(&can.browser),
                computer: there(&can.computer),
                voice: there(&can.voice),
                office: there(&can.office),
                folders: can.remote.host_directories,
                downloads: can.remote.file_downloads,
            },
        }
    }
}

impl LinkState {
    /// `answer`: what the core said when it was greeted last.
    pub(crate) fn of(status: &ConnectionStatus, answer: &InitializeResponse, failure: Option<DialFailure>, connected_from: ConnectedFrom) -> Self {
        match status {
            ConnectionStatus::Ready { .. } => Self::Online(CoreInfo { connected_from, ..answer.into() }),
            ConnectionStatus::Reconnecting { attempt } => Self::Reconnecting { attempt: *attempt, problem: failure.map(Into::into) },
            ConnectionStatus::Closed { reason } => Self::Closed(Closed::of(reason, failure)),
        }
    }
}
