//! Setup shared by the `ElevenLabs` adapters (speech to text and text to
//! speech): URL validation and the HTTP client that carries the API key.

use std::time::Duration;

use domain::Secret;

pub(crate) const KEY_HEADER: &str = "xi-api-key";

pub(crate) enum ClientError {
    InvalidKey,
    Build(String),
}

/// The base URL without a trailing slash; `None` unless it is http(s) with a host.
pub(crate) fn root_url(raw: &str) -> Option<String> {
    url::Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
        .map(|u| u.as_str().trim_end_matches('/').to_owned())
}

/// The key lives in the client's default headers, marked sensitive so that
/// reqwest never prints it. Redirects are off: a redirect would carry the key
/// (and the text or audio) to another host.
pub(crate) fn client(
    api_key: &Secret,
    connect_timeout: Duration,
    request_timeout: Duration,
) -> Result<reqwest::Client, ClientError> {
    let mut key = reqwest::header::HeaderValue::from_str(api_key.expose())
        .map_err(|_| ClientError::InvalidKey)?;
    key.set_sensitive(true);
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(KEY_HEADER, key);
    reqwest::Client::builder()
        .default_headers(headers)
        .connect_timeout(connect_timeout)
        .timeout(request_timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| ClientError::Build(e.without_url().to_string()))
}
