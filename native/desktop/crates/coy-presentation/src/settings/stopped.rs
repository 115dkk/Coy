use super::words;
use mixdog_app_protocol::v2::stopped::StoppedBy;
pub const TITLE: &str = words::WHEN_A_SAFEGUARD_STOPS_AN_ANSWER;
pub const ABOUT: &str = words::THIS_HOLDS_FOR_ALL_CONVERSATIONS_AND_FOR_AGENTS;
pub const WHO: &str = words::WHO_GOES_ON;
/// Each choice with what its button says and what it does. What a picked model does stands beside that model.
pub const CHOICES: [(StoppedBy, &str, &str); 3] = [
    (StoppedBy::Provider, words::THE_PROVIDER_S_PICK, words::ANOTHER_CLAUDE_MODEL_THAT_ANTHROPIC_PICKS_GOES_ON),
    (StoppedBy::Model, words::A_MODEL_THAT_I_PICK, ""),
    (StoppedBy::Nobody, words::NOBODY, words::THE_ANSWER_ENDS_AND_THE_CONVERSATION_SAYS),
];
/// What there is to know before a model is picked.
pub const PICKED: [&str; 2] = [words::IT_FINISHES_THAT_ONE_ANSWER_AND_YOUR, words::IT_READS_THE_WHOLE_CONVERSATION_ANEW_WHICH];
pub const PICK_FIRST: &str = words::THIS_HOLDS_ONCE_YOU_HAVE_PICKED_A;
