//! Single-administrator OAuth for the public MCP transport. Only short-lived
//! authorization codes need process-local state, to prevent a second exchange.
mod tokens;

use crate::secret;
use axum::{
    extract::{DefaultBodyLimit, Query, State},
    http::{header, HeaderMap, StatusCode, Uri},
    middleware,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Form, Json, Router,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
    Engine,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokens::{Signer, Token};

const REDIRECT: &str = "https://chatgpt.com/connector_platform_oauth_redirect";
const ACCESS_TTL: u64 = 15 * 60;
const REFRESH_TTL: u64 = 30 * 24 * 60 * 60;
const CODE_TTL: u64 = 60;
const MAX_CODES: usize = 256;

pub(super) struct OAuth {
    admin: Arc<str>,
    issuer: String,
    resource: String,
    challenge: String,
    signer: Signer,
    codes: Mutex<HashMap<String, Pending>>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_secs()
}

impl OAuth {
    pub fn from_env(admin: Arc<str>) -> Result<Option<Arc<Self>>, String> {
        let key = match env::var("FRUSTUM_OAUTH_SIGNING_KEY") {
            Err(env::VarError::NotPresent) => return Ok(None),
            Ok(s) if s.is_empty() => return Ok(None),
            Ok(s) => s,
            Err(_) => return Err("Invalid FRUSTUM_OAUTH_SIGNING_KEY".into()),
        };
        let issuer = env::var("FRUSTUM_OAUTH_ISSUER")
            .map_err(|_| "Set FRUSTUM_OAUTH_ISSUER to the public HTTPS origin")?;
        Ok(Some(Arc::new(Self::new(admin, &key, &issuer)?)))
    }

    fn new(admin: Arc<str>, key: &str, issuer: &str) -> Result<Self, String> {
        if key.len() < 32 || !key.bytes().all(|b| b.is_ascii_graphic()) || key == &*admin {
            return Err("FRUSTUM_OAUTH_SIGNING_KEY must be an independent random secret of at least 32 visible ASCII characters".into());
        }
        // Never generate discovery URLs or token audiences from proxy headers.
        let issuer = issuer.strip_suffix('/').unwrap_or(issuer);
        let invalid = "FRUSTUM_OAUTH_ISSUER must be an HTTPS origin such as https://example.org";
        let uri: Uri = issuer.parse().map_err(|_| invalid)?;
        let authority = uri.authority().ok_or(invalid)?.as_str();
        if issuer != format!("https://{authority}")
            || uri.host().is_none_or(str::is_empty)
            || !authority
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-:".contains(&b))
            || (authority.contains(':') && uri.port_u16().is_none_or(|p| p == 0))
        {
            return Err(invalid.into());
        }
        let resource = format!("{issuer}/mcp");
        let challenge = format!(
            r#"Bearer realm="frustum-mcp", resource_metadata="{issuer}/.well-known/oauth-protected-resource/mcp", scope="mcp""#
        );
        let signer = Signer::new(key, issuer, &resource, REDIRECT);
        Ok(Self {
            admin,
            issuer: issuer.to_owned(),
            resource,
            challenge,
            signer,
            codes: Mutex::new(HashMap::new()),
        })
    }

    pub fn challenge(&self) -> &str {
        &self.challenge
    }

    pub fn accepts(&self, value: &str) -> bool {
        self.signer
            .token("access", value, now())
            .is_some_and(|t| matches!(t.scope.as_str(), "mcp" | "mcp offline_access"))
    }

    pub fn router(self: Arc<Self>) -> Router {
        Router::new()
            .route("/.well-known/oauth-protected-resource/mcp", get(protected))
            .route("/.well-known/oauth-protected-resource", get(protected))
            .route("/.well-known/oauth-authorization-server", get(discovery))
            .route("/oauth/register", post(register))
            .route("/oauth/authorize", get(authorize).post(consent))
            .route("/oauth/token", post(exchange))
            .layer(DefaultBodyLimit::max(16 * 1024))
            .layer(middleware::map_response(no_store))
            .with_state(self)
    }
}

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

async fn protected(State(auth): State<Arc<OAuth>>) -> Response {
    Json(json!({
        "resource":auth.resource,
        "authorization_servers":[auth.issuer],
        "scopes_supported":["mcp"],
        "bearer_methods_supported":["header"]
    }))
    .into_response()
}

async fn discovery(State(auth): State<Arc<OAuth>>) -> Response {
    let origin = &auth.issuer;
    Json(json!({
        "issuer":origin,
        "authorization_endpoint":format!("{origin}/oauth/authorize"),
        "token_endpoint":format!("{origin}/oauth/token"),
        "registration_endpoint":format!("{origin}/oauth/register"),
        "authorization_response_iss_parameter_supported":true,
        "scopes_supported":["mcp","offline_access"],
        "response_types_supported":["code"],
        "grant_types_supported":["authorization_code","refresh_token"],
        "code_challenge_methods_supported":["S256"],
        "token_endpoint_auth_methods_supported":["client_secret_basic","client_secret_post"]
    }))
    .into_response()
}

struct Error(&'static str);

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match self.0 {
            "invalid_client" => StatusCode::UNAUTHORIZED,
            "server_error" => StatusCode::INTERNAL_SERVER_ERROR,
            "temporarily_unavailable" => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::BAD_REQUEST,
        };
        let mut reply = (status, Json(json!({"error":self.0}))).into_response();
        if status == StatusCode::UNAUTHORIZED {
            reply.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                r#"Basic realm="frustum-oauth""#.parse().unwrap(),
            );
        }
        reply
    }
}

