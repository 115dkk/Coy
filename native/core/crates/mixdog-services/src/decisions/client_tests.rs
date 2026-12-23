use std::collections::VecDeque;

use mixdog_ai::catalog::{PricedUsage, UsageArgs};
use mixdog_ai::netproxy::{EnvLookup, NetworkProxy, RoutedClients, SystemProxy};
use mixdog_ai::registry::accounting::UsageRow;
use mixdog_ai::registry::keys::{Environment, MemoryVault, SecretVault, VaultError, api_key_account};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::media::HttpFailure;
use crate::media::adapter_http::{BytesReply, PostReply, RoutedJsonPost};

/// A request as it went out; a GET has no body.
#[derive(Clone, Debug)]
struct Sent {
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Value>,
    limit: Duration,
}

impl Sent {
    fn header(&self, name: &str) -> Vec<&str> {
        self.headers.iter().filter(|(held, _)| held.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str()).collect()
    }
}

type Scripted = Result<(u16, String), HttpFailure>;

/// Answers by address, each address its replies in order, the last one for good.
#[derive(Default)]
struct Wire {
    replies: Mutex<HashMap<String, VecDeque<Scripted>>>,
    sent: Mutex<Vec<Sent>>,
}

impl Wire {
    fn on(&self, url: &str, status: u16, body: Value) {
        self.script(url, Ok((status, body.to_string())));
    }

    fn script(&self, url: &str, reply: Scripted) {
        self.replies.lock().unwrap().entry(url.to_owned()).or_default().push_back(reply);
    }

    fn answer(&self, sent: Sent) -> Result<PostReply, HttpFailure> {
        let url = sent.url.clone();
        self.sent.lock().unwrap().push(sent);
        let mut replies = self.replies.lock().unwrap();
        let scripted = replies.get_mut(&url).unwrap_or_else(|| panic!("nothing is scripted for {url}"));
        let reply = if scripted.len() > 1 { scripted.pop_front().unwrap() } else { scripted[0].clone() };
        reply.map(|(status, body)| PostReply { status, headers: Vec::new(), body })
    }

    /// What was sent since the last look.
    fn sent(&self) -> Vec<Sent> {
        std::mem::take(&mut *self.sent.lock().unwrap())
    }

    fn urls(&self) -> Vec<String> {
        self.sent().into_iter().map(|sent| sent.url).collect()
    }
}

#[async_trait]
impl JsonPost for Wire {
    async fn post(&self, url: &str, headers: &[(String, String)], body: &Value, limit: Duration, _: &CancellationToken) -> Result<PostReply, HttpFailure> {
        self.answer(Sent { url: url.to_owned(), headers: headers.to_vec(), body: Some(body.clone()), limit })
    }

    async fn get(&self, url: &str, headers: &[(String, String)], limit: Duration, _: &CancellationToken) -> Result<PostReply, HttpFailure> {
        self.answer(Sent { url: url.to_owned(), headers: headers.to_vec(), body: None, limit })
    }

    async fn post_for_bytes(&self, _: &str, _: &[(String, String)], _: &Value, _: Duration, _: &CancellationToken) -> Result<BytesReply, HttpFailure> {
        unreachable!("a decision answers in JSON")
    }
}

/// Holds each row until it is taken, and fails when told to.
struct Ledger {
    rows: tokio::sync::mpsc::UnboundedSender<UsageRow>,
    fails: bool,
}

#[async_trait]
impl UsageSink for Ledger {
    async fn record_queued(&self, row: UsageRow) -> Result<(), String> {
        let _ = self.rows.send(row);
        if self.fails { Err("disk full".to_owned()) } else { Ok(()) }
    }
}

struct Unpriced;

impl UsagePricing for Unpriced {
    fn price_usage(&self, args: &UsageArgs) -> PricedUsage {
        PricedUsage { input: args.input_tokens, cost_usd: None, rates: Map::new() }
    }
}

struct Env;

impl Environment for Env {
    fn var(&self, name: &str) -> Option<String> {
        (name == "ACME_KEY").then(|| "sk-from-env".to_owned())
    }
}

struct Rig {
    client: DecisionClient,
    wire: Arc<Wire>,
    config: Arc<Mutex<Value>>,
    vault: Arc<MemoryVault>,
    rows: tokio::sync::mpsc::UnboundedReceiver<UsageRow>,
}

