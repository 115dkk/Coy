//! Answers that must fit a schema.

use mixdog_ultracode::AgentFailure;
use mixdog_ultracode::Event;
use serde_json::json;

use crate::support::Fake;
use crate::support::go;
use crate::support::say;

const ASK: &str = "const SCHEMA = { type: 'object', properties: { count: { type: 'integer' } }, required: ['count'] }
    return agent('Count the files.', { schema: SCHEMA })";

#[tokio::test]
async fn an_answer_that_fits_is_a_value() {
    let host = Fake::new(|_| say("Here it is:\n```json\n{\"count\": 3}\n```"));
    assert_eq!(go(&host, ASK).await.unwrap(), json!({ "count": 3 }));
    assert!(host.complaints.lock().unwrap().is_empty());
    let prompt = &host.prompts()[0];
    assert!(prompt.starts_with("Count the files.\n\nYour last message must be exactly one JSON value"), "{prompt}");
    assert!(prompt.ends_with(r#"{"type":"object","properties":{"count":{"type":"integer"}},"required":["count"]}"#), "{prompt}");
}

#[tokio::test]
async fn an_agent_is_told_what_is_wrong_and_can_put_it_right() {
    let host = Fake::new(|_| say(r#"{"count": "three"}"#));
    host.corrected.lock().unwrap().push_back(Ok(r#"{"count": 3}"#.to_owned()));
    assert_eq!(go(&host, ASK).await.unwrap(), json!({ "count": 3 }));
    let complaints = host.complaints.lock().unwrap();
    assert_eq!(complaints.len(), 1);
    assert!(complaints[0].contains("/count: \"three\" is not of type \"integer\""), "{}", complaints[0]);
}

#[tokio::test]
async fn after_two_corrections_the_call_throws() {
    let host = Fake::new(|_| say("three"));
    host.corrected.lock().unwrap().extend([Ok("{}".to_owned()), Ok("still three".to_owned())]);
    let error = go(&host, ASK).await.unwrap_err().to_string();
    assert!(error.starts_with("line 3: agent 0 did not answer as its schema wants, after 2 corrections. "), "{error}");
    assert_eq!(host.complaints.lock().unwrap().len(), 2);
    assert!(matches!(&host.events()[2], Event::AgentEnded { index: 0, result: Err(AgentFailure::Failed(_)) }));
}

#[tokio::test]
async fn an_agent_that_cannot_be_asked_again_is_null() {
    let host = Fake::new(|_| say("three"));
    host.corrected.lock().unwrap().push_back(Err(AgentFailure::Failed("its session is gone".to_owned())));
    assert_eq!(go(&host, ASK).await.unwrap(), json!(null));
}
