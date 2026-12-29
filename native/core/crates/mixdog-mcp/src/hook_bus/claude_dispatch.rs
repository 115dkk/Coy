//! Select in each source's dialect, but fold decisions against the one original call.
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::hash_map::Entry;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;

use futures::StreamExt;

use super::failure::OnFailure;
use super::*;
use crate::hooks::HookGroup;
use crate::hooks::match_field;

fn text(content: &Value) -> String {
    if let Some(s) = content.as_str() {
        return s.to_owned();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| match part["type"].as_str() {
            Some("text" | "input_text" | "output_text") => part["text"].as_str(),
            _ => part.as_str(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// How much of the end of a transcript is read first. An answer is nearly always the last thing in it.
const TAIL_BYTES: u64 = 64 * 1024;

/// The text of the answer that the transcript ends with, read from its end: a long conversation is not read for it.
/// `None` when the person's last message has no answer yet.
#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "runs on the dedicated hooks I/O pool")]
fn last_answer(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut take = TAIL_BYTES;
    loop {
        let from = len.saturating_sub(take);
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(from)).ok()?;
        file.by_ref().take(len - from).read_to_end(&mut bytes).ok()?;
        // What stands before the first line break may be the end of a longer line.
        let whole = if from == 0 { 0 } else { bytes.iter().position(|b| *b == b'\n').map_or(bytes.len(), |at| at + 1) };
        for line in bytes[whole..].rsplit(|b| *b == b'\n').filter(|line| !line.is_empty()) {
            let Ok(record) = mixdog_statefile::parse_json_text(line) else { continue };
            let content = &record["message"]["content"];
            match record["type"].as_str() {
                Some("assistant") => {
                    let answer = text(content);
                    if !answer.is_empty() {
                        return Some(answer);
                    }
                }
                // The result of a tool is a record of the user too.
                Some("user") if content.pointer("/0/type").is_none_or(|kind| kind != "tool_result") => return None,
                _ => {}
            }
        }
        if from == 0 {
            return None;
        }
        take = take.saturating_mul(8);
    }
}

async fn common_fields(data: &Path, event: &str, payload: &mut Value, common: &HookCommon) {
    if payload.get("transcript_path").is_none() {
        payload["transcript_path"] = Value::Null;
    }
    if let Some(level) = payload["effort"].as_str() {
        payload["effort"] = json!({"level":level});
    }
    if let Some(model) = &common.model
        && payload.get("model").is_none()
    {
        payload["model"] = json!(model);
    }
    if !matches!(payload["permission_mode"].as_str(), Some("default" | "plan" | "acceptEdits" | "auto" | "dontAsk" | "bypassPermissions")) {
        payload["permission_mode"] = json!("default");
    }
    if let Some(session) = payload["session_id"].as_str()
        && let Some(path) = mixdog_tools::exec::session_scratch_dir(data, session)
    {
        payload["scratchpad_dir"] = json!(path);
    }
    // Claude Code names the agent at each event inside of one, and at none outside.
    if common.agent.is_some() || matches!(event, "SubagentStart" | "SubagentStop") {
        payload["agent_id"] = payload["session_id"].clone();
    }
    if matches!(event, "Stop" | "SubagentStop") {
        if payload.get("stop_hook_active").is_none() {
            payload["stop_hook_active"] = json!(false);
        }
        if event == "SubagentStop" {
            payload["agent_transcript_path"] = payload["transcript_path"].clone();
        }
        // The transcript gets the answer only after the hooks: what it ends with is the answer of a turn that has none now.
        if payload.get("last_assistant_message").is_none()
            && let Some(path) = payload["transcript_path"].as_str().map(PathBuf::from)
            && let Ok(Some(answer)) = hooks_io::run(move || last_answer(&path)).await
        {
            payload["last_assistant_message"] = json!(answer);
        }
    }
    match event {
        "UserPromptSubmit" => payload["prompt"] = json!(text(&payload["prompt"])),
        "PostToolUseFailure" => {
            payload["error"] = payload.as_object_mut().and_then(|m| m.shift_remove("tool_response")).unwrap_or_default();
        }
        "PreCompact" => payload["custom_instructions"] = Value::Null,
        "CwdChanged" => payload["new_cwd"] = payload["cwd"].clone(),
        _ => {}
    }
}

fn append_reason(target: &mut Option<String>, reason: Option<&str>) {
    if let Some(reason) = reason {
        let joined = target.get_or_insert_with(String::new);
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.push_str(reason);
    }
}

/// How many hooks of one event run at the same time; the rest start as these end.
const AT_ONCE: usize = 12;

/// The one call as each of the other programs would have made it.
#[derive(Default)]
struct Projected {
    claude: Vec<claude::Call>,
    codex: Vec<claude::Call>,
}

impl Projected {
    fn new(groups: &[HookGroup], name: &str, payload: &Value) -> Self {
        let spoken = |dialect| groups.iter().any(|group| group.dialect == dialect);
        let (args, cwd) = (&payload["tool_input"], Path::new(payload["cwd"].as_str().unwrap_or_default()));
        Self {
            claude: if spoken(Dialect::Claude) { claude::project(name, args, cwd) } else { Vec::new() },
            codex: if spoken(Dialect::Codex) { vec![codex::project(name, args, cwd)] } else { Vec::new() },
        }
    }

    fn of(&self, dialect: Dialect) -> &[claude::Call] {
        match dialect {
            Dialect::Coy => &[],
            Dialect::Claude => &self.claude,
            Dialect::Codex => &self.codex,
        }
    }
}

/// A handler that is going to run, and what it is given.
struct Selected<'h> {
    /// The strictest word of the handlers that are the same.
    on_failure: OnFailure,
    group: &'h HookGroup,
    handler: &'h HookHandler,
    kind: &'h str,
    /// Which of the calls in its own terms it is asked about.
    call: usize,
    payload: Arc<Value>,
}

/// Whether the answer of `handler` is waited for.
fn waited_for(handler: &HookHandler) -> bool {
    handler.raw["type"] != "command" || handler.raw.get("async") != Some(&Value::Bool(true))
}

impl HookBus {
    async fn prepare_plugin_data(&self, handler: &HookHandler) -> Result<(), String> {
        let Some(path) = handler.plugin_data.clone() else { return Ok(()) };
        let base = self.data_dir.clone();
        // The folder is nearly always there: looked at on the hooks' own threads, for the maintenance lane may be busy for long.
        let there = {
            let (path, base) = (path.clone(), base.clone());
            hooks_io::run(move || path.starts_with(&base) && config::link_below_fast(&base, &path).is_none() && config::is_dir(&path)).await
        };
        if there == Ok(true) {
            return Ok(());
        }
        let job = self
            .maintenance
            .submit(&CancellationToken::new(), move |lane| {
                if !path.starts_with(&base) || mixdog_statefile::link_below(lane, &base, &path).is_some() {
                    return Err("unsafe plugin data path".to_owned());
                }
                mixdog_statefile::create_private_dir_all(lane, &path).map_err(|e| e.to_string())
            })
            .map_err(|_| "could not schedule plugin data setup".to_owned())?;
        job.await.map_err(|_| "plugin data setup cancelled".to_owned())?
    }

    /// The handlers that are going to run, in the order in which they stand, each with its payload. The transcript is exported
    /// once the first of them is found, and not at all without one.
    async fn select<'h>(
        &self,
        event: &str,
        payload: &Value,
        groups: &'h [HookGroup],
        projected: &Projected,
        common: &HookCommon,
        question: bool,
    ) -> Vec<Selected<'h>> {
        let transcripts = payload.get("session_id").and_then(Value::as_str).filter(|id| !id.is_empty()).zip(self.transcripts.get());
        let mut seen = HashMap::new();
        let mut selected: Vec<Selected<'h>> = Vec::new();
        let mut original: Option<Arc<Value>> = None;
        // The payload as Claude Code and Codex would send it, whole for an event without a tool, and for each of the calls.
        let mut foreign_base: Option<Arc<Value>> = None;
        let mut foreign_calls: HashMap<(Dialect, usize), Arc<Value>> = HashMap::new();
        for group in groups {
            if question && group.dialect != Dialect::Claude {
                continue;
            }
            let calls = projected.of(group.dialect);
            for i in 0..calls.len().max(1) {
                let call = calls.get(i);
                let field = call.map(|c| c.name.as_str()).or_else(|| match_field(event, payload)).unwrap_or_default();
                let fires = || if group.dialect == Dialect::Codex { codex::fires(&group.matcher, field) } else { group.matcher.fires(field) };
                if !NO_MATCHER_EVENTS.contains(&event) && !fires() {
                    continue;
                }
                let mut adapted = None;
                for handler in group.handlers.iter().filter(|handler| common.allows(handler)) {
                    let input = if let Some(call) = call
                        && handler.raw.get("if").is_some()
                    {
                        let input = adapted.get_or_insert_with(|| json!({"tool_name":call.name,"tool_input":call.input,"cwd":payload["cwd"]}));
                        &*input
                    } else {
                        payload
                    };
                    // First of all: one that may not run neither stands in for another one nor has a say in what follows.
                    let Some(kind) = self.admitted(handler, event, input) else { continue };
                    let on_failure = OnFailure::of(handler, group);
                    match seen.entry((group.dialect, i, rules::dedupe_key(handler))) {
                        Entry::Vacant(first) => drop(first.insert(selected.len())),
                        Entry::Occupied(same) => {
                            let same = &mut selected[*same.get()];
                            same.on_failure = same.on_failure.max(on_failure);
                            if waited_for(handler) && !waited_for(same.handler) {
                                (same.group, same.handler) = (group, handler);
                            }
                            continue;
                        }
                    }
                    if original.is_none() {
                        original = Some(Arc::new(match transcripts {
                            Some((id, export)) => with_transcript_path(payload, export.transcript_path(id).await),
                            None => payload.clone(),
                        }));
                    }
                    let original = original.as_ref().expect("made above");
                    let given = if group.dialect == Dialect::Coy {
                        original.clone()
                    } else {
                        if foreign_base.is_none() {
                            let mut base = Value::clone(original);
                            if let Some(fields) = base.as_object_mut() {
                                fields.shift_remove("tool_input");
                            }
                            common_fields(&self.data_dir, event, &mut base, common).await;
                            foreign_base = Some(Arc::new(base));
                        }
                        let base = foreign_base.as_ref().expect("made above");
                        match call {
                            Some(call) => foreign_calls
                                .entry((group.dialect, i))
                                .or_insert_with(|| {
                                    let mut mapped = Value::clone(base);
                                    mapped["tool_name"] = json!(call.name);
                                    mapped["tool_input"] = call.input.clone();
                                    Arc::new(mapped)
                                })
                                .clone(),
                            None => base.clone(),
                        }
                    };
                    selected.push(Selected { on_failure, group, handler, kind, call: i, payload: given });
                }
            }
        }
        selected
    }

    async fn run_selected(&self, one: &Selected<'_>, event: &str, error_name: &str, loaded: &SharedLoaded) -> Option<HandlerRun> {
        if one.group.dialect != Dialect::Coy {
            if let Some(message) = one.handler.raw["statusMessage"].as_str() {
                self.emit("hook:status", json!({"name": error_name, "sessionId": one.payload["session_id"], "message": message}));
            }
            if one.kind == "command"
                && let Err(e) = self.prepare_plugin_data(one.handler).await
            {
                return Some(HandlerRun::spawn_failed(e));
            }
        }
        self.run_one(one.handler, one.kind, event, &one.payload, loaded).await
    }

    /// Tells the person of `failure`, once for each hook and conversation.
    fn tell(&self, session: &Value, event: &str, handler: &HookHandler, failure: &Failure, refused: bool) {
        let (Some(session), Some(teller)) = (session.as_str().filter(|id| !id.is_empty()), self.teller.get().cloned()) else { return };
        if !self.told.first(session, handler) {
            return;
        }
        let told = Told { session: session.to_owned(), event: event.to_owned(), plugin: handler.plugin_root.clone(), failure: failure.clone(), refused };
        let (once, session, handler) = (Arc::clone(&self.told), session.to_owned(), handler.clone());
        drop(mixdog_rt::spawn("hook-failure-notice", mixdog_rt::TaskClass::Work, async move {
            if !teller.tell(told).await {
                once.forget(&session, &handler);
            }
        }));
    }

    /// Runs the handlers of `event` at the same time and counts them in the order in which they stand: those before a refusal
    /// have ended by then, and those after it that still run are ended with it.
    pub(super) async fn run_event(&self, event: &str, payload: &Value, loaded: &SharedLoaded, common: &HookCommon, question: bool) -> Aggregate {
        let mut agg = Aggregate::default();
        let config = &loaded.config;
        if config.disabled || !config.standard {
            return agg;
        }
        let Some(groups) = config.events.get(event) else { return agg };
        let short_circuit = output::EXIT2_BLOCK_EVENTS.contains(&event) || output::TOP_LEVEL_DECISION_EVENTS.contains(&event);
        let error_name = payload["tool_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(event);
        let projected = if payload.get("tool_name").is_some() { Projected::new(groups, error_name, payload) } else { Projected::default() };
        let selected = self.select(event, payload, groups, &projected, common, question).await;
        let runs: Vec<_> = selected.iter().map(|one| self.run_selected(one, event, error_name, loaded)).collect();
        // Dropped with this function: what still runs then is ended.
        let mut runs = std::pin::pin!(futures::stream::iter(runs).buffered(AT_ONCE));
        let mut rewritten = HashSet::new();
        for one in &selected {
            agg.handlers_run += 1;
            let Some(Some(mut run)) = runs.next().await else { continue };
            let (foreign, calls, i) = (one.group.dialect != Dialect::Coy, projected.of(one.group.dialect), one.call);
            let on_failure = one.on_failure;
            if on_failure == OnFailure::Continue && failure::answered_in_json(&run) {
                run.exit_code = 0;
            }
            if let Some(failure) = failure::of(&run, one.handler, event, on_failure) {
                let refused = on_failure.refuses(event, &failure);
                self.emit("hook:error", json!({"name": error_name, "error": failure.text()}));
                self.tell(&payload["session_id"], event, one.handler, &failure, refused);
                if refused {
                    // Another part of this call may have been refused already, with a better reason.
                    if !agg.blocked {
                        agg.fail_closed(event, &failure.text());
                    }
                    return agg;
                }
                if !failure.answered {
                    continue;
                }
            }
            let mut parsed = parse_handler_output(&run, event);
            if foreign && event == "PreToolUse" {
                parsed.updated_tool_name = None;
                if let Some(context) = parsed.additional_context.take().filter(|s| !s.is_empty()) {
                    agg.claude_context.push(context);
                }
                if parsed.allow {
                    agg.allow = true;
                    append_reason(&mut agg.allow_reason, parsed.reason.as_deref());
                }
                if let Some(update) = parsed.updated_input.take()
                    && let Some(call) = calls.get(i)
                {
                    // The first change stands. One of Coy's own hooks may have given the call any shape.
                    let changed = agg.updated_input.is_some() && (rewritten.is_empty() || rewritten.contains(&i));
                    let original = agg.updated_input.as_ref().unwrap_or(&payload["tool_input"]);
                    let ignored = if changed {
                        Some("ignored updatedInput: an earlier hook has changed this call")
                    } else if let Some(new) = call.rewrite(original, update) {
                        agg.updated_input = Some(new);
                        rewritten.insert(i);
                        None
                    } else {
                        Some("ignored updatedInput: no lossless mapping to this Coy call")
                    };
                    if let Some(error) = ignored {
                        self.emit("hook:error", json!({"name":error_name, "error":error}));
                    }
                }
                if agg.blocked && parsed.block {
                    append_reason(&mut agg.reason, parsed.reason.as_deref());
                }
                if agg.ask {
                    append_reason(&mut agg.ask_reason, parsed.ask_reason.as_deref());
                }
            }
            if foreign && parsed.updated_input.is_none() && agg.updated_input.is_some() && !parsed.block && agg.reason.is_none() {
                agg.reason = parsed.reason.clone();
            }
            agg.fold(parsed);
            if agg.blocked && short_circuit && calls.len() <= 1 {
                return agg;
            }
        }
        agg
    }

    /// Never run ordinary Coy hooks or rules for questions: those calls bypassed them
    /// before plugin compatibility was added.
    pub(crate) async fn before_question(&self, input: &ToolCall<'_>) -> Option<Outcome> {
        let loaded = match self.load(input.cwd, input.common).await {
            Ok(loaded) => loaded,
            Err(message) => return Some(self.policy_check_failed(input, &message)),
        };
        self.check_pre(input, &loaded, true).await
    }

    pub(super) async fn check_pre(&self, input: &ToolCall<'_>, loaded: &SharedLoaded, question: bool) -> Option<Outcome> {
        if !has_matching_handlers(&loaded.config, input.common, "PreToolUse", Some(input.name)) {
            return if question { None } else { self.legacy_decision(&loaded.config, input) };
        }
        let payload = build_payload_owned("PreToolUse", input, None);
        let agg = self.run_event("PreToolUse", &payload, loaded, input.common, question).await;
        let outcome = self.standard_decision(&agg, input).or_else(|| if question { None } else { self.legacy_decision(&loaded.config, input) });
        if !agg.claude_context.is_empty() && outcome.as_ref().is_none_or(|o| o.action != "deny") && !input.call_id.is_empty() {
            // The policy port only carries a decision. Deliver additionalContext together
            // with the tool result. Calls cancelled in between cannot grow the cache forever.
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.pre_context.len() >= 256 {
                state.pre_context.clear();
            }
            state.pre_context.insert((input.session_id.into(), input.call_id.into()), agg.claude_context);
        }
        outcome.or(agg.allow.then_some(Outcome { prevent_continuation: false, action: "allow", name: None, args: None, reason: agg.allow_reason }))
    }

    pub(super) fn take_pre_context(&self, call: &ToolCall<'_>, context: &mut Vec<String>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.pre_context.is_empty()
            && let Some(before) = state.pre_context.remove(&(call.session_id.into(), call.call_id.into()))
        {
            context.splice(..0, before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guard for the agents of its own plugin tells them by these fields.
    #[tokio::test]
    async fn an_event_inside_of_an_agent_names_it_and_one_outside_names_none() {
        for agent in [Some("demo:review".to_owned()), None] {
            let common = HookCommon { agent: agent.clone(), ..Default::default() };
            let mut payload = Value::Object(base_payload("PreToolUse", "s", Path::new("/w"), &common));
            common_fields(Path::new("/data"), "PreToolUse", &mut payload, &common).await;
            assert_eq!(
                (payload.get("agent_type"), payload.get("agent_id")),
                (agent.map(|a| json!(a)).as_ref(), common.agent.is_some().then(|| json!("s")).as_ref())
            );
        }
    }

    #[tokio::test]
    #[allow(clippy::disallowed_methods, reason = "write a temporary Coy transcript fixture")]
    async fn stop_reads_only_the_current_turns_assistant_text() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("s.log.jsonl");
        let record = |kind: &str, content: Value| json!({"type":kind, "message":{"role":kind, "content":content}});
        let mut records = vec![record("assistant", json!([{"type":"text", "text":"previous"}])), record("user", json!("question"))];
        let write = |records: &[Value]| {
            let lines: String = records.iter().map(|record| format!("{record}\n")).collect();
            std::fs::write(&transcript, lines).unwrap();
        };
        write(&records);
        assert_eq!(last_answer(&transcript), None);
        records.push(record("assistant", json!([{"type":"text", "text":"answer"}])));
        // The answer is found before what comes after it, however much that is, and thinking is not taken for it.
        records.push(record("assistant", json!([{"type":"tool_use", "id":"c", "name":"Read", "input":{}}])));
        records.push(record("user", json!([{"type":"tool_result", "tool_use_id":"c", "content":"x".repeat(TAIL_BYTES as usize * 9)}])));
        records.push(record("assistant", json!([{"type":"thinking", "thinking":"private"}])));
        write(&records);
        let mut payload = json!({"session_id":"s", "transcript_path":transcript, "stop_hook_active":true});
        let common = HookCommon { model: Some("model".into()), ..Default::default() };
        common_fields(dir.path(), "Stop", &mut payload, &common).await;
        assert_eq!(payload["last_assistant_message"], "answer");
        assert_eq!(payload["model"], "model");
        assert_eq!(payload["permission_mode"], "default");
        assert_eq!(payload["stop_hook_active"], true);
        // The answer that the turn ends with is not in the transcript yet.
        payload["last_assistant_message"] = json!("the last one");
        common_fields(dir.path(), "Stop", &mut payload, &common).await;
        assert_eq!(payload["last_assistant_message"], "the last one");
    }
}
