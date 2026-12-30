//! Coy: a turn that the person's own pick finishes, because a safeguard stopped the session's model (ADR 0037).

use super::*;

use mixdog_agent::lent_turn::{Stop, TakeOver, Why, tell};
use mixdog_agent::response::Termination;
use mixdog_core_api::domain::provider::{Role, Usage};

/// A host with a model picked for a stopped answer, or with the reason why it cannot go on.
struct Picks {
    picked: Mutex<Option<TakeOver>>,
    /// The stops it was asked about, with the size of the conversation.
    asked: Mutex<Vec<(Option<String>, u64)>>,
    /// What becomes true once the session is on the picked model.
    then: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Picks {
    fn new(picked: TakeOver) -> Arc<Self> {
        Arc::new(Self { picked: Mutex::new(Some(picked)), asked: Mutex::default(), then: None })
    }

    fn model(provider: &Arc<Scripted>, stop: &str) -> Arc<Self> {
        let told = tell::goes_on("Opus", "Fixture", &Stop { topic: Some(stop.to_owned()) });
        Self::new(TakeOver::Goes(Box::new(RouteSwitch {
            provider: provider.clone(),
            model: "fixture".into(),
            notice: told.message,
            notice_payload: Some(told.notice),
            request: Default::default(),
            effort: None,
            text_only: None,
        })))
    }

    fn asked(&self) -> Vec<Option<String>> {
        self.asked.lock().unwrap().iter().map(|(topic, _)| topic.clone()).collect()
    }
}

#[async_trait]
impl RouteFallback for Picks {
    async fn advance(&self, error: ProviderError, _: Option<&Usage>) -> RouteDecision {
        RouteDecision::Surface(Box::new(ChainSurface { error, attempts: Vec::new(), stopped_before: None, skipped_fallbacks: Vec::new() }))
    }

    async fn take_over(&self, stop: &Stop, tokens: u64, _: Option<&Usage>) -> TakeOver {
        self.asked.lock().unwrap().push((stop.topic.clone(), tokens));
        if let Some(then) = &self.then {
            then();
        }
        self.picked.lock().unwrap().take().unwrap_or(TakeOver::Nobody)
    }

