use mixdog_protocol::LocalSpeeds;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Event {
    prompt_progress: Option<Reading>,
    tokens_predicted: f64,
    stop: bool,
    timings: Option<Timings>,
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Reading {
    total: f64,
    processed: f64,
}

#[derive(Deserialize)]
struct Timings {
    prompt_per_second: f64,
    predicted_per_second: f64,
}

pub(super) fn valid(speed: LocalSpeeds) -> bool {
    [speed.read_per_second, speed.write_per_second].into_iter().all(|rate| rate.is_finite() && rate > 0.0)
}

/// Is told how much of the reading and the writing is done, from 0 to 1.
pub(super) type Heard<'a> = &'a (dyn Fn(f64) + Sync);

async fn complete(client: &reqwest::Client, url: &str, key: &str, prompt: &str, tokens: u32, heard: Heard<'_>) -> Result<Timings, String> {
    let body = json!({
        "prompt": prompt, "n_predict": tokens, "temperature": 0, "cache_prompt": false, "ignore_eos": true, "stream": true, "return_progress": true,
    });
    let mut response = client
        .post(url)
        .bearer_auth(key)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    let mut rest = Vec::new();
    while let Some(bytes) = response.chunk().await.map_err(|e| e.to_string())? {
        rest.extend_from_slice(&bytes);
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = rest.drain(..=end).collect();
            let Some(event) = line.strip_prefix(b"data: ") else { continue };
            let event: Event = serde_json::from_slice(event).map_err(|e| format!("invalid server event: {e}"))?;
            if let Some(error) = event.error {
                return Err(error.to_string());
            }
            if event.stop {
                return event.timings.ok_or_else(|| "the server gave no timings".into());
            }
            heard(match event.prompt_progress {
                Some(reading) => 0.5 * reading.processed / reading.total.max(1.0),
                None => 0.5 + 0.5 * event.tokens_predicted / f64::from(tokens),
            });
        }
    }
    Err("the server ended its answer before the timings".into())
}

pub(super) async fn run(ready: &Value, heard: Heard<'_>) -> Result<LocalSpeeds, String> {
    let base = ready["baseURL"].as_str().ok_or("missing server URL")?.trim_end_matches("/v1");
    let key = ready["apiKey"].as_str().ok_or("missing server key")?;
    let url = format!("{base}/completion");
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().map_err(|e| e.to_string())?;
    complete(&client, &url, key, "fn main() {", 4, &|_| {}).await?;
    let prompt = concat!(
        "Repeat this Rust source with RequestQueue renamed to WorkQueue. Output only the changed source.\n\n",
        include_str!("../request_queue.rs"),
        "\n\nChanged source:\n"
    );
    let timings = complete(&client, &url, key, prompt, 200, heard).await?;
    let speeds = LocalSpeeds { read_per_second: timings.prompt_per_second, write_per_second: timings.predicted_per_second };
    valid(speeds).then_some(speeds).ok_or_else(|| "invalid server speeds".into())
}
