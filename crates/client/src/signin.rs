//! Signing in to brainy instead of pasting a personal token: OAuth 2.1 with
//! PKCE through the person's browser, the code coming back to a loopback
//! address (RFC 8252), for a grant of brainy's REST API (its resource
//! `<brainy>/api/v1`: brainy's
//! docs/decisions/2026-12-02-oauth-grants-for-the-rest-api.md). The grant's
//! access token lasts an hour and its refresh token is spent on every use:
//! one `Keeper` per grant renews it for every page written in the process,
//! and hands each new pair to whoever keeps it (the app's secrets).
//! Why: docs/decisions/2026-12-02-signed-in-to-brainy.md.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::brainy::base_url;
use crate::finishing::HttpStatus;

/// An access token is renewed this long before brainy says it expires, so
/// that a request sent with it does not arrive just after.
const MARGIN_S: i64 = 120;

/// A grant brainy gave this app: kept whole (the app's secrets.json), never
/// shown to the pages.
#[derive(Clone, Serialize, Deserialize)]
pub struct Grant {
    /// brainy's address as the settings name it (`base_url`): the grant is
    /// used only while the settings name that brainy.
    pub brainy: String,
    pub client_id: String,
    pub token_endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revocation_endpoint: Option<String>,
    pub access_token: String,
    /// When the access token expires, in Unix seconds.
    pub expires_at: i64,
    pub refresh_token: String,
}

impl fmt::Debug for Grant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Grant")
            .field("brainy", &self.brainy)
            .field("client_id", &self.client_id)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// Called with the grant each time it is renewed: the old refresh token is
/// spent, so the new one must be kept before the process ends.
pub type OnRenew = Arc<dyn Fn(&Grant) + Send + Sync>;

/// A grant in use: every request of the process asks it for the access
/// token, and one renewal at a time is made (the lock), since a refresh
/// token works once and two renewals with it end the grant.
pub struct Keeper {
    grant: tokio::sync::Mutex<Grant>,
    on_renew: OnRenew,
    http: reqwest::Client,
}

impl Keeper {
    pub fn new(grant: Grant, on_renew: OnRenew) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            grant: tokio::sync::Mutex::new(grant),
            on_renew,
            http: http()?,
        }))
    }

    /// The access token, renewed first when it is about to expire.
    pub async fn bearer(&self) -> Result<String> {
        let mut grant = self.grant.lock().await;
        if grant.expires_at - MARGIN_S <= now() {
            self.renew(&mut grant).await?;
        }
        Ok(grant.access_token.clone())
    }

    /// A new access token after brainy refused `stale` (401): renewed now,
    /// unless another request already did.
    pub async fn refreshed(&self, stale: &str) -> Result<String> {
        let mut grant = self.grant.lock().await;
        if grant.access_token == stale {
            self.renew(&mut grant).await?;
        }
        Ok(grant.access_token.clone())
    }

    async fn renew(&self, grant: &mut Grant) -> Result<()> {
        let response = self
            .http
            .post(&grant.token_endpoint)
            .form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", grant.refresh_token.as_str()),
                ("client_id", grant.client_id.as_str()),
            ])
            .send()
            .await
            .with_context(|| format!("could not reach {}", grant.token_endpoint))?;
        let tokens: Tokens = match tokens(response).await {
            Ok(tokens) => tokens,
            // The grant is gone: revoked in brainy, unused for 90 days, or
            // its refresh token spent elsewhere. As a token refused, so
            // the meeting waits for a new sign-in (finishing.rs).
            Err(Refused::Grant(message)) => {
                return Err(HttpStatus {
                    status: 401,
                    message: format!("brainy ended the sign-in ({message}): sign in again"),
                }
                .into());
            }
            Err(Refused::Other(error)) => return Err(error),
        };
        grant.access_token = tokens.access_token;
        grant.refresh_token = tokens.refresh_token;
        grant.expires_at = now() + tokens.expires_in;
        (self.on_renew)(grant);
        Ok(())
    }

    /// Ends the grant in brainy (signing out): best effort, the grant is
    /// forgotten here whatever brainy answers.
    pub async fn revoke(&self) {
        let grant = self.grant.lock().await;
        revoke(&self.http, &grant).await;
    }
}

async fn revoke(http: &reqwest::Client, grant: &Grant) {
    let Some(endpoint) = &grant.revocation_endpoint else {
        return;
    };
    let sent = http
        .post(endpoint)
        .form(&[("token", grant.refresh_token.as_str())])
        .send()
        .await;
    if let Err(error) = sent {
        tracing::warn!("could not end the sign-in in brainy: {error:#}");
    }
}

/// How brainy is opened: a personal token, or a grant renewed as it goes.
#[derive(Clone)]
pub enum Auth {
    Token(String),
    Grant(Arc<Keeper>),
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Auth::Token(_) => "Auth::Token",
            Auth::Grant(_) => "Auth::Grant",
        })
    }
}

