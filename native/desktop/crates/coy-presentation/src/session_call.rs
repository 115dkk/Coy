//! A call of the `session` tool, as its card shows it. The tool answers with data for the agent (`{"sessionId":…,"accepted":true}`). A
//! person reads what was said or begun instead: the message that went to another session, or the name of the one that was created.

use mixdog_app_server_client::Json;
use mixdog_view_model::tool_primitives::normalize_tool_name;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SessionCall {
    /// In the card's head, in place of what the shared model has.
    pub summary: Option<String>,
    /// In the opened card, in place of the data.
    pub body: Option<String>,
    /// The answer is data, so the head does not repeat it.
    pub data: bool,
}

impl SessionCall {
    /// `None` for a call of another tool. An answer in words, as every failure is, stays as it is.
    pub(crate) fn read(tool: &str, input: &Json, result: &str) -> Option<Self> {
        if normalize_tool_name(tool) != "session" {
            return None;
        }
        let answer = serde_json::from_str::<Json>(result).ok().filter(|answer| answer.is_object() || answer.is_array());
        let text = |key: &str| input[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let first_line = |text: &String| text.lines().next().unwrap_or_default().to_owned();
        let done = |key: &str, value: Json| answer.as_ref().is_some_and(|answer| answer[key] == value);
        let (summary, said, went) = match input["action"].as_str().unwrap_or_default().trim() {
            "send" => (text("prompt").as_ref().map(first_line), text("prompt"), done("accepted", Json::Bool(true))),
            "create" => {
                let title = answer.as_ref().and_then(|answer| answer["title"].as_str()).map(str::to_owned).filter(|title| !title.trim().is_empty());
                let summary = title.or_else(|| text("title")).or_else(|| text("brief").as_ref().map(first_line));
                (summary, text("brief"), done("status", Json::from("started")))
            }
            "rename" => (text("title"), None, false),
            _ => (None, None, false),
        };
        Some(Self { summary, body: said.filter(|_| went), data: answer.is_some() })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Row;

    #[test]
    fn a_call_shows_what_was_said_and_not_the_data_of_its_answer() {
        let card = |input: Json, result: &str, failed: bool| {
            let run = json!({ "callId": "c", "startedAt": 1, "completedAt": 9, "count": 1, "completedCount": 1, "result": result, "isError": failed });
            let status = if failed { "failed" } else { "completed" };
            let row = json!({ "type": "toolCall", "id": "c", "name": "session", "input": input, "run": run, "meta": { "status": status } });
            let Some(Row::ToolCall { card, .. }) = Row::read(&row) else { panic!("no card") };
            card
        };
        let shown =
            |card: &crate::ToolCard| (card.summary_text.clone(), card.summary_is_prose, card.detail_line.clone(), card.displayed_result_body_text.clone());

        let send = json!({ "action": "send", "session_id": "sess_1", "prompt": "설정 화면을 봐 주세요.\n바뀐 파일은 settings.rs입니다." });
        let sent = card(send.clone(), r#"{"sessionId":"sess_1","accepted":true,"reportsBack":false}"#, false);
        let whole = "설정 화면을 봐 주세요.\n바뀐 파일은 settings.rs입니다.".to_owned();
        assert_eq!(shown(&sent), ("설정 화면을 봐 주세요.".to_owned(), true, String::new(), whole));

        let create = json!({ "action": "create", "brief": "시험을 고쳐 주세요.", "title": "x" });
        let created = card(create, r#"{"session_id":"sess_2","status":"started","title":"시험 고치기","project":null}"#, false);
        assert_eq!(shown(&created), ("시험 고치기".to_owned(), true, String::new(), "시험을 고쳐 주세요.".to_owned()));

        let listed = card(json!({ "action": "list" }), r#"{"sessions":[],"nextCursor":null}"#, false);
        assert_eq!(listed.detail_line, "");
        assert!(listed.displayed_result_body_text.contains("nextCursor"), "the data is there for who opens the card");

        // It did not go: the reason stays, with the message that it is about.
        let refused = card(send.clone(), "Error: session: no session sess_1", true);
        assert_eq!(refused.summary_text, "설정 화면을 봐 주세요.");
        assert!(refused.detail_line.contains("no session sess_1") || refused.header_failure_text.contains("no session sess_1"), "{refused:?}");
        let not_taken = card(send, r#"{"sessionId":"sess_1","accepted":false}"#, false);
        assert!(not_taken.displayed_result_body_text.contains("accepted"), "{not_taken:?}");
    }
}
