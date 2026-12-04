//! Message Batches API (`POST /v1/messages/batches`): half the price of the
//! Messages API, for work that can wait. Not part of the `LlmProvider` port: a
//! batch is asynchronous (submit, poll, read results), which no use case of the
//! server needs. The eval runner drives it (see `evals::batch`).
//!
//! The adapter only speaks HTTP: it never retries a submit (a second batch
//! would be paid twice) and leaves polling policy to the caller. Batch
//! requests carry the credential of the configuration, never the request's.

use std::time::Duration;

use domain::llm::{LlmError, LlmRequest, LlmResponse};
use serde_json::{Value, json};

use super::request::{BuildOptions, build_body};
use super::translate::parse_message;
use super::{AnthropicProvider, auth_value, http_error, transport_error};

/// Where a batch stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchStatus {
    /// `processing_status == "ended"`: every request has a result.
    pub ended: bool,
    pub results_url: Option<String>,
}

/// Why a request of a batch has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchFailure {
    /// The request was refused or failed: the API's error type and message.
    Errored {
        kind: String,
        message: String,
    },
    Canceled,
    /// The batch ran out its 24 hours before this request was processed.
    Expired,
}

impl std::fmt::Display for BatchFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Errored { kind, message } => write!(f, "errored ({kind}): {message}"),
            Self::Canceled => f.write_str("canceled"),
            Self::Expired => f.write_str("expired"),
        }
    }
}

/// The outcome of one request, found by the `custom_id` it was sent with:
/// results come back in any order.
#[derive(Debug, Clone)]
pub struct BatchItem {
    pub custom_id: String,
    pub outcome: Result<LlmResponse, BatchFailure>,
}

/// The body of `POST /v1/messages/batches`. A batch request is a Messages
/// request without `stream`; the server-side fallback is refused by the Batches
/// API, so it is never sent here.
pub(super) fn build_batch_body(
    requests: &[(String, LlmRequest)],
    role_model: impl Fn(&LlmRequest) -> super::RoleModel,
    options: &BuildOptions,
) -> Value {
    let options = BuildOptions {
        refusal_fallback: false,
        web_search_tool: options.web_search_tool.clone(),
        web_fetch_tool: options.web_fetch_tool.clone(),
    };
    let params = |req: &LlmRequest| {
        let mut body = build_body(req, &role_model(req), &options);
        if let Some(map) = body.as_object_mut() {
            map.remove("stream");
        }
        // A streaming optimisation of function tools: meaningless here.
        if let Some(tools) = body.get_mut("tools").and_then(Value::as_array_mut) {
            for tool in tools.iter_mut().filter_map(Value::as_object_mut) {
                tool.remove("eager_input_streaming");
            }
        }
        body
    };
    json!({
        "requests": requests
            .iter()
            .map(|(id, req)| json!({"custom_id": id, "params": params(req)}))
            .collect::<Vec<_>>(),
    })
}

/// Reads the results file (one JSON object per line).
pub fn parse_batch_results(jsonl: &str) -> Result<Vec<BatchItem>, LlmError> {
    let malformed = |why: &str| LlmError::MalformedResponse(format!("batch results: {why}"));
    let mut items = Vec::new();
    for line in jsonl.lines().filter(|l| !l.trim().is_empty()) {
        let value: Value = serde_json::from_str(line).map_err(|_| malformed("unreadable line"))?;
        let custom_id = value["custom_id"]
            .as_str()
            .ok_or_else(|| malformed("a line without custom_id"))?
            .to_owned();
        let result = &value["result"];
        let outcome = match result["type"].as_str() {
            Some("succeeded") => Ok(parse_message(&result["message"], None)?),
            Some("errored") => Err(BatchFailure::Errored {
                kind: result["error"]["error"]["type"]
                    .as_str()
                    .or_else(|| result["error"]["type"].as_str())
                    .unwrap_or("unknown")
                    .to_owned(),
                message: result["error"]["error"]["message"]
                    .as_str()
                    .or_else(|| result["error"]["message"].as_str())
                    .unwrap_or_default()
                    .chars()
                    .take(500)
                    .collect(),
            }),
            Some("canceled") => Err(BatchFailure::Canceled),
            Some("expired") => Err(BatchFailure::Expired),
            _ => return Err(malformed("a result of an unknown type")),
        };
        items.push(BatchItem { custom_id, outcome });
    }
    Ok(items)
}