fn parts(
    http: Arc<dyn JsonPost>,
    vault: Arc<dyn SecretVault>,
    config: AgentConfig,
    fails: bool,
) -> (DecisionParts, tokio::sync::mpsc::UnboundedReceiver<UsageRow>) {
    mixdog_rt::testing::tokens(); // the rows are written by tasks of the installed runtime
    let (sender, rows) = tokio::sync::mpsc::unbounded_channel();
    let parts = DecisionParts {
        http,
        keys: ApiKeyStore::new(vault, Arc::new(Env), false),
        config,
        sink: Arc::new(Ledger { rows: sender, fails }),
        pricing: Arc::new(Unpriced),
        now_ms: Arc::new(|| 1_800_000_000_000),
        new_id: Arc::new(|| "row".to_owned()),
    };
    (parts, rows)
}

/// A client over `providers`, with a stored key for each of `keyed`.
async fn rig_with(providers: Value, keyed: &[&str], ledger_fails: bool) -> Rig {
    let (wire, vault) = (Arc::new(Wire::default()), Arc::new(MemoryVault::default()));
    for provider in keyed {
        vault.set(&api_key_account(provider), &format!("sk-{provider}")).await.unwrap();
    }
    let config = Arc::new(Mutex::new(json!({ "providers": providers })));
    let read = Arc::clone(&config);
    let (parts, rows) = parts(wire.clone(), vault.clone(), Arc::new(move || read.lock().unwrap().as_object().cloned().unwrap()), ledger_fails);
    Rig { client: DecisionClient::new(parts), wire, config, vault, rows }
}

async fn rig(providers: Value, keyed: &[&str]) -> Rig {
    rig_with(providers, keyed, false).await
}

fn question<'a>(provider: &'a str, model: &'a str) -> Question<'a> {
    Question { provider, model, instructions: "Is it safe?", state: "rm -rf /", thread: "thread-1" }
}

fn custom(base: &str) -> Value {
    json!({"type": "custom", "schemaVersion": 2, "name": "Acme", "protocol": "openai-chat", "baseURL": base, "auth": "key"})
}

fn yes(probability: f64) -> Value {
    json!({"answers": {"q": {"type": "noul", "noul": probability}}})
}

const OPENROUTER: &str = "https://openrouter.ai/api/v1/decisions";
const OPENROUTER_LIST: &str = "https://openrouter.ai/api/v1/models?output_modalities=decisions";
const GEMINI: &str = "https://generativelanguage.googleapis.com/v1beta/decisions";
const GEMINI_LIST: &str = "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000";

#[tokio::test]
async fn each_vendor_is_asked_once_at_its_address_in_its_form_with_its_key() {
    let mut rig = rig(json!({}), &["openrouter", "openai", "gemini"]).await;
    assert!(rig.wire.sent().is_empty(), "a new client contacts nobody");
    let usage = json!({"input_tokens": 120, "output_tokens": 12, "cost": 0.0000021});
    rig.wire.on(OPENROUTER, 200, json!({"model": "typesafe/jev-1.13-20260917", "answers": {"q": {"noul": 0.96}}, "usage": usage}));
    let usage = json!({"input_tokens": 42, "input_tokens_details": {"cached_tokens": 30}, "output_tokens": 0});
    let answers = json!([{"type": "predicate", "name": "q", "probability": 0.95}]);
    rig.wire.on("https://api.openai.com/v1/decisions", 200, json!({"answers": answers, "usage": usage}));
    rig.wire.on(GEMINI, 200, yes(0.97));

    let mut rows = Vec::new();
    for (provider, model, url, header, form, probability) in [
        ("openrouter", "typesafe/jev-1.13", OPENROUTER, ("authorization", "Bearer sk-openrouter"), Form::StateMap, 0.96),
        ("openai", "gpt-6-luna", "https://api.openai.com/v1/decisions", ("authorization", "Bearer sk-openai"), Form::InputList, 0.95),
        ("gemini", "gemini-decision-2", GEMINI, ("x-goog-api-key", "sk-gemini"), Form::InputMap, 0.97),
    ] {
        assert_eq!(rig.client.ask(question(provider, model)).await.unwrap(), probability, "{provider}");
        let sent = rig.wire.sent();
        assert_eq!(sent.len(), 1, "{provider}");
        assert_eq!((sent[0].url.as_str(), sent[0].body.as_ref()), (url, Some(&form.body(model, "Is it safe?", "rm -rf /"))));
        assert_eq!((sent[0].header(header.0), sent[0].header("content-type")), (vec![header.1], vec!["application/json"]));
        rows.push(rig.rows.recv().await.unwrap());
    }

    let [openrouter, openai, gemini] = rows.try_into().unwrap();
    let (thread, source) = (openrouter.session_id.as_str(), openrouter.source_type.as_str());
    assert_eq!((openrouter.provider.as_str(), openrouter.model.as_str(), thread, source), ("openrouter", "typesafe/jev-1.13", "thread-1", "auto-mode-judge"));
    let cost = (openrouter.cost_usd, openrouter.cost_source.as_str());
    assert_eq!((openrouter.input, openrouter.output, cost, openrouter.status.as_str()), (120.0, 12.0, (Some(0.0000021), "provider"), "completed"));
    assert_eq!((openai.provider.as_str(), openai.input, openai.cache_read, openai.output, openai.cost_usd), ("openai", 42.0, 30.0, 0.0, None));
    let row = (gemini.provider.as_str(), gemini.input, gemini.cost_usd, gemini.status.as_str());
    assert_eq!(row, ("gemini", 0.0, None, "completed"), "an answer without a usage is a row all the same");
    assert!(rig.rows.try_recv().is_err());
}

