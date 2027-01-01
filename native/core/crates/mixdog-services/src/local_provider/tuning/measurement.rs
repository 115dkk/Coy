use mixdog_protocol::LocalSpeeds;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Completion {
    timings: Timings,
}

#[derive(Deserialize)]
struct Timings {
    prompt_per_second: f64,
    predicted_per_second: f64,
}

pub(super) fn valid(speed: LocalSpeeds) -> bool {
    [speed.read_per_second, speed.write_per_second].into_iter().all(|rate| rate.is_finite() && rate > 0.0)
}

async fn complete(client: &reqwest::Client, url: &str, key: &str, prompt: &str, tokens: u32) -> Result<Vec<u8>, String> {
    let body = json!({"prompt":prompt, "n_predict":tokens, "temperature":0, "cache_prompt":false, "ignore_eos":true, "stream":false});
    let response = client
        .post(url)
        .bearer_auth(key)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    response.bytes().await.map(|b| b.to_vec()).map_err(|e| e.to_string())
}

pub(super) async fn run(ready: &Value) -> Result<LocalSpeeds, String> {
    let base = ready["baseURL"].as_str().ok_or("missing server URL")?.trim_end_matches("/v1");
    let key = ready["apiKey"].as_str().ok_or("missing server key")?;
    let url = format!("{base}/completion");
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().map_err(|e| e.to_string())?;
    complete(&client, &url, key, "fn main() {", 4).await?;
    let prompt = concat!(
        "Repeat this Rust source with RequestQueue renamed to WorkQueue. Output only the changed source.\n\n",
        include_str!("../request_queue.rs"),
        "\n\nChanged source:\n"
    );
    let bytes = complete(&client, &url, key, prompt, 200).await?;
    let timings = serde_json::from_slice::<Completion>(&bytes).map_err(|e| format!("invalid server timings: {e}"))?.timings;
    let speeds = LocalSpeeds { read_per_second: timings.prompt_per_second, write_per_second: timings.predicted_per_second };
    valid(speeds).then_some(speeds).ok_or_else(|| "invalid server speeds".into())
}