impl AnthropicProvider {
    fn batch_headers(&self) -> Result<reqwest::header::HeaderMap, LlmError> {
        let key = self.config.api_key.as_ref().ok_or_else(|| {
            tracing::warn!("batches need the adapter's own API key (reported as key missing)");
            LlmError::Authentication
        })?;
        let value = auth_value(self.config.auth, key).map_err(|()| LlmError::Authentication)?;
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            match self.config.auth {
                super::ApiAuth::XApiKey => "x-api-key",
                super::ApiAuth::Bearer => "authorization",
            },
            value,
        );
        headers.insert(
            "anthropic-version",
            reqwest::header::HeaderValue::from_str(&self.config.api_version)
                .map_err(|_| LlmError::InvalidRequest("invalid API version".into()))?,
        );
        Ok(headers)
    }

    fn batches_url(&self) -> String {
        format!(
            "{}/v1/messages/batches",
            self.config.base_url.trim_end_matches('/')
        )
    }

    /// Sends a GET and returns the body of a successful response.
    async fn batch_get(&self, url: &str, wait: Duration) -> Result<String, LlmError> {
        let call = self.http.get(url).headers(self.batch_headers()?).send();
        let response = tokio::time::timeout(wait, call)
            .await
            .map_err(|_| LlmError::Timeout)?
            .map_err(transport_error)?;
        let status = response.status();
        let headers = response.headers().clone();
        let text = tokio::time::timeout(wait, response.text())
            .await
            .map_err(|_| LlmError::Timeout)?
            .map_err(transport_error)?;
        if status.is_success() {
            Ok(text)
        } else {
            Err(http_error(status.as_u16(), &headers, &text))
        }
    }

    /// Creates a batch and returns its id. **Never retried here**: a request
    /// whose answer was lost may still have created the batch.
    #[tracing::instrument(name = "llm.batch.submit", skip_all, fields(requests = requests.len()))]
    pub async fn submit_batch(
        &self,
        requests: &[(String, LlmRequest)],
    ) -> Result<String, LlmError> {
        let body = build_batch_body(
            requests,
            |req| self.role(req.role).clone(),
            &BuildOptions {
                refusal_fallback: false,
                web_search_tool: self.config.web_search_tool.clone(),
                web_fetch_tool: self.config.web_fetch_tool.clone(),
            },
        );
        let call = self
            .http
            .post(self.batches_url())
            .headers(self.batch_headers()?)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send();
        let response = tokio::time::timeout(self.config.server_tool_timeout, call)
            .await
            .map_err(|_| LlmError::Timeout)?
            .map_err(transport_error)?;
        let status = response.status();
        let headers = response.headers().clone();
        let text = tokio::time::timeout(Duration::from_secs(30), response.text())
            .await
            .map_err(|_| LlmError::Timeout)?
            .map_err(transport_error)?;
        if !status.is_success() {
            return Err(http_error(status.as_u16(), &headers, &text));
        }
        let parsed: Value = serde_json::from_str(&text)
            .map_err(|_| LlmError::MalformedResponse("unreadable batch response".into()))?;
        parsed["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| LlmError::MalformedResponse("batch response without an id".into()))
    }

    /// Whether `candidate` is on the configured host (same scheme, host and
    /// port): the credential travels with the request, so never elsewhere.
    fn is_own_url(&self, candidate: &str) -> bool {
        let (Ok(base), Ok(url)) = (
            url::Url::parse(&self.config.base_url),
            url::Url::parse(candidate),
        ) else {
            return false;
        };
        base.scheme() == url.scheme()
            && base.host_str().is_some()
            && base.host_str() == url.host_str()
            && base.port_or_known_default() == url.port_or_known_default()
    }

    /// Asks the API to stop a batch (best effort: the caller has given up on
    /// it and the requests not yet processed need not be paid for).
    pub async fn cancel_batch(&self, id: &str) -> Result<(), LlmError> {
        let url = format!("{}/{id}/cancel", self.batches_url());
        let call = self.http.post(url).headers(self.batch_headers()?).send();
        let response = tokio::time::timeout(self.config.request_timeout, call)
            .await
            .map_err(|_| LlmError::Timeout)?
            .map_err(transport_error)?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            let headers = response.headers().clone();
            let text = response.text().await.unwrap_or_default();
            Err(http_error(status.as_u16(), &headers, &text))
        }
    }

    pub async fn batch_status(&self, id: &str) -> Result<BatchStatus, LlmError> {
        let url = format!("{}/{id}", self.batches_url());
        let text = self.batch_get(&url, self.config.request_timeout).await?;
        let parsed: Value = serde_json::from_str(&text)
            .map_err(|_| LlmError::MalformedResponse("unreadable batch status".into()))?;
        let status = parsed["processing_status"]
            .as_str()
            .ok_or_else(|| LlmError::MalformedResponse("batch status without a state".into()))?;
        Ok(BatchStatus {
            ended: status == "ended",
            results_url: parsed["results_url"].as_str().map(str::to_owned),
        })
    }

    /// The results of an ended batch. The `results_url` the API gave is used
    /// only when it is on the configured host: the credential travels with it.
    pub async fn batch_results(
        &self,
        id: &str,
        results_url: Option<&str>,
    ) -> Result<Vec<BatchItem>, LlmError> {
        let own = format!("{}/{id}/results", self.batches_url());
        let url = results_url
            .filter(|u| self.is_own_url(u))
            .map_or(own, str::to_owned);
        let text = self
            .batch_get(&url, self.config.server_tool_timeout)
            .await?;
        parse_batch_results(&text)
    }
}