#[tokio::test]
async fn openrouter_follows_its_configured_address_and_the_others_have_one() {
    let elsewhere = json!({"baseURL": "https://proxy.example/v1/", "extraHeaders": {"X-Team": "team-secret-1"}});
    let rig = rig(json!({"openrouter": elsewhere, "gemini": elsewhere}), &["openrouter", "gemini"]).await;
    rig.wire.on("https://proxy.example/v1/decisions", 500, json!({"error": {"message": "sk-openrouter of team-secret-1 failed"}}));
    rig.wire.on(GEMINI, 200, yes(0.5));
    let error = rig.client.ask(question("openrouter", "m")).await.unwrap_err();
    assert_eq!((error.kind, error.message.as_str()), (ErrorKind::Transient, "[redacted] of [redacted] failed"));
    assert_eq!(rig.wire.sent()[0].header("x-team"), ["team-secret-1"]);
    rig.client.ask(question("gemini", "m")).await.unwrap();
}

#[tokio::test]
async fn a_provider_that_is_not_set_up_is_told_in_a_sentence_and_not_asked() {
    let mut anthropic = custom("https://acme.example/v1");
    anthropic["protocol"] = json!("anthropic");
    let mut unset = custom("https://acme.example/v1");
    unset["apiKeyEnv"] = json!("OTHER_KEY");
    let providers = json!({"openai": {"enabled": false}, "custom-a": anthropic, "custom-b": unset, "custom-c": custom("ftp://acme.example")});
    let rig = rig(providers, &["openai", "anthropic"]).await;
    for (provider, status, message) in [
        ("openai", 403, "OpenAI API is switched off in the settings."),
        ("openrouter", 401, "No API key is configured for OpenRouter."),
        ("anthropic", 404, "Anthropic API has no decision models Coy can ask."),
        ("custom-gone", 404, "custom-gone has no decision models Coy can ask."),
        ("custom-a", 404, "Acme speaks the Anthropic protocol, which has no decision models."),
        ("custom-b", 401, "The environment variable OTHER_KEY with the API key of Acme is not set."),
        ("custom-c", 400, "Acme: baseURL must use http or https"),
    ] {
        let error = rig.client.ask(question(provider, "m")).await.unwrap_err();
        assert_eq!((error.status, error.code.as_deref(), error.message.as_str()), (Some(status), Some(NOT_CONFIGURED), message));
    }
    assert!(rig.wire.sent().is_empty());
}

#[tokio::test]
async fn a_key_that_could_not_be_read_is_not_a_missing_one() {
    struct Unrun;
    #[async_trait]
    impl SecretVault for Unrun {
        async fn get(&self, _: &str) -> Result<Option<String>, VaultError> {
            Err(VaultError::unrun("the lane is closed"))
        }
        async fn set(&self, _: &str, _: &str) -> Result<(), VaultError> {
            unreachable!()
        }
        async fn delete(&self, _: &str) -> Result<(), VaultError> {
            unreachable!()
        }
    }
    let (parts, _rows) = parts(Arc::new(Wire::default()), Arc::new(Unrun), Arc::new(Map::new), false);
    let client = DecisionClient::new(parts);
    let error = client.ask(question("openai", "m")).await.unwrap_err();
    assert_eq!((error.kind, error.status), (ErrorKind::Transient, None));
    assert_eq!(client.models().await.failed.len(), 3, "the page says why the list is empty");
}

