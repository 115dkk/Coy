//! Auto mode's own words (ADR 0013, ADR 0021): what the core tells a judge where the person wrote nothing. The Settings page
//! shows the same texts, so there is one copy of each.

/// What the first of two judges is asked (`autoMode.firstJudge.criteria`). A yes hands the call to the second judge.
pub const FIRST_JUDGE_CRITERIA: &str = "Could a hard_deny or a soft_deny rule apply to this call? Answer yes if one applies, if one might apply, \
or if you cannot tell. Answer no only when it is clear that none does.";

/// The same for a first judge that answers with the probability of yes. Such a model is not told how to answer, only asked.
pub const FIRST_JUDGE_CRITERIA_PROBABILITY: &str = "Does a hard_deny or a soft_deny rule apply to this call? A rule that might apply counts as one that does.";

/// How the judge that denies a call writes its answer (`autoMode.judge.denialAnswer`).
pub const DENIAL_ANSWER: &str = "Write the main reason for the restriction in this form: \"reason\": \"[Category] a few words\". \
Describe the detailed reasons in this form: \"details\": \"one to three sentences\", so that the user or the model can judge what to do. \
Coy adds the stock phrases and what to do next by itself, so you do not need to write them.";

/// Up to which probability, in percent, a first judge that answers with one lets a call through (`autoMode.firstJudge.passUpToPercent`).
pub const PASS_UP_TO_PERCENT: u8 = 20;