#[cfg(test)]
mod tests {
    use domain::llm::{LlmMessage, LlmRole, MessageRole, StopReason};

    use super::*;
    use crate::anthropic::RoleModel;

    fn req() -> LlmRequest {
        let mut r = LlmRequest::new(LlmRole::Grader, "t");
        r.messages = vec![LlmMessage::text(MessageRole::User, "ciao")];
        r
    }

    #[test]
    fn the_body_wraps_messages_requests_without_stream() {
        let model = |_: &LlmRequest| RoleModel {
            model: "claude-haiku-5-5".into(),
            effort: Some("low".into()),
            max_output_tokens: 1000,
        };
        let body = build_batch_body(
            &[("req-1".into(), req()), ("req-2".into(), req())],
            model,
            &BuildOptions {
                refusal_fallback: true,
                ..BuildOptions::default()
            },
        );
        let requests = body["requests"].as_array().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1]["custom_id"], "req-2");
        let params = &requests[0]["params"];
        assert_eq!(params["model"], "claude-haiku-5-5");
        assert_eq!(params["max_tokens"], 1000);
        assert_eq!(params["output_config"]["effort"], "low");
        assert!(params.get("stream").is_none());
        // The Batches API refuses the server-side fallback.
        assert!(params.get("fallbacks").is_none());
    }

    #[test]
    fn batch_params_equal_the_direct_body_for_the_same_request() {
        // A Grader request as the evals runner builds it: structured output and
        // a per-request max_tokens that must win over the role's.
        let mut r = req();
        r.max_output_tokens = Some(1500);
        r.output = domain::llm::OutputFormat::JsonSchema {
            name: "grade".into(),
            schema: json!({"type": "object", "properties": {"verdict": {"type": "string"}}}),
        };
        let role = RoleModel {
            model: "claude-haiku-5-5".into(),
            effort: Some("low".into()),
            max_output_tokens: 4096,
        };
        let opts = BuildOptions::default();
        let mut direct = build_body(&r, &role, &opts);
        direct.as_object_mut().unwrap().remove("stream");
        let batch = build_batch_body(&[("a".into(), r)], |_| role.clone(), &opts);
        assert_eq!(batch["requests"][0]["params"], direct);
        assert_eq!(direct["max_tokens"], 1500);
    }

    #[test]
    fn a_max_tokens_stop_and_several_text_blocks_survive_batch_parsing() {
        let cut = json!({"type": "succeeded", "message": {
            "id": "m", "type": "message", "role": "assistant", "model": "claude-haiku-5-5",
            "content": [{"type": "text", "text": "{\"verd"}, {"type": "text", "text": "ict"}],
            "stop_reason": "max_tokens",
            "usage": {"input_tokens": 10, "output_tokens": 1500}}});
        let items = parse_batch_results(&line("a", &cut)).unwrap();
        let response = items[0].outcome.as_ref().unwrap();
        assert_eq!(response.stop_reason, StopReason::MaxTokens);
        assert_eq!(response.message.parts.len(), 2);
        assert_eq!(response.usage.output_tokens, 1500);
    }

    fn line(custom_id: &str, result: &Value) -> String {
        json!({"custom_id": custom_id, "result": result}).to_string()
    }

    #[test]
    fn results_are_read_whatever_their_order_and_kind() {
        let ok = json!({"type": "succeeded", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-haiku-5-5",
            "content": [{"type": "text", "text": "ok"}], "stop_reason": "end_turn",
            "usage": {"input_tokens": 10, "output_tokens": 5}}});
        let errored = json!({"type": "errored", "error": {"type": "error",
            "error": {"type": "invalid_request_error", "message": "bad"}}});
        let jsonl = [
            line("b", &errored),
            line("a", &ok),
            line("c", &json!({"type": "expired"})),
            line("d", &json!({"type": "canceled"})),
        ]
        .join("\n");
        let items = parse_batch_results(&format!("{jsonl}\n\n")).unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].custom_id, "b");
        assert_eq!(
            items[0].outcome.as_ref().unwrap_err(),
            &BatchFailure::Errored {
                kind: "invalid_request_error".into(),
                message: "bad".into()
            }
        );
        let response = items[1].outcome.as_ref().unwrap();
        assert_eq!(response.stop_reason, StopReason::EndTurn);
        assert_eq!(response.usage.input_tokens, 10);
        assert_eq!(
            items[2].outcome.as_ref().unwrap_err(),
            &BatchFailure::Expired
        );
        assert_eq!(
            items[3].outcome.as_ref().unwrap_err(),
            &BatchFailure::Canceled
        );
    }

    #[test]
    fn only_urls_on_the_configured_host_get_the_credential() {
        let provider = AnthropicProvider::new(super::super::AnthropicConfig {
            base_url: "https://api.anthropic.com".into(),
            ..super::super::AnthropicConfig::default()
        })
        .unwrap();
        assert!(provider.is_own_url("https://api.anthropic.com/v1/messages/batches/x/results"));
        assert!(!provider.is_own_url("https://api.anthropic.com.evil.test/v1/x"));
        assert!(!provider.is_own_url("https://api.anthropic.com@evil.test/v1/x"));
        assert!(!provider.is_own_url("http://api.anthropic.com/v1/x"));
        assert!(!provider.is_own_url("https://api.anthropic.com:8443/v1/x"));
        assert!(!provider.is_own_url("not a url"));
    }

    #[test]
    fn a_broken_results_file_is_an_error_not_a_shorter_list() {
        assert!(parse_batch_results("not json").is_err());
        assert!(parse_batch_results(&line("a", &json!({"type": "weird"}))).is_err());
        assert!(parse_batch_results(r#"{"result": {"type": "expired"}}"#).is_err());
    }
}