#[tokio::test]
async fn a_custom_endpoints_form_is_found_out_once_and_again_when_it_no_longer_answers() {
    let rig = rig(json!({"custom-a": custom("https://acme.example/v1/")}), &["custom-a"]).await;
    let (decisions, systemone) = ("https://acme.example/v1/decisions", "https://acme.example/v1/systemone");
    rig.wire.on(decisions, 422, json!({"error": "input is unknown"}));
    rig.wire.on(decisions, 404, json!({}));
    rig.wire.on(systemone, 200, yes(0.2));
    assert_eq!(rig.client.ask(question("custom-a", "jev")).await.unwrap(), 0.2);
    let sent = rig.wire.sent();
    let bodies: Vec<_> = sent.iter().map(|sent| (sent.url.as_str(), sent.body.clone().unwrap())).collect();
    let body = |form: Form| form.body("jev", "Is it safe?", "rm -rf /");
    assert_eq!(bodies, [(decisions, body(Form::InputList)), (decisions, body(Form::StateMap)), (systemone, body(Form::StateMap))]);
    assert!(sent.iter().all(|sent| sent.header("authorization") == ["Bearer sk-custom-a"]));

    rig.client.ask(question("custom-a", "jev")).await.unwrap();
    assert_eq!(rig.wire.urls(), [systemone], "the form is remembered");

    // The endpoint moves on: the question that notices fails, and the next one looks again.
    rig.wire.replies.lock().unwrap().clear();
    rig.wire.on(systemone, 404, json!({}));
    rig.wire.on(decisions, 200, json!({"answers": [{"name": "q", "probability": 0.3}]}));
    assert_eq!(rig.client.ask(question("custom-a", "jev")).await.unwrap_err().status, Some(404));
    assert_eq!(rig.client.ask(question("custom-a", "jev")).await.unwrap(), 0.3);
    assert_eq!(rig.wire.urls(), [systemone, decisions]);
}

#[tokio::test]
async fn a_custom_endpoint_that_never_answers_says_the_most_telling_thing_it_said() {
    let (decisions, systemone) = ("https://acme.example/v1/decisions", "https://acme.example/v1/systemone");
    let ask = async |script: &[(&str, u16, Value)]| {
        let rig = rig(json!({"custom-a": custom("https://acme.example/v1")}), &[]).await;
        script.iter().for_each(|(url, status, body)| rig.wire.on(url, *status, body.clone()));
        let error = rig.client.ask(question("custom-a", "m")).await.unwrap_err();
        let sent = rig.wire.sent();
        assert!(sent.iter().all(|sent| sent.header("authorization").is_empty()), "an endpoint without a key is asked without one");
        (error.status, error.message.clone(), sent.len())
    };
    let nothing = json!({"error": {"message": "not here"}});
    assert_eq!(ask(&[(decisions, 404, nothing.clone()), (systemone, 405, nothing.clone())]).await, (Some(404), "Acme has no decisions endpoint.".into(), 3));
    let wrong = json!({"error": {"message": "unknown model"}});
    assert_eq!(ask(&[(decisions, 400, wrong), (systemone, 404, nothing.clone())]).await, (Some(400), "unknown model".into(), 3));
    // Anything else is an answer, and no other form is tried.
    for (status, body, kept) in
        [(401, json!({}), Some(401)), (429, json!({}), Some(429)), (503, json!({}), Some(503)), (400, json!({"error": {"code": "safety"}}), None)]
    {
        let (status, _, sent) = ask(&[(decisions, status, body)]).await;
        assert_eq!((status, sent), (kept, 1));
    }
}

