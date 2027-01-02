//! Outgoing HTTPS for the server (OIDC discovery, keys and tokens; the
//! sources of imports).
//!
//! rustls with ring and the system's certificates. Redirects are never
//! followed, but to the storage of a file and without credentials; answers are bounded in time and size, and plain HTTP is refused
//! unless the configuration allows it (development and tests only): the URLs
//! come from tenant admins. For the same reason, the addresses of the internal
//! network are refused unless allowed, at the moment of the connection: what
//! a name resolved to earlier proves nothing.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue, LOCATION, RETRY_AFTER};
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::dns::{GaiResolver, Name};
use hyper_util::rt::TokioExecutor;
use serde::de::DeserializeOwned;
use tower_service::Service;

/// Longest wait for an answer.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for a page of a source of imports.
const PAGE_TIMEOUT: Duration = Duration::from_secs(60);
/// Largest answer read.
const MAX_BODY_BYTES: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("cannot set up TLS: {0}")]
    Tls(String),
    #[error("invalid URL {0}")]
    Url(String),
    #[error("plain HTTP is not allowed: {0}")]
    PlainHttp(String),
    #[error("address of the internal network: {0}")]
    PrivateAddress(String),
    #[error("request failed: {0}")]
    Request(String),
    #[error("no answer in time")]
    Timeout,
    #[error("HTTP {status}: {body}")]
    Status {
        status: u16,
        body: String,
        /// How long the server asks to wait (`Retry-After`, in seconds).
        retry_after: Option<Duration>,
    },
    #[error("unexpected answer: {0}")]
    Body(String),
}

/// What the client may reach besides public HTTPS addresses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outbound {
    /// Plain `http://` URLs too (development and tests).
    pub allow_http: bool,
    /// The addresses of the internal network too.
    pub allow_private: bool,
}

impl Outbound {
    /// Whether the client must not connect to `ip`. The link-local addresses
    /// are never those of an identity provider, even on a private network:
    /// out of development, always refused.
    fn refuses(self, ip: IpAddr) -> bool {
        if self.allow_private {
            !self.allow_http && is_link_local(ip)
        } else {
            is_internal(ip)
        }
    }
}

/// Whether `ip` is a link-local address, in either writing.
fn is_link_local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unicast_link_local(),
    }
}

/// Whether `ip` is out of the public Internet: private networks, this
/// machine, link-local addresses (the metadata services of clouds) and the
/// reserved ranges.
fn is_internal(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19))
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            // An IPv4 address written in IPv6: mapped, or translated (NAT64).
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return is_internal(IpAddr::V4(mapped));
            }
            if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [.., a, b, c, d] = ip.octets();
                return is_internal(IpAddr::V4(Ipv4Addr::new(a, b, c, d)));
            }
            // Only 2000::/3 is assigned to the public Internet.
            segments[0] & 0xe000 != 0x2000 || (segments[0] == 0x2001 && segments[1] == 0xdb8)
        }
    }
}

/// The system's resolver, without the addresses of the internal network
/// unless allowed.
#[derive(Debug, Clone)]
struct Resolver {
    system: GaiResolver,
    outbound: Outbound,
}

impl Service<Name> for Resolver {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = std::io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.system.poll_ready(cx)
    }

    fn call(&mut self, name: Name) -> Self::Future {
        let outbound = self.outbound;
        let host = name.to_string();
        let lookup = self.system.call(name);
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = lookup
                .await?
                .filter(|address| !outbound.refuses(address.ip()))
                .collect();
            if addresses.is_empty() {
                return Err(std::io::Error::other(format!("{host} has no address allowed")));
            }
            Ok(addresses.into_iter())
        })
    }
}

/// Where `response`, to a request of `url`, redirects, when it is another
/// site: on the same one, it would be a page to sign in.
fn elsewhere<B>(url: &str, response: &Response<B>) -> Option<url::Url> {
    if !response.status().is_redirection() {
        return None;
    }
    let from = url::Url::parse(url).ok()?;
    let to = from.join(response.headers().get(LOCATION)?.to_str().ok()?).ok()?;
    (to.origin() != from.origin()).then_some(to)
}

/// A client of external HTTPS services.
#[derive(Clone)]
pub struct HttpClient {
    client: Client<HttpsConnector<HttpConnector<Resolver>>, Full<Bytes>>,
    outbound: Outbound,
}

impl std::fmt::Debug for HttpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpClient")
            .field("outbound", &self.outbound)
            .finish_non_exhaustive()
    }
}

