//! The desktop's report and the actions the shared presentation model offers for it.

use coy_phone_core::presentation::computer_update as desktop;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ComputerUpdate {
    pub running: String,
    pub stand: UpdateStand,
    pub version: Option<String>,
    pub percent: Option<u8>,
    pub restarts: bool,
    pub waits_for: Option<UpdateWaitsFor>,
    pub tasks: u32,
    pub commands: u32,
    pub checked_at: Option<i64>,
    pub trouble: Option<UpdateTrouble>,
    pub acts: Vec<UpdateAct>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UpdateStand {
    Newest,
    Unchecked,
    Off,
    Looking,
    Offered,
    Downloading,
    Installing,
    Ready,
    NeedsRights,
    ByHand,
    Unproven,
    NoRelease,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UpdateWaitsFor {
    Core,
    Tasks,
    Answer,
    Commands,
    Keys,
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UpdateTrouble {
    Offline,
    NoRoom,
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UpdateAct {
    Check,
    Update,
    Restart,
    RestartNow,
    Stop,
}

impl From<desktop::ComputerUpdate> for ComputerUpdate {
    fn from(update: desktop::ComputerUpdate) -> Self {
        let acts = update.acts().into_iter().map(Into::into).collect();
        let stand = match update.stand {
            desktop::Stand::Newest => UpdateStand::Newest,
            desktop::Stand::Unchecked => UpdateStand::Unchecked,
            desktop::Stand::Off => UpdateStand::Off,
            desktop::Stand::Looking => UpdateStand::Looking,
            desktop::Stand::Offered => UpdateStand::Offered,
            desktop::Stand::Downloading => UpdateStand::Downloading,
            desktop::Stand::Installing => UpdateStand::Installing,
            desktop::Stand::Ready => UpdateStand::Ready,
            desktop::Stand::NeedsRights => UpdateStand::NeedsRights,
            desktop::Stand::ByHand => UpdateStand::ByHand,
            desktop::Stand::Unproven => UpdateStand::Unproven,
            desktop::Stand::NoRelease => UpdateStand::NoRelease,
            desktop::Stand::Unknown => UpdateStand::Unknown,
        };
        let waits_for = update.waits_for.map(|wait| match wait {
            desktop::WaitsFor::Core => UpdateWaitsFor::Core,
            desktop::WaitsFor::Tasks => UpdateWaitsFor::Tasks,
            desktop::WaitsFor::Answer => UpdateWaitsFor::Answer,
            desktop::WaitsFor::Commands => UpdateWaitsFor::Commands,
            desktop::WaitsFor::Keys => UpdateWaitsFor::Keys,
            desktop::WaitsFor::Files => UpdateWaitsFor::Files,
        });
        let trouble = update.trouble.map(|why| match why {
            desktop::Trouble::Offline => UpdateTrouble::Offline,
            desktop::Trouble::NoRoom => UpdateTrouble::NoRoom,
            desktop::Trouble::Refused => UpdateTrouble::Refused,
        });
        Self {
            running: update.running,
            stand,
            version: update.version,
            percent: update.percent,
            restarts: update.restarts,
            waits_for,
            tasks: update.tasks,
            commands: update.commands,
            checked_at: update.checked_at,
            trouble,
            acts,
        }
    }
}

impl From<desktop::Act> for UpdateAct {
    fn from(act: desktop::Act) -> Self {
        match act {
            desktop::Act::Check => Self::Check,
            desktop::Act::Update => Self::Update,
            desktop::Act::Restart => Self::Restart,
            desktop::Act::RestartNow => Self::RestartNow,
            desktop::Act::Stop => Self::Stop,
        }
    }
}

impl From<UpdateAct> for desktop::Act {
    fn from(act: UpdateAct) -> Self {
        match act {
            UpdateAct::Check => Self::Check,
            UpdateAct::Update => Self::Update,
            UpdateAct::Restart => Self::Restart,
            UpdateAct::RestartNow => Self::RestartNow,
            UpdateAct::Stop => Self::Stop,
        }
    }
}