    fn usage_segments(&self, _: &Usage, _: (&str, &str)) -> Vec<UsageSegment> {
        Vec::new()
    }
}

fn stopped(said: &str, category: &str) -> Attempt {
    let mut steps: Vec<Step> = (!said.is_empty()).then(|| text(said)).into_iter().collect();
    steps.push(Step::Event(StreamEvent::ProviderMetadata(json!({ "refusalCategory": category }))));
    steps.push(done(StopReason::Refusal));
    turn(steps)
}

/// The codes the run told, with the reasons in them.
fn told(h: &Harness) -> Vec<(String, String, String)> {
    let codes = h.observer.events().into_iter().filter_map(|event| match event {
        RunEvent::Stage(Stage::CodedNotice { notice, .. }) => Some(notice),
        _ => None,
    });
    let name = |notice: &NoticePayload, name: &str| notice.params.get(name).cloned().unwrap_or_default();
    codes.map(|notice| (notice.code.clone(), name(&notice, "reason"), name(&notice, "cause"))).collect()
}

fn line(code: &str, reason: &str, cause: &str) -> (String, String, String) {
    (code.to_owned(), reason.to_owned(), cause.to_owned())
}

/// An answer of the session's own model from an earlier turn, with the thinking that only this model can read.
fn thought() -> AgentMessage {
    let mut earlier = AgentMessage::assistant("earlier answer", Vec::new());
    earlier.message.thinking_blocks = Some(json!([{ "type": "thinking", "thinking": "hm", "signature": "sig" }]));
    earlier.message_id = Some("earlier".into());
    earlier
}

#[tokio::test]
async fn the_picked_model_finishes_the_turn_with_its_tools_and_the_conversation_stays_as_it_is() {
    let next = Scripted::named("local", vec![turn(vec![call("c1", "echo", json!({ "x": 1 })), done(StopReason::ToolUse)]), whole("done")]);
    let picks = Picks::model(&next, "cyber");
    let mut h = Harness::new(vec![stopped("First I look at ", "cyber")]);
    h.route = Some(picks.clone());
    let output = finish(h.run(config(), vec![Echo::tool()], vec![AgentMessage::user("before"), thought(), AgentMessage::user("go")])).await;

    assert_eq!((h.provider.requests().len(), next.requests().len()), (1, 2), "nobody asks the first model again in this turn");
    assert_eq!((output.termination, output.response.content.as_str()), (None, "done"));
    assert_eq!(picks.asked(), [Some("cyber".to_owned())]);
    assert_eq!(told(&h), [line("safeguard-fallback", "safeguard_cyber", "")]);

    // What the first model had begun is told on, and no request ends with an answer.
    let sent = next.requests();
    let texts: Vec<String> = wire_dump(&sent[0]);
    assert!(texts[3].contains("First I look at"), "{texts:?}");
    assert!(texts[4].contains("Another model wrote the text above"), "{texts:?}");
    assert!(sent.iter().all(|request| request.messages.iter().all(|m| m.thinking_blocks.is_none())), "nobody else can read the thinking");
    // The session keeps it, and nothing of its history was written anew for the loan.
    let kept = output.transcript.iter().find(|m| m.message_id.as_deref() == Some("earlier")).unwrap();
    assert!(kept.message.thinking_blocks.is_some());
    assert!(h.sink.replaced.lock().unwrap().is_empty());
    assert!(output.provider_state.is_none() && output.carry.prefix_guard.is_none());
}

#[tokio::test]
async fn a_conversation_is_not_compacted_for_a_model_that_has_it_for_one_turn() {
    let next = Scripted::named("local", vec![turn(vec![call("c1", "echo", json!({})), done(StopReason::ToolUse)]), whole("done")]);
    let told = tell::goes_on("Opus", "Fixture", &Stop { topic: None });
    let picks = Picks::new(TakeOver::Goes(Box::new(RouteSwitch {
        provider: next.clone(),
        model: "fixture".into(),
        notice: told.message,
        notice_payload: Some(told.notice),
        // The conversation is over the size at which the picked model would compact it.
        request: RouteSwitchRequest { compact: Some(compact_settings()), ..Default::default() },
        effort: None,
        text_only: None,
    })));
    let mut h = Harness::new(vec![stopped("", "cyber")]);
    h.compactor = Some(Arc::new(Compactor100::default()));
    h.route = Some(picks.clone());
    finish(h.run(config(), vec![Echo::tool()], eleven_messages())).await;
    assert_eq!(next.requests().len(), 2);
    assert!(h.sink.replaced.lock().unwrap().is_empty(), "the conversation is whole");
    assert!(picks.asked.lock().unwrap()[0].1 > 0, "the host was told how large it is");
}

#[tokio::test]
async fn a_stop_about_the_request_itself_goes_to_nobody() {
    for request in ["general_harms", "reasoning_extraction"] {
        let picks = Picks::new(TakeOver::Nobody);
        let mut h = Harness::new(vec![stopped("", request), stopped("", request)]);
        h.route = Some(picks.clone());
        let output = finish(h.run(config(), vec![], vec![AgentMessage::user("go")])).await;
        assert_eq!(output.termination, Some(Termination::Refusal));
        assert_eq!((picks.asked().len(), h.provider.requests().len()), (0, 2), "the same model tries once more, as before");
        assert!(told(&h).is_empty());
    }
}

#[tokio::test]
async fn where_nobody_is_picked_the_same_model_tries_once_more() {
    let picks = Picks::new(TakeOver::Nobody);
    let mut h = Harness::new(vec![stopped("", "cyber"), whole("in other words")]);
    h.route = Some(picks.clone());
    let output = finish(h.run(config(), vec![], vec![AgentMessage::user("go")])).await;
    assert_eq!(output.response.content, "in other words");
    assert_eq!(picks.asked().len(), 1);
}

#[tokio::test]
async fn a_picked_model_that_is_stopped_as_well_ends_the_turn_with_both_reasons() {
    let next = Scripted::named("local", vec![stopped("", "bio")]);
    let picks = Picks::model(&next, "cyber");
    let mut h = Harness::new(vec![stopped("", "cyber")]);
    h.route = Some(picks.clone());
    let output = finish(h.run(config(), vec![], vec![AgentMessage::user("go")])).await;
    assert_eq!(output.termination, Some(Termination::Refusal));
    assert_eq!((h.provider.requests().len(), next.requests().len(), picks.asked().len()), (1, 1, 1), "nobody is asked after it");
    assert_eq!(told(&h), [line("safeguard-fallback", "safeguard_cyber", ""), line("safeguard-fallback-stopped", "safeguard_cyber", "safeguard_bio")]);
}

#[tokio::test]
async fn a_picked_model_that_is_not_there_ends_the_turn_and_the_first_one_is_not_asked_again() {
    let cannot = tell::cannot("Opus", "Fixture", &Stop { topic: Some("cyber".into()) }, &Why::new("auth_required"));
    let mut h = Harness::new(vec![stopped("I begin", "cyber")]);
    h.route = Some(Picks::new(TakeOver::Cannot(cannot)));
    let output = finish(h.run(config(), vec![], vec![AgentMessage::user("go")])).await;
    assert_eq!((output.termination, output.response.content.as_str()), (Some(Termination::Refusal), "I begin"));
    assert_eq!(h.provider.requests().len(), 1);
    assert_eq!(told(&h), [line("safeguard-fallback-unavailable", "safeguard_cyber", "auth_required")]);
}

/// A quota of the picked model is not the session's: the turn ends as the first model's stop ended it, and no failure of the other provider is
/// left for the session to wait on.
#[tokio::test]
async fn a_picked_model_that_fails_on_the_way_leaves_the_first_stop_as_the_end() {
    let quota = rejection(ErrorKind::QuotaExhausted, Some("usage_limit_reached"));
    let next = Scripted::named("local", vec![turn(vec![call("c1", "echo", json!({})), done(StopReason::ToolUse)]), quota]);
    let mut h = Harness::new(vec![stopped("", "cyber")]);
    h.route = Some(Picks::model(&next, "cyber"));
    let output = finish(h.run(config(), vec![Echo::tool()], vec![AgentMessage::user("go")])).await;
    assert_eq!(output.termination, Some(Termination::Refusal));
    assert_eq!(output.response.refusal_category().as_deref(), Some("cyber"));
    assert_eq!(output.transcript.len(), 3, "the work of the picked model stays");
    assert_eq!(told(&h)[1], line("safeguard-fallback-unavailable", "safeguard_cyber", "quota_exhausted"));
}

/// OpenAI's policies come as errors of the request.
#[tokio::test]
async fn a_stop_that_is_an_error_goes_on_with_the_picked_model_too() {
    let policy = || {
        let mut error = ProviderError::new(ErrorKind::Policy, DeliveryState::Accepted);
        error.code = Some("cyber_policy".into());
        error.exposure.text_emitted = true;
        turn(vec![text("I begin "), Step::Fail(error)])
    };
    let next = Scripted::named("local", vec![whole("done")]);
    let mut h = Harness::new(vec![policy()]);
    h.route = Some(Picks::model(&next, "cyber"));
    let output = finish(h.run(config(), vec![], vec![AgentMessage::user("go")])).await;
    assert_eq!(output.response.content, "I begin\n\ndone");
    assert_eq!(told(&h), [line("safeguard-fallback", "safeguard_cyber", "")]);

    // If the picked one fails, the turn's error is the first one, of the first provider.
    let next = Scripted::named("local", vec![rejection(ErrorKind::Auth, None)]);
    let mut h = Harness::new(vec![policy()]);
    h.route = Some(Picks::model(&next, "cyber"));
    let failure = h.run(config(), vec![], vec![AgentMessage::user("go")]).run().await.expect_err("nobody answers");
    let AgentError::Provider(error) = &failure.error else { panic!("{:?}", failure.error) };
    assert_eq!((error.code.as_deref(), failure.provider.as_str()), (Some("cyber_policy"), "scripted"));
    assert_eq!(told(&h)[1], line("safeguard-fallback-unavailable", "safeguard_cyber", "auth"));

    // A policy that names no topic stays an error.
    let picks = Picks::new(TakeOver::Nobody);
    let mut h = Harness::new(vec![rejection(ErrorKind::Policy, Some("safety"))]);
    h.route = Some(picks.clone());
    assert!(h.run(config(), vec![], vec![AgentMessage::user("go")]).run().await.is_err());
    assert!(picks.asked().is_empty());
}

/// The calls that the conversation has an answer of, each with what it says.
fn answered(transcript: &[AgentMessage]) -> Vec<(String, String)> {
    let answers = transcript.iter().filter(|message| message.role() == Role::Tool);
    answers.map(|message| (message.tool_call_id().unwrap_or_default().to_owned(), message.text().to_string())).collect()
}

/// Claude's safeguard ends the answer in place of the request, and calls can have come before it does.
#[tokio::test]
async fn an_answer_that_ends_with_a_refusal_after_calls_goes_on_with_the_picked_model() {
    let stopped = |topic: &str| {
        let topic = StreamEvent::ProviderMetadata(json!({ "refusalCategory": topic }));
        turn(vec![text("I look at "), call("c1", "echo", json!({ "x": 1 })), Step::Event(topic), done(StopReason::Refusal)])
    };
    let next = Scripted::named("local", vec![whole("done")]);
    let picks = Picks::model(&next, "cyber");
    let mut h = Harness::new(vec![stopped("cyber")]);
    h.route = Some(picks.clone());
    let output = finish(h.run(config(), vec![Echo::tool()], vec![AgentMessage::user("go")])).await;
    assert_eq!((h.provider.requests().len(), next.requests().len(), picks.asked().len()), (1, 1, 1));
    assert_eq!((output.termination, output.response.content.as_str()), (None, "done"));
    assert_eq!(answered(&output.transcript), [("c1".to_owned(), r#"echo:{"x":1}"#.to_owned())]);
    assert_eq!(told(&h), [line("safeguard-fallback", "safeguard_cyber", "")]);

    // Where nobody goes on the same model is asked again, as ever.
    let mut h = Harness::new(vec![stopped("cyber"), whole("done after all")]);
    h.route = Some(Picks::new(TakeOver::Nobody));
    let output = finish(h.run(config(), vec![Echo::tool()], vec![AgentMessage::user("go")])).await;
    assert_eq!((h.provider.requests().len(), output.response.content.as_str()), (2, "done after all"));
}

/// The picked model may have a smaller window. What of the conversation is too large for it stays as it is: the session's own model has the
/// conversation back afterwards.
#[tokio::test]
async fn an_attachment_is_not_taken_out_of_the_conversation_for_a_model_that_has_it_for_one_turn() {
    let next = Scripted::named("local", vec![whole("done")]);
    let compactor = Arc::new(Compactor100::default());
    let mut picks = Picks::model(&next, "cyber");
    let small = compactor.clone();
    Arc::get_mut(&mut picks).unwrap().then = Some(Box::new(move || small.refused.store(true, std::sync::atomic::Ordering::SeqCst)));
    let mut h = Harness::new(vec![stopped("", "cyber")]);
    h.compactor = Some(compactor);
    h.route = Some(picks);
    let output = finish(h.run(config(), vec![], vec![AgentMessage::user("attached")])).await;
    assert_eq!(output.response.content, "done");
    assert_eq!(output.transcript[0].text(), "attached");
    assert!(h.sink.replaced.lock().unwrap().is_empty());
}

/// A stop after calls of the answer had come whole. They run as those of a stream that broke off do, and the picked model reads what they say.
#[tokio::test]
async fn calls_that_had_come_before_the_stop_run_and_the_picked_model_reads_them() {
    let stopped = |topic: &str| {
        let mut error = ProviderError::new(ErrorKind::Policy, DeliveryState::Accepted);
        error.code = Some(topic.into());
        error.exposure.text_emitted = true;
        error.exposure.tool_dispatched = true;
        error.unsafe_to_retry = true;
        turn(vec![text("I look at "), call("c1", "echo", json!({ "x": 1 })), Step::Fail(error)])
    };
    let next = Scripted::named("local", vec![turn(vec![call("c2", "echo", json!({ "x": 2 })), done(StopReason::ToolUse)]), whole("done")]);
    let picks = Picks::model(&next, "cyber");
    let mut h = Harness::new(vec![stopped("cyber_policy")]);
    h.route = Some(picks.clone());
    let output = finish(h.run(config(), vec![Echo::tool()], vec![AgentMessage::user("go")])).await;
    assert_eq!((h.provider.requests().len(), next.requests().len(), picks.asked().len()), (1, 2, 1));
    assert_eq!((output.termination, output.response.content.as_str()), (None, "done"));
    assert_eq!(told(&h), [line("safeguard-fallback", "safeguard_cyber", "")]);
    let sent = next.requests();
    let last = sent[0].messages.last().unwrap();
    assert_eq!(last.role, Role::Tool, "the answer of the call, and no word that something was cut");
    assert_eq!(answered(&output.transcript), [("c1".to_owned(), r#"echo:{"x":1}"#.to_owned()), ("c2".to_owned(), r#"echo:{"x":2}"#.to_owned())]);

    // Where nobody goes on, the turn ends with the stop.
    let picks = Picks::new(TakeOver::Nobody);
    let mut h = Harness::new(vec![stopped("cyber_policy")]);
    h.route = Some(picks.clone());
    let failure = h.run(config(), vec![Echo::tool()], vec![AgentMessage::user("go")]).run().await.expect_err("it ends");
    assert!(matches!(&failure.error, AgentError::Provider(error) if error.code.as_deref() == Some("cyber_policy")), "{:?}", failure.error);
    assert_eq!((picks.asked().len(), h.provider.requests().len()), (1, 1));
}
