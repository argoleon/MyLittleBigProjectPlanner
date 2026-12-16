//! The client of the public API. The MCP server calls it for everything,
//! with the caller's own token and on the caller's tenant (its host): it holds
//! no credential and no business rule of its own (specification §16).

use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use reqwest::header::{AUTHORIZATION, HOST};

/// How long a call to the API may take.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The public API, at its internal address (`MCP_API_BASE_URL`).
#[derive(Debug, Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    base: Arc<str>,
}

impl ApiClient {
    /// The API at `base_url`, e.g. `http://api:8080`.
    pub fn new(base_url: &str) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            // The API answers the tenant of the Host header; a redirect
            // would lose it.
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            base: base_url.trim_end_matches('/').into(),
        })
    }

    /// The API's address.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// A request to the API's `path` for the tenant of `host`, the host the
    /// MCP client called, without credential.
    pub fn anonymous(&self, method: Method, host: &str, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .header(HOST, host)
    }

    /// [`Self::anonymous`], with the caller's access token.
    pub fn request(&self, method: Method, host: &str, token: &str, path: &str) -> reqwest::RequestBuilder {
        self.anonymous(method, host, path)
            .header(AUTHORIZATION, format!("Bearer {token}"))
    }
}
