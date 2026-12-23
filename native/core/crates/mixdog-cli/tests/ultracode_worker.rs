//! The script of an ultracode run in the program that ships: `coyd ultracode-worker`, started as the core starts it. What the
//! engine and its process do is tested in `mixdog-ultracode`; this is that `coyd` is that process.

use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use mixdog_ultracode::AgentAnswer;
use mixdog_ultracode::AgentCall;
use mixdog_ultracode::AgentFailure;
use mixdog_ultracode::Engine;
use mixdog_ultracode::Event;
use mixdog_ultracode::Host;
use mixdog_ultracode::Limits;
use mixdog_ultracode::OwnedCommand;
use mixdog_ultracode::Run;
use mixdog_ultracode::RunError;
use mixdog_ultracode::Script;
use mixdog_ultracode::run;
use serde_json::Value;
use serde_json::json;

/// Agents that repeat their prompt.
#[derive(Default)]
struct Echo(Mutex<Vec<Event>>);

#[async_trait]
impl Host for Echo {
    async fn agent(&self, call: &AgentCall) -> Result<AgentAnswer, AgentFailure> {
        Ok(AgentAnswer { text: format!("<{}>", call.prompt), session: None })
    }
    async fn correct(&self, _: &AgentCall, _: &AgentAnswer, _: &str) -> Result<AgentAnswer, AgentFailure> {
        unreachable!("no call has a schema")
    }
    fn event(&self, event: Event) {
        self.0.lock().expect("events").push(event);
    }
    fn spent(&self) -> u64 {
        0
    }
}

async fn ran(body: &str) -> Result<Value, RunError> {
    let engine = Engine::new(OwnedCommand::new(mixdog_testkit::bin_exe!("coyd")).arg("ultracode-worker"));
    let source = format!("export const meta = {{ name: 'test', description: 'A test' }}\n{body}");
    let script = Script::read(&engine, &source).await.expect("a script");
    assert_eq!(script.meta().name, "test");
    let run_of = Run { script, args: json!({ "n": 41 }), budget: None, limits: Limits::default(), journal: Box::new(()), earlier: Vec::new() };
    run(run_of, Arc::new(Echo::default()), Default::default()).await
}

#[tokio::test]
async fn coyd_runs_a_script_and_a_script_that_breaks_its_process_ends_only_that() {
    assert_eq!(ran("return [args.n + 1, await agent('hello')]").await, Ok(json!([42, "<hello>"])));
    assert_eq!(ran("return JSON.stringify({ a: 1 }, (key, value) => ({ key, value }))").await, Err(RunError::Depth));
    assert_eq!(ran("let s = 'x'\nwhile (s.length < 1e13) s += s\nreturn s.length").await, Err(RunError::Memory { mebibytes: 512 }));
}