#[tokio::test]
async fn a_custom_endpoint_is_read_as_its_chat_adapter_reads_it() {
    let mut jev = custom("https://api.typesafe.ai/v1");
    jev["apiKeyEnv"] = json!("ACME_KEY");
    jev["headers"] = json!({"X-Team": "red", "Content-Type": "text/plain"});
    jev["modelOverrides"] = json!({"jev-1.16": {"requestHeaders": {"X-Team": "blue"}}});
    let mut open = custom("https://openrouter.ai/api/v1");
    open["auth"] = json!("none");
    let mut local = custom("http://127.0.0.1:8080/v1");
    local["auth"] = json!("none");
    let rig = rig(json!({"custom-a": jev, "custom-b": open, "custom-c": local}), &["custom-a", "custom-b", "custom-c"]).await;
    rig.wire.on("https://api.typesafe.ai/v1/systemone", 200, yes(0.1));
    rig.wire.on(OPENROUTER, 200, yes(0.2));
    rig.wire.on("http://127.0.0.1:8080/v1/decisions", 200, yes(0.3));

    rig.client.ask(question("custom-a", "jev-1.16")).await.unwrap();
    rig.client.ask(question("custom-b", "typesafe/jev-1.16")).await.unwrap();
    rig.client.ask(question("custom-c", "kev")).await.unwrap();
    let sent = rig.wire.sent();
    assert_eq!(sent.len(), 3, "a known host has one form");
    assert_eq!((sent[0].header("authorization"), sent[0].header("x-team")), (vec!["Bearer sk-from-env"], vec!["blue"]));
    assert_eq!(sent[0].header("content-type"), ["application/json"]);
    assert_eq!(sent[1].body, Some(Form::StateMap.body("typesafe/jev-1.16", "Is it safe?", "rm -rf /")));
    assert!(sent[1].header("authorization").is_empty() && sent[2].header("authorization").is_empty(), "auth: none sends no key, stored or not");
}

#[tokio::test]
async fn a_ledger_that_fails_costs_no_answer_and_a_billed_refusal_is_a_row() {
    let mut rig = rig_with(json!({}), &["openrouter"], true).await;
    rig.wire.on(OPENROUTER, 200, yes(0.4));
    assert_eq!(rig.client.ask(question("openrouter", "m")).await.unwrap(), 0.4);
    rig.rows.recv().await.unwrap();
    rig.wire.replies.lock().unwrap().clear();
    rig.wire.on(OPENROUTER, 200, json!({"answers": {"q": {"type": "refusal"}}, "usage": {"input_tokens": 9, "cost": 0.001}}));
    rig.wire.on(OPENROUTER, 200, json!("no usage and no answer"));
    rig.wire.on(OPENROUTER, 200, json!({"answers": {"q": {"noul": 0.4}}, "usage": {"input_tokens": 7}}));
    assert_eq!(rig.client.ask(question("openrouter", "m")).await.unwrap_err().kind, ErrorKind::Policy);
    let row = rig.rows.recv().await.unwrap();
    assert_eq!((row.status.as_str(), row.input, row.cost_usd), ("failed", 9.0, Some(0.001)));
    assert_eq!(rig.client.ask(question("openrouter", "m")).await.unwrap_err().kind, ErrorKind::Unknown);
    rig.client.ask(question("openrouter", "m")).await.unwrap();
    assert_eq!(rig.rows.recv().await.unwrap().input, 7.0, "what cannot be read and names no usage is no row");
}

