//! Shared HTTP helper for the API backends.

use serde_json::Value;

use crate::player::PlayerError;

/// POST a JSON body and return the JSON reply. Non-2xx becomes
/// `Backend("HTTP <status>: <message>")`, using the API's `error.message` when present.
/// Request headers (which may carry credentials) are never put in the error.
pub(crate) async fn post_json(
    request: reqwest::RequestBuilder,
    body: &Value,
) -> Result<Value, PlayerError> {
    let response = request
        .json(body)
        .send()
        .await
        .map_err(|e| PlayerError::Backend(format!("request failed: {}", without_url(&e))))?;
    let status = response.status();
    let text = response.text().await.map_err(|e| {
        PlayerError::Backend(format!("reading the response failed: {}", without_url(&e)))
    })?;
    if !status.is_success() {
        let message = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or_else(|| text.chars().take(300).collect());
        return Err(PlayerError::Backend(format!(
            "HTTP {}: {message}",
            status.as_u16()
        )));
    }
    serde_json::from_str(&text)
        .map_err(|e| PlayerError::Backend(format!("the response is not JSON: {e}")))
}

fn without_url(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        return "timed out".into();
    }
    let mut msg = e.to_string();
    if let Some(url) = e.url() {
        msg = msg.replace(url.as_str(), "<url>");
    }
    msg
}

/// An HTTP client whose requests give up after `timeout`.
pub(crate) fn client(timeout: std::time::Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .expect("building the HTTP client")
}