fn random() -> Result<String, Error> {
    secret().map_err(|_| Error("server_error"))
}

fn scope(value: Option<&str>) -> Result<&'static str, Error> {
    match value {
        None | Some("mcp") => Ok("mcp"),
        Some("offline_access mcp" | "mcp offline_access") => Ok("mcp offline_access"),
        _ => Err(Error("invalid_scope")),
    }
}

// A signed client ID carries the immutable registration. The confidential
// client secret is derived separately and never appears in that public ID.
#[derive(Deserialize, Serialize, Default, PartialEq, Copy, Clone)]
#[serde(rename_all = "snake_case")]
enum Method {
    #[default]
    ClientSecretBasic,
    ClientSecretPost,
}

#[derive(Deserialize, Serialize)]
struct Client {
    method: Method,
    refresh: bool,
    nonce: String,
}

#[derive(Deserialize)]
struct Registration {
    redirect_uris: Vec<String>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
    #[serde(default)]
    token_endpoint_auth_method: Method,
    scope: Option<String>,
}

async fn register(
    State(auth): State<Arc<OAuth>>,
    input: Result<Json<Registration>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, Error> {
    let Json(data) = input.map_err(|_| Error("invalid_client_metadata"))?;
    if data.redirect_uris != [REDIRECT] {
        return Err(Error("invalid_redirect_uri"));
    }
    let grants = data
        .grant_types
        .unwrap_or_else(|| vec!["authorization_code".into()]);
    let refresh = grants.iter().any(|g| g == "refresh_token");
    if data.response_types.is_some_and(|v| v != ["code"])
        || !grants.iter().any(|g| g == "authorization_code")
        || grants
            .iter()
            .any(|g| !matches!(g.as_str(), "authorization_code" | "refresh_token"))
        || !scope(data.scope.as_deref()).is_ok_and(|s| s == "mcp" || refresh)
    {
        return Err(Error("invalid_client_metadata"));
    }
    let method = data.token_endpoint_auth_method;
    let id = auth.signer.sign(
        "client",
        &Client {
            method,
            refresh,
            nonce: random()?,
        },
    );
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "client_id":id, "client_secret":auth.signer.client_secret(&id),
            "client_id_issued_at":now(), "client_secret_expires_at":0,
            "token_endpoint_auth_method":method, "grant_types":grants,
            "response_types":["code"], "redirect_uris":[REDIRECT],
            "scope":if refresh {"mcp offline_access"} else {"mcp"}
        })),
    )
        .into_response())
}

#[derive(Deserialize)]
struct Authorization {
    client_id: String,
    redirect_uri: String,
    response_type: String,
    resource: String,
    scope: Option<String>,
    state: Option<String>,
    code_challenge_method: String,
    code_challenge: String,
}

#[derive(Serialize, Deserialize)]
struct Pending {
    client_id: String,
    scope: String,
    state: Option<String>,
    challenge: String,
    exp: u64,
}

fn callback(auth: &OAuth, state: Option<&str>, key: &str, value: &str) -> Response {
    let mut query = form_urlencoded::Serializer::new(String::new());
    query
        .append_pair(key, value)
        .append_pair("iss", &auth.issuer);
    if let Some(state) = state {
        query.append_pair("state", state);
    }
    Redirect::to(&format!("{REDIRECT}?{}", query.finish())).into_response()
}

fn same_host(auth: &OAuth, headers: &HeaderMap) -> bool {
    headers
        .get(header::HOST)
        .is_some_and(|host| host == &auth.issuer["https://".len()..])
}