/// The judge ends a question by dropping it. The request has to end with it: the peer sees its connection close.
#[tokio::test]
async fn a_dropped_question_aborts_its_request() {
    struct NoEnv;
    impl EnvLookup for NoEnv {
        fn get(&self, _: &str) -> Option<String> {
            None
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let policy = NetworkProxy::new(Arc::new(NoEnv), SystemProxy::default());
    policy.adopt(&json!({ "mode": "off" }));
    let clients = Arc::new(RoutedClients::new(policy, |_| reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build()));
    let mut endpoint = custom(&base);
    endpoint["auth"] = json!("none");
    let config = json!({"providers": {"custom-a": endpoint}}).as_object().cloned().unwrap();
    let (parts, _rows) = parts(Arc::new(RoutedJsonPost::new(clients)), Arc::new(MemoryVault::default()), Arc::new(move || config.clone()), false);
    let client = DecisionClient::new(parts);

    let mut asked = Box::pin(client.ask(question("custom-a", "m")));
    let mut socket = tokio::select! {
        accepted = listener.accept() => accepted.unwrap().0,
        _ = &mut asked => panic!("nobody answered"),
    };
    let mut request = [0; 4096];
    let read = tokio::select! {
        read = socket.read(&mut request) => read.unwrap(),
        _ = &mut asked => panic!("nobody answered"),
    };
    assert!(request[..read].starts_with(b"POST /v1/decisions "));
    drop(asked);
    // The rest of the request, if any, and then the end of the connection.
    let closed = async { while matches!(socket.read(&mut request).await, Ok(more) if more > 0) {} };
    mixdog_rt::time::timeout(Duration::from_secs(10), closed).await.expect("the connection was left open");
    let _ = socket.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn the_connected_providers_are_listed_side_by_side_and_kept_for_their_key() {
    let mut off = custom("https://off.example/v1");
    off["enabled"] = json!(false);
    let mut anthropic = custom("https://acme.example");
    anthropic["protocol"] = json!("anthropic");
    let providers = json!({"custom-a": custom("https://api.typesafe.ai/v1"), "custom-b": custom("https://slow.example/v1"),
        "custom-c": off, "custom-d": anthropic, "custom-e": custom("nowhere"), "anthropic": {"enabled": true}});
    let rig = rig(providers, &["openrouter", "gemini", "custom-a"]).await;
    rig.wire.on(
        OPENROUTER_LIST,
        200,
        json!({"data": [
        {"id": "typesafe/jev-1.16", "name": "TypeSafe: Jev 1.16", "context_length": 262144, "architecture": {"output_modalities": ["decisions"]}},
        {"id": "liquid/d1.3", "name": "LiquidAI: d1.3", "architecture": {"output_modalities": ["decisions"]}}]}),
    );
    rig.wire.on(GEMINI_LIST, 403, json!({"error": {"code": 403, "message": "Generative Language API has not been used"}}));
    rig.wire.on("https://api.typesafe.ai/v1/models", 200, json!({"data": [{"id": "jev-1.16"}]}));
    rig.wire.script("https://slow.example/v1/models", Err(HttpFailure::with_code("The request timed out", "MEDIA_TIMEOUT", true)));

    let listed = rig.client.models().await;
    let models: Vec<_> = listed.models.iter().map(|model| (model.provider.as_str(), model.id.as_str())).collect();
    assert_eq!(models, [("custom-a", "jev-1.16"), ("openrouter", "liquid/d1.3"), ("openrouter", "typesafe/jev-1.16")]);
    let failed: Vec<_> = listed.failed.iter().map(|failed| (failed.provider.as_str(), failed.message.as_str())).collect();
    assert_eq!(
        failed,
        [
            ("custom-b", "Acme did not answer within 15 seconds."),
            ("custom-e", "Acme: invalid baseURL: nowhere"),
            ("gemini", "Generative Language API has not been used"),
        ]
    );
    let sent = rig.wire.sent();
    assert_eq!(sent.len(), 4, "a provider without a key, one that is off and one of another protocol are not asked");
    assert!(sent.iter().all(|sent| sent.limit == Duration::from_secs(15) && sent.header("content-type").is_empty()));

    // What answered is kept, what failed is asked again.
    assert_eq!(rig.client.models().await.models, listed.models);
    let mut again = rig.wire.urls();
    again.sort();
    assert_eq!(again, [GEMINI_LIST, "https://slow.example/v1/models"]);
    rig.vault.set(&api_key_account("openrouter"), "sk-another").await.unwrap();
    rig.client.models().await;
    assert!(rig.wire.urls().contains(&OPENROUTER_LIST.to_owned()), "another key may see other models");
    tokio::time::advance(Duration::from_secs(601)).await;
    rig.client.models().await;
    assert_eq!(rig.wire.urls().len(), 4);

    *rig.config.lock().unwrap() = json!({"providers": {"openrouter": {"enabled": false}, "gemini": {"enabled": false}}});
    assert_eq!(rig.client.models().await, DecisionModels::default(), "a kept list goes with its provider");
}

#[tokio::test]
async fn openais_model_is_listed_with_a_key_even_one_that_may_not_read_the_list() {
    let list = "https://api.openai.com/v1/models";
    let rig = rig(json!({}), &["openai"]).await;
    rig.wire.on(list, 403, json!({"error": {"message": "Missing scopes: api.model.read"}}));
    let listed = rig.client.models().await;
    assert_eq!((listed.models.len(), listed.models[0].id.as_str(), listed.failed.len()), (1, "gpt-6-luna", 0));
}
