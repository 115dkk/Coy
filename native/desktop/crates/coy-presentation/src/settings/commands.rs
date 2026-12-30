use super::words;
use mixdog_protocol::command_rules::CommandList;
pub const ALLOWED: &str = words::ALLOWED_COMMANDS;
pub const FORBIDDEN: &str = words::FORBIDDEN_COMMANDS;

/// What stands around a list: its title, what it does, an example for an empty one, and what a person has to know of it.
pub struct Words {
    pub title: &'static str,
    pub about: &'static str,
    pub example: &'static str,
    pub know: &'static str,
}

pub fn words(list: CommandList) -> Words {
    match list {
        CommandList::Allow => Words {
            title: ALLOWED,
            about: words::IF_A_LINE_HAS_SEVERAL_COMMANDS_ALL_OF,
            example: words::FOR_EXAMPLE_NPM_TEST_IT_ALSO_ALLOWS,
            know: words::COY_STILL_BLOCKS_A_FEW_COMMANDS_THAT,
        },
        CommandList::Deny => Words {
            title: FORBIDDEN,
            about: words::IF_ONE_OF_SEVERAL_COMMANDS_IN_A_LINE,
            example: words::FOR_EXAMPLE_GIT_PUSH_FORCE_IT_ALSO,
            know: words::A_SCRIPT_OR_NPM_RUN_CAN_RUN,
        },
    }
}