async fn authorize(
    State(auth): State<Arc<OAuth>>,
    headers: HeaderMap,
    Query(args): Query<Authorization>,
) -> Result<Response, Error> {
    let client = auth
        .signer
        .verify::<Client>("client", &args.client_id)
        .ok_or(Error("invalid_request"))?;
    if !same_host(&auth, &headers)
        || args.redirect_uri != REDIRECT
        || args.state.as_ref().is_some_and(|s| s.len() > 1024)
    {
        return Err(Error("invalid_request"));
    }
    let reject = |error| Ok(callback(&auth, args.state.as_deref(), "error", error));
    if args.response_type != "code" {
        return reject("unsupported_response_type");
    }
    if args.resource != auth.resource {
        return reject("invalid_target");
    }
    let Ok(scope) = scope(args.scope.as_deref()) else {
        return reject("invalid_scope");
    };
    let refresh = client.refresh;
    if scope != "mcp" && !refresh {
        return reject("invalid_scope");
    }
    if args.code_challenge_method != "S256"
        || !B64
            .decode(&args.code_challenge)
            .is_ok_and(|hash| hash.len() == 32)
    {
        return reject("invalid_request");
    }
    let pending = Pending {
        client_id: args.client_id,
        scope: scope.to_owned(),
        state: args.state,
        challenge: args.code_challenge,
        exp: now() + 300,
    };
    // Only the URL-safe signed value and server constants enter this HTML.
    let html = include_str!("oauth/consent.html")
        .replace("@@REQUEST@@", &auth.signer.sign("consent", &pending))
        .replace("@@REDIRECT@@", REDIRECT)
        .replace(
            "@@DURATION@@",
            if refresh {
                "ChatGPT can renew access for up to 30 days without asking again."
            } else {
                "Access expires after 15 minutes."
            },
        );
    Ok(([
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self' https://chatgpt.com"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::REFERRER_POLICY, "same-origin"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ], Html(html)).into_response())
}

#[derive(Deserialize)]
struct Decision {
    request: String,
    decision: String,
    #[serde(default)]
    token: String,
}

async fn consent(
    State(auth): State<Arc<OAuth>>,
    headers: HeaderMap,
    form: Result<Form<Decision>, axum::extract::rejection::FormRejection>,
) -> Result<Response, Error> {
    if !same_host(&auth, &headers)
        || !headers
            .get(header::ORIGIN)
            .is_some_and(|v| v == auth.issuer.as_str())
    {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    let Form(form) = form.map_err(|_| Error("invalid_request"))?;
    let time = now();
    let mut pending = auth
        .signer
        .verify::<Pending>("consent", &form.request)
        .filter(|p| p.exp > time)
        .ok_or(Error("invalid_request"))?;
    match form.decision.as_str() {
        "deny" => {
            return Ok(callback(
                &auth,
                pending.state.as_deref(),
                "error",
                "access_denied",
            ))
        }
        "allow" => {}
        _ => return Err(Error("invalid_request")),
    }
    if !bool::from(form.token.as_bytes().ct_eq(auth.admin.as_bytes())) {
        return Ok((
            StatusCode::FORBIDDEN,
            "Invalid administrator token. Go back to try again.",
        )
            .into_response());
    }
    let code = random()?;
    pending.exp = time + CODE_TTL;
    let state = pending.state.take();
    let mut codes = auth.codes.lock().map_err(|_| Error("server_error"))?;
    codes.retain(|_, entry| entry.exp > time);
    if codes.len() >= MAX_CODES {
        return Err(Error("temporarily_unavailable"));
    }
    codes.insert(code.clone(), pending);
    Ok(callback(&auth, state.as_deref(), "code", &code))
}

#[derive(Deserialize)]
struct Exchange {
    grant_type: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    resource: Option<String>,
    scope: Option<String>,
    code: Option<String>,
    code_verifier: Option<String>,
    redirect_uri: Option<String>,
    refresh_token: Option<String>,
}

impl Exchange {
    fn authenticate(
        &self,
        headers: &HeaderMap,
        signer: &Signer,
    ) -> Result<(String, Client), Error> {
        let invalid = || Error("invalid_client");
        let mut credentials = headers.get_all(header::AUTHORIZATION).iter();
        let (id, password, method) = if let Some(header) = credentials.next() {
            if credentials.next().is_some() || self.client_secret.is_some() {
                return Err(invalid());
            }
            let (scheme, encoded) = header
                .to_str()
                .ok()
                .and_then(|v| v.split_once(' '))
                .ok_or_else(invalid)?;
            if !scheme.eq_ignore_ascii_case("Basic") {
                return Err(invalid());
            }
            // Generated IDs and secrets contain only unreserved URI characters.
            let decoded = STANDARD.decode(encoded).map_err(|_| invalid())?;
            let pair = std::str::from_utf8(&decoded).map_err(|_| invalid())?;
            let (id, password) = pair.split_once(':').ok_or_else(invalid)?;
            if self.client_id.as_deref().is_some_and(|v| v != id) {
                return Err(invalid());
            }
            (
                id.to_owned(),
                password.to_owned(),
                Method::ClientSecretBasic,
            )
        } else {
            (
                self.client_id.clone().ok_or_else(invalid)?,
                self.client_secret.clone().ok_or_else(invalid)?,
                Method::ClientSecretPost,
            )
        };
        let client: Client = signer.verify("client", &id).ok_or_else(invalid)?;
        if method != client.method
            || !bool::from(
                password
                    .as_bytes()
                    .ct_eq(signer.client_secret(&id).as_bytes()),
            )
        {
            return Err(invalid());
        }
        Ok((id, client))
    }
}

fn matches_pkce(verifier: &str, challenge: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        && bool::from(
            B64.encode(Sha256::digest(verifier.as_bytes()))
                .as_bytes()
                .ct_eq(challenge.as_bytes()),
        )
}

async fn exchange(
    State(auth): State<Arc<OAuth>>,
    headers: HeaderMap,
    input: Result<Form<Exchange>, axum::extract::rejection::FormRejection>,
) -> Result<Response, Error> {
    let Form(form) = input.map_err(|_| Error("invalid_request"))?;
    let (id, client) = form.authenticate(&headers, &auth.signer)?;
    if form
        .resource
        .as_deref()
        .is_some_and(|target| target != auth.resource)
    {
        return Err(Error("invalid_target"));
    }
    let time = now();
    let invalid = || Error("invalid_grant");
    let (granted, expires_in, issue_refresh) = match form.grant_type.as_str() {
        "authorization_code" => {
            if form.resource.is_none() || form.refresh_token.is_some() {
                return Err(Error("invalid_request"));
            }
            let code = form.code.as_deref().ok_or_else(invalid)?;
            // Atomically consume the code before validating its bindings.
            let pending = auth
                .codes
                .lock()
                .map_err(|_| Error("server_error"))?
                .remove(code)
                .ok_or_else(invalid)?;
            if pending.exp <= time
                || pending.client_id != id
                || form.redirect_uri.as_deref() != Some(REDIRECT)
                || !matches_pkce(
                    form.code_verifier.as_deref().unwrap_or_default(),
                    &pending.challenge,
                )
            {
                return Err(invalid());
            }
            (pending.scope, ACCESS_TTL, client.refresh)
        }
        "refresh_token" => {
            if !client.refresh || form.code.is_some() {
                return Err(invalid());
            }
            let refresh = auth
                .signer
                .token(
                    "refresh",
                    form.refresh_token.as_deref().ok_or_else(invalid)?,
                    time,
                )
                .filter(|token| token.client_id == id)
                .ok_or_else(invalid)?;
            // The original refresh token remains valid until its absolute expiry.
            (refresh.scope, ACCESS_TTL.min(refresh.exp - time), false)
        }
        _ => return Err(Error("unsupported_grant_type")),
    };
    let requested = scope(form.scope.as_deref().or(Some(&granted)))?;
    if requested != "mcp" && requested != granted {
        return Err(Error("invalid_scope"));
    }
    let token = Token {
        client_id: id,
        scope: requested.to_owned(),
        exp: time + expires_in,
        nonce: random()?,
    };
    let mut result = json!({
        "access_token":auth.signer.sign("access", &token),
        "token_type":"Bearer", "expires_in":expires_in, "scope":requested,
    });
    if issue_refresh {
        let refresh = Token {
            exp: time + REFRESH_TTL,
            ..token
        };
        result["refresh_token"] = json!(auth.signer.sign("refresh", &refresh));
    }
    Ok(Json(result).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_requires_a_distinct_key_and_pinned_https_origin() {
        let admin: Arc<str> = "a".repeat(64).into();
        let key = "k".repeat(64);
        let origin = "https://example.org";
        assert!(OAuth::new(admin.clone(), &admin, origin).is_err());
        assert!(OAuth::new(admin.clone(), "short", origin).is_err());
        for malformed in [
            "http://example.org",
            "https://name@example.org",
            "https://example.org/mcp",
            "https://example.org?x=1",
            "https://example.org:invalid",
        ] {
            assert!(OAuth::new(admin.clone(), &key, malformed).is_err());
        }
        let auth = OAuth::new(admin, &key, "https://example.org/").unwrap();
        assert_eq!(auth.resource, "https://example.org/mcp");
    }

    #[test]
    fn pkce_matches_the_rfc7636_s256_example() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(matches_pkce(verifier, challenge));
        for bad in ["short", &"a".repeat(129), &"+".repeat(43)] {
            let hash = B64.encode(Sha256::digest(bad.as_bytes()));
            assert!(!matches_pkce(bad, &hash));
        }
    }
}