impl HttpClient {
    pub fn new(outbound: Outbound) -> Result<Self, HttpError> {
        let mut http = HttpConnector::new_with_resolver(Resolver {
            system: GaiResolver::new(),
            outbound,
        });
        // Whether plain HTTP is allowed is checked on the URL.
        http.enforce_http(false);
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_native_roots(provider)
            .map_err(|e| HttpError::Tls(e.to_string()))?
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        Ok(Self {
            client: Client::builder(TokioExecutor::new()).build(connector),
            outbound,
        })
    }

    fn uri(&self, url: &str) -> Result<Uri, HttpError> {
        let uri: Uri = url.parse().map_err(|_| HttpError::Url(url.to_owned()))?;
        // An address written in the URL is not resolved: checked here.
        let host = uri
            .host()
            .unwrap_or_default()
            .trim_start_matches('[')
            .trim_end_matches(']');
        if host.parse::<IpAddr>().is_ok_and(|ip| self.outbound.refuses(ip)) {
            return Err(HttpError::PrivateAddress(url.to_owned()));
        }
        match uri.scheme_str() {
            Some("https") => Ok(uri),
            Some("http") if self.outbound.allow_http => Ok(uri),
            Some("http") => Err(HttpError::PlainHttp(url.to_owned())),
            _ => Err(HttpError::Url(url.to_owned())),
        }
    }

    /// `GET url`, its JSON answer.
    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T, HttpError> {
        let request = Request::builder()
            .method(Method::GET)
            .uri(self.uri(url)?)
            .header(ACCEPT, "application/json")
            .body(Full::new(Bytes::new()))
            .map_err(|e| HttpError::Request(e.to_string()))?;
        self.send(request, TIMEOUT, MAX_BODY_BYTES).await
    }

    /// `GET url` with the `Authorization` header `authorization`, its JSON
    /// answer of `max_bytes` at most: a page of a source of imports, larger
    /// and slower than an identity provider's answers.
    pub async fn get_page<T: DeserializeOwned>(
        &self,
        url: &str,
        authorization: &str,
        max_bytes: usize,
    ) -> Result<T, HttpError> {
        let request = self
            .page_request(Method::GET, url, authorization, "application/json")?
            .body(Full::new(Bytes::new()))
            .map_err(|e| HttpError::Request(e.to_string()))?;
        self.send(request, PAGE_TIMEOUT, max_bytes).await
    }

    /// `GET url`, with the `Authorization` header when there is one, its JSON
    /// answer of `max_bytes` at most: a source of list values.
    pub async fn get_list<T: DeserializeOwned>(
        &self,
        url: &str,
        authorization: Option<&str>,
        max_bytes: usize,
    ) -> Result<T, HttpError> {
        if let Some(authorization) = authorization {
            return self.get_page(url, authorization, max_bytes).await;
        }
        let request = Request::builder()
            .method(Method::GET)
            .uri(self.uri(url)?)
            .header(ACCEPT, "application/json")
            .body(Full::new(Bytes::new()))
            .map_err(|e| HttpError::Request(e.to_string()))?;
        self.send(request, PAGE_TIMEOUT, max_bytes).await
    }