impl Auth {
    pub async fn bearer(&self) -> Result<String> {
        match self {
            Auth::Token(token) => Ok(token.clone()),
            Auth::Grant(keeper) => keeper.bearer().await,
        }
    }

    /// The token to try again with after brainy refused `stale`; none for
    /// a personal token, which does not change.
    pub async fn refreshed(&self, stale: &str) -> Result<Option<String>> {
        match self {
            Auth::Token(_) => Ok(None),
            Auth::Grant(keeper) => keeper.refreshed(stale).await.map(Some),
        }
    }
}

/// A sign-in under way: the address to open in the browser, and the
/// loopback port its answer comes back to.
pub struct SignIn {
    /// brainy's consent page, with the request: opened in the browser.
    pub address: String,
    brainy: String,
    listener: TcpListener,
    redirect_uri: String,
    client_id: String,
    verifier: String,
    state: String,
    token_endpoint: String,
    revocation_endpoint: Option<String>,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct ProtectedResource {
    resource: String,
    authorization_servers: Vec<String>,
}

#[derive(Deserialize)]
struct AuthorizationServer {
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
    revocation_endpoint: Option<String>,
}

#[derive(Deserialize)]
struct Registered {
    client_id: String,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
}

impl SignIn {
    /// Asks brainy at `url` how to sign in to its REST API, registers this
    /// app (as `name`) with a loopback address to come back to, and makes
    /// the request to open in the browser. Nothing is kept until `finish`.
    pub async fn start(url: &str, name: &str) -> Result<Self> {
        let brainy = base_url(url);
        if brainy.is_empty() {
            bail!("brainy needs its address");
        }
        let http = http()?;
        let metadata = format!("{brainy}/.well-known/oauth-protected-resource/api/v1");
        let resource: ProtectedResource = get_json(&http, &metadata).await.with_context(|| {
            format!(
                "{brainy} offers no sign-in for its API (too old a brainy?): use a personal token"
            )
        })?;
        let issuer = resource
            .authorization_servers
            .first()
            .context("brainy names no authorization server")?
            .trim_end_matches('/');
        let server: AuthorizationServer = get_json(
            &http,
            &format!("{issuer}/.well-known/oauth-authorization-server"),
        )
        .await?;
        let registration = server
            .registration_endpoint
            .context("brainy does not register applications")?;

        // Loopback only: the code must not leave this computer.
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .context("could not open a local port for brainy's answer")?;
        let redirect_uri = format!(
            "http://127.0.0.1:{}/callback",
            listener.local_addr()?.port()
        );
        let response = http
            .post(&registration)
            .json(&serde_json::json!({ "client_name": name, "redirect_uris": [redirect_uri] }))
            .send()
            .await
            .with_context(|| format!("could not reach {registration}"))?;
        let registered: Registered = json(response, &registration).await?;

        let verifier = random(32)?;
        let challenge = b64(&Sha256::digest(verifier.as_bytes()));
        let state = random(16)?;
        let address = reqwest::Url::parse_with_params(
            &server.authorization_endpoint,
            &[
                ("response_type", "code"),
                ("client_id", registered.client_id.as_str()),
                ("redirect_uri", redirect_uri.as_str()),
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
                ("state", state.as_str()),
                ("scope", "write"),
                ("resource", resource.resource.as_str()),
            ],
        )
        .with_context(|| format!("{} is not an address", server.authorization_endpoint))?
        .to_string();
        Ok(Self {
            address,
            brainy,
            listener,
            redirect_uri,
            client_id: registered.client_id,
            verifier,
            state,
            token_endpoint: server.token_endpoint,
            revocation_endpoint: server.revocation_endpoint,
            http,
        })
    }

    /// Waits for the browser to come back with brainy's answer, then
    /// trades its code for the grant. Waits as long as the caller lets it:
    /// dropping the future ends the sign-in.
    pub async fn finish(self) -> Result<Grant> {
        let code = loop {
            let (stream, _) = self.listener.accept().await?;
            match self.answer(stream).await {
                Ok(Some(code)) => break code,
                Ok(None) => continue,
                Err(error) => return Err(error),
            }
        };
        let response = self
            .http
            .post(&self.token_endpoint)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("client_id", self.client_id.as_str()),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("code_verifier", self.verifier.as_str()),
            ])
            .send()
            .await
            .with_context(|| format!("could not reach {}", self.token_endpoint))?;
        let tokens = match tokens(response).await {
            Ok(tokens) => tokens,
            Err(Refused::Grant(message)) => bail!("brainy refused the sign-in: {message}"),
            Err(Refused::Other(error)) => return Err(error),
        };
        Ok(Grant {
            brainy: self.brainy,
            client_id: self.client_id,
            token_endpoint: self.token_endpoint,
            revocation_endpoint: self.revocation_endpoint,
            access_token: tokens.access_token,
            expires_at: now() + tokens.expires_in,
            refresh_token: tokens.refresh_token,
        })
    }

    /// One request to the loopback port: the code if it is brainy's answer
    /// to this sign-in, none for anything else (a favicon, a stray tab).
    async fn answer(&self, mut stream: TcpStream) -> Result<Option<String>> {
        let Some(target) = request_target(&mut stream).await else {
            return Ok(None);
        };
        let Some(query) = target.strip_prefix("/callback?") else {
            respond(&mut stream, "404 Not Found", "Nothing here.").await;
            return Ok(None);
        };
        let params: Vec<(String, String)> = reqwest::Url::parse(&format!("http://l/?{query}"))
            .map(|u| u.query_pairs().into_owned().collect())
            .unwrap_or_default();
        let param = |name: &str| {
            params
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        };
        if param("state").as_deref() != Some(self.state.as_str()) {
            respond(
                &mut stream,
                "400 Bad Request",
                "This is not the sign-in logbook started.",
            )
            .await;
            return Ok(None);
        }
        if let Some(error) = param("error") {
            respond(
                &mut stream,
                "200 OK",
                "Not signed in. You can close this tab.",
            )
            .await;
            if error == "access_denied" {
                bail!("the sign-in was declined in brainy");
            }
            bail!("brainy refused the sign-in: {error}");
        }
        let Some(code) = param("code") else {
            respond(&mut stream, "400 Bad Request", "brainy sent no code.").await;
            return Ok(None);
        };
        respond(
            &mut stream,
            "200 OK",
            "Signed in to brainy. You can close this tab and go back to logbook.",
        )
        .await;
        Ok(Some(code))
    }
}

/// The target of an HTTP GET (its path and query), read from at most 8 KiB.
async fn request_target(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 8192 {
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
            .await
            .ok()?
            .ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let line = String::from_utf8_lossy(&buf).lines().next()?.to_string();
    let mut parts = line.split(' ');
    (parts.next()? == "GET").then(|| parts.next().map(str::to_string))?
}

async fn respond(stream: &mut TcpStream, status: &str, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>logbook</title>\
         <body style=\"font-family:system-ui,sans-serif;margin:4rem auto;max-width:32rem\">\
         <p>{text}</p></body>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\n\
         content-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// Why the token endpoint gave no tokens: the grant or code refused
/// (`invalid_grant`, with brainy's words), or anything else.
enum Refused {
    Grant(String),
    Other(anyhow::Error),
}

#[derive(Deserialize)]
struct OauthError {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

async fn tokens(response: reqwest::Response) -> Result<Tokens, Refused> {
    let status = response.status();
    let url = response.url().to_string();
    let text = response
        .text()
        .await
        .map_err(|e| Refused::Other(e.into()))?;
    if status.is_success() {
        return serde_json::from_str(&text)
            .with_context(|| format!("{url} answered no tokens"))
            .map_err(Refused::Other);
    }
    match serde_json::from_str::<OauthError>(&text) {
        Ok(e) if status == 400 && e.error == "invalid_grant" => {
            Err(Refused::Grant(e.error_description.unwrap_or(e.error)))
        }
        _ => Err(Refused::Other(
            HttpStatus {
                status: status.as_u16(),
                message: format!("brainy answered {status} to POST {url}: {}", text.trim()),
            }
            .into(),
        )),
    }
}

async fn get_json<T: for<'de> Deserialize<'de>>(http: &reqwest::Client, url: &str) -> Result<T> {
    let response = http
        .get(url)
        .send()
        .await
        .with_context(|| format!("could not reach {url}"))?;
    json(response, url).await
}

async fn json<T: for<'de> Deserialize<'de>>(response: reqwest::Response, url: &str) -> Result<T> {
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        bail!("brainy answered {status} to {url}: {}", text.trim());
    }
    response
        .json()
        .await
        .with_context(|| format!("{url} answered something else"))
}

fn http() -> Result<reqwest::Client> {
    Ok(crate::remote::http_builder()
        .timeout(Duration::from_secs(30))
        .build()?)
}

fn random(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| anyhow::anyhow!("no randomness: {e}"))?;
    Ok(b64(&buf))
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_s256_base64url() {
        // As brainy checks it (`s256` in its oauth.ts), computed apart with
        // Python's hashlib and base64.urlsafe_b64encode, padding cut.
        let verifier = "dBjftJeZ4CVP-mJ0kjfGgHCuSi-ZKrcqY55aTjp1H4I";
        assert_eq!(
            b64(&Sha256::digest(verifier.as_bytes())),
            "vqXJKNxxENzF2dULH860dhESceURxP6L6_MBLqHKXy8"
        );
        assert_eq!(random(32).unwrap().len(), 43);
    }

    #[tokio::test]
    async fn reads_the_target_of_a_get() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let client = tokio::spawn(async move {
            let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(b"GET /callback?code=a&state=b HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        });
        let (mut stream, _) = listener.accept().await.unwrap();
        assert_eq!(
            request_target(&mut stream).await.as_deref(),
            Some("/callback?code=a&state=b")
        );
        respond(&mut stream, "200 OK", "ok").await;
        assert!(client.await.unwrap().starts_with("HTTP/1.1 200 OK"));
    }
}