    /// [`Self::get_page`], as a `POST` of the JSON `body`.
    pub async fn post_page<T: DeserializeOwned>(
        &self,
        url: &str,
        authorization: &str,
        body: &serde_json::Value,
        max_bytes: usize,
    ) -> Result<T, HttpError> {
        let request = self
            .page_request(Method::POST, url, authorization, "application/json")?
            .header(CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(body.to_string())))
            .map_err(|e| HttpError::Request(e.to_string()))?;
        self.send(request, PAGE_TIMEOUT, max_bytes).await
    }

    fn page_request(
        &self,
        method: Method,
        url: &str,
        authorization: &str,
        accept: &'static str,
    ) -> Result<hyper::http::request::Builder, HttpError> {
        let mut secret =
            HeaderValue::from_str(authorization).map_err(|e| HttpError::Request(e.to_string()))?;
        secret.set_sensitive(true);
        Ok(Request::builder()
            .method(method)
            .uri(self.uri(url)?)
            .header(ACCEPT, accept)
            .header(AUTHORIZATION, secret))
    }

    /// `GET url` with the `Authorization` header `authorization`: the body
    /// of its answer, to read as it comes. Its size and its pace are the
    /// reader's to bound.
    pub async fn get_file(&self, url: &str, authorization: &str) -> Result<Incoming, HttpError> {
        let request = self
            .page_request(Method::GET, url, authorization, "*/*")?
            .body(Full::new(Bytes::new()))
            .map_err(|e| HttpError::Request(e.to_string()))?;
        Self::file_of(self.open(request).await?).await
    }

    /// [`Self::get_file`], from a source that may keep its files in a
    /// storage of its own: one redirect to another site is followed, without
    /// the credentials, under the same rules on addresses.
    pub async fn get_stored_file(&self, url: &str, authorization: &str) -> Result<Incoming, HttpError> {
        let request = self
            .page_request(Method::GET, url, authorization, "*/*")?
            .body(Full::new(Bytes::new()))
            .map_err(|e| HttpError::Request(e.to_string()))?;
        let response = self.open(request).await?;
        let Some(storage) = elsewhere(url, &response) else {
            return Self::file_of(response).await;
        };
        let request = Request::builder()
            .method(Method::GET)
            .uri(self.uri(storage.as_str())?)
            .header(ACCEPT, "*/*")
            .body(Full::new(Bytes::new()))
            .map_err(|e| HttpError::Request(e.to_string()))?;
        Self::file_of(self.open(request).await?).await
    }

    async fn open(&self, request: Request<Full<Bytes>>) -> Result<Response<Incoming>, HttpError> {
        tokio::time::timeout(PAGE_TIMEOUT, self.client.request(request))
            .await
            .map_err(|_| HttpError::Timeout)?
            .map_err(|e| HttpError::Request(e.to_string()))
    }

    async fn file_of(response: Response<Incoming>) -> Result<Incoming, HttpError> {
        if response.status() == StatusCode::OK {
            Ok(response.into_body())
        } else {
            Err(Self::refusal(response, PAGE_TIMEOUT, MAX_BODY_BYTES).await?)
        }
    }

    /// `POST url` with a form body, its JSON answer.
    pub async fn post_form<T: DeserializeOwned>(
        &self,
        url: &str,
        form: &[(&str, &str)],
    ) -> Result<T, HttpError> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let request = Request::builder()
            .method(Method::POST)
            .uri(self.uri(url)?)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Full::new(Bytes::from(body)))
            .map_err(|e| HttpError::Request(e.to_string()))?;
        self.send(request, TIMEOUT, MAX_BODY_BYTES).await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        request: Request<Full<Bytes>>,
        timeout: Duration,
        max_bytes: usize,
    ) -> Result<T, HttpError> {
        let response = tokio::time::timeout(timeout, self.client.request(request))
            .await
            .map_err(|_| HttpError::Timeout)?
            .map_err(|e| HttpError::Request(e.to_string()))?;
        if response.status() != StatusCode::OK {
            return Err(Self::refusal(response, timeout, max_bytes).await?);
        }
        let body = Self::read(response.into_body(), timeout, max_bytes).await?;
        serde_json::from_slice(&body).map_err(|e| HttpError::Body(e.to_string()))
    }

    async fn read(body: Incoming, timeout: Duration, max_bytes: usize) -> Result<Bytes, HttpError> {
        let read = tokio::time::timeout(timeout, Limited::new(body, max_bytes).collect())
            .await
            .map_err(|_| HttpError::Timeout)?
            .map_err(|e| HttpError::Body(e.to_string()))?;
        Ok(read.to_bytes())
    }

    /// The error an answer other than 200 is.
    async fn refusal(
        response: Response<Incoming>,
        timeout: Duration,
        max_bytes: usize,
    ) -> Result<HttpError, HttpError> {
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok()?.trim().parse().ok())
            .map(Duration::from_secs);
        let body = Self::read(response.into_body(), timeout, max_bytes).await?;
        Ok(HttpError::Status {
            status,
            body: String::from_utf8_lossy(&body).chars().take(300).collect(),
            retry_after,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Development: plain HTTP on this machine.
    const LOCAL: Outbound = Outbound {
        allow_http: true,
        allow_private: true,
    };

    #[test]
    fn internal_addresses_are_told_from_public_ones() {
        for internal in [
            "10.1.2.3",
            "172.18.0.5",
            "192.168.1.1",
            "127.0.0.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "::ffff:10.0.0.1",
            "64:ff9b::a9fe:a9fe",
        ] {
            assert!(is_internal(internal.parse().unwrap()), "{internal}");
        }
        for public in [
            "93.184.215.14",
            "1.1.1.1",
            "172.32.0.1",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
        ] {
            assert!(!is_internal(public.parse().unwrap()), "{public}");
        }
    }

    #[test]
    fn link_local_addresses_stay_out_of_a_private_network() {
        let private = Outbound {
            allow_http: false,
            allow_private: true,
        };
        for refused in ["169.254.169.254", "fe80::1", "::ffff:169.254.169.254"] {
            assert!(private.refuses(refused.parse().unwrap()), "{refused}");
        }
        assert!(!private.refuses("10.1.2.3".parse().unwrap()));
        assert!(!LOCAL.refuses("127.0.0.1".parse().unwrap()));
    }

    #[test]
    fn a_file_is_only_looked_for_on_another_site() {
        let url = "https://source.test/api/file/1";
        let to = |status: u16, location: &str| {
            let answer = Response::builder()
                .status(status)
                .header(LOCATION, location)
                .body(())
                .unwrap();
            elsewhere(url, &answer).map(String::from)
        };
        let stored = "https://storage.test/a?signature=b";
        assert_eq!(to(302, stored).as_deref(), Some(stored));
        assert_eq!(to(200, stored), None);
        for here in [
            "/login",
            "https://source.test/login",
            "https://source.test:443/a",
            "https://",
        ] {
            assert_eq!(to(302, here), None, "{here}");
        }
    }

    #[tokio::test]
    async fn the_internal_network_needs_to_be_allowed() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let strict = HttpClient::new(Outbound {
            allow_http: true,
            allow_private: false,
        })
        .unwrap();
        for host in ["127.0.0.1", "[::1]", "[::ffff:127.0.0.1]"] {
            let err = strict
                .get_json::<serde_json::Value>(&format!("http://{host}:{port}/x"))
                .await
                .unwrap_err();
            assert!(matches!(err, HttpError::PrivateAddress(_)), "{host}: {err}");
        }
        // A name that leads there: refused once resolved, nothing connects.
        let err = strict
            .get_json::<serde_json::Value>(&format!("http://localhost:{port}/x"))
            .await
            .unwrap_err();
        assert!(matches!(err, HttpError::Request(_)), "{err}");
        let connected = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(connected.is_err(), "nothing reached the listener");
    }

    #[tokio::test]
    async fn plain_http_needs_to_be_allowed() {
        let strict = HttpClient::new(Outbound::default()).unwrap();
        let err = strict
            .get_json::<serde_json::Value>("http://example.org/x")
            .await
            .unwrap_err();
        assert!(matches!(err, HttpError::PlainHttp(_)), "{err}");
        let err = strict
            .get_json::<serde_json::Value>("ftp://example.org/x")
            .await
            .unwrap_err();
        assert!(matches!(err, HttpError::Url(_)), "{err}");
        let lax = HttpClient::new(LOCAL).unwrap();
        let err = lax
            .get_json::<serde_json::Value>("http://127.0.0.1:1/x")
            .await
            .unwrap_err();
        assert!(
            matches!(err, HttpError::Request(_)),
            "allowed, then refused by the network: {err}"
        );
    }

    #[tokio::test]
    async fn pages_are_asked_with_their_credentials_within_their_size() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = [0_u8; 1024];
                let read = tokio::io::AsyncReadExt::read(&mut socket, &mut buffer)
                    .await
                    .unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_lowercase();
                let answer = if request.contains("authorization: basic abc") {
                    "HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}"
                } else {
                    "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                };
                let _ = tokio::io::AsyncWriteExt::write_all(&mut socket, answer.as_bytes()).await;
            }
        });
        let client = HttpClient::new(LOCAL).unwrap();
        let url = format!("http://{addr}/page");
        let page: serde_json::Value = client.get_page(&url, "Basic abc", 100).await.unwrap();
        assert_eq!(page, serde_json::json!({"ok": true}));
        let err = client
            .get_page::<serde_json::Value>(&url, "Basic abc", 5)
            .await
            .unwrap_err();
        assert!(matches!(err, HttpError::Body(_)), "too large: {err}");
        let err = client
            .get_page::<serde_json::Value>(&url, "Basic other", 100)
            .await
            .unwrap_err();
        assert!(
            matches!(err, HttpError::Status { status: 429, retry_after: Some(wait), .. } if wait.as_secs() == 7),
            "{err}"
        );
    }

    #[tokio::test]
    async fn non_ok_answers_and_redirects_are_errors() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        // Answers by path, whatever connects (tests run in parallel).
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut buffer = [0_u8; 1024];
                    let read = tokio::io::AsyncReadExt::read(&mut socket, &mut buffer)
                        .await
                        .unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let answer = if request.starts_with("GET /redirect ") {
                        "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/\r\nContent-Length: 0\r\n\r\n"
                    } else {
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}"
                    };
                    let _ = tokio::io::AsyncWriteExt::write_all(&mut socket, answer.as_bytes()).await;
                });
            }
        });
        let client = HttpClient::new(LOCAL).unwrap();
        let err = client
            .get_json::<serde_json::Value>(&format!("http://{addr}/redirect"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, HttpError::Status { status: 302, .. }),
            "not followed: {err}"
        );
        let ok: serde_json::Value = client.get_json(&format!("http://{addr}/ok")).await.unwrap();
        assert_eq!(ok, serde_json::json!({"ok": true}));
    }
}
