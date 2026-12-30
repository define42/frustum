//! One authenticated editor shared across Streamable HTTP requests.
//! All tools and their schemas come from the same handler as the stdio server.
use super::{authorized, bearer, oauth::OAuth, Server};
use axum::{
    extract::{Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
};
use frustum_content::Store;
use frustum_mcp::Frustum;
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
};
use std::{env, path::Path, sync::Arc};

pub struct RemoteMcp {
    auth: Auth,
    editor: Frustum,
}

#[derive(Clone)]
struct Auth {
    token: Arc<str>,
    oauth: Option<Arc<OAuth>>,
}

impl RemoteMcp {
    pub fn from_env(db: &Path, source: &Path) -> Result<Option<Self>, String> {
        let token =
            match env::var("FRUSTUM_MCP_TOKEN") {
                Err(env::VarError::NotPresent) => return Ok(None),
                Ok(token) if token.trim().is_empty() => return Ok(None),
                Ok(token) if token.bytes().all(|b| b.is_ascii_graphic()) => token,
                _ => return Err(
                    "FRUSTUM_MCP_TOKEN must contain only visible ASCII characters without spaces"
                        .into(),
                ),
            };
        let token = Arc::<str>::from(token);
        let oauth = OAuth::from_env(token.clone())?;
        let root = env::current_dir()
            .map_err(|e| e.to_string())?
            .join(db)
            .parent()
            .ok_or("Missing database directory")?
            .join("mcp");
        let content = Store::open_or_seed(root.join("content"), source)?;
        let editor = Frustum::new(None, root.join("exports"), Some(content))?;
        Ok(Some(Self {
            auth: Auth { token, oauth },
            editor,
        }))
    }

    pub(super) fn router(self, server: Arc<Server>) -> Router {
        let editor = Arc::new(self.editor.with_live(move |op| {
            let server = server.clone();
            async move { server.admin(op).await.ok_or("Server stopping")? }
        }));
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(16 * 1024 * 1024)
            // App Platform assigns the public hostname. Reject all browser origins
            // and authenticate every request before it reaches the transport.
            .disable_allowed_hosts();
        let service: StreamableHttpService<Arc<Frustum>, LocalSessionManager> =
            StreamableHttpService::new(move || Ok(editor.clone()), Default::default(), config);
        let oauth = self.auth.oauth.clone();
        let routes = Router::new()
            .route_service("/mcp", service)
            .route_layer(middleware::from_fn_with_state(self.auth, authenticate));
        match oauth {
            Some(provider) => routes.merge(provider.router()),
            None => routes,
        }
    }
}

async fn authenticate(State(auth): State<Auth>, mut req: Request, next: Next) -> Response {
    if req.headers().contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !authorized(req.headers(), &auth.token)
        && !auth
            .oauth
            .as_ref()
            .is_some_and(|oauth| bearer(req.headers()).is_some_and(|value| oauth.accepts(value)))
    {
        let challenge = auth
            .oauth
            .as_ref()
            .map_or(r#"Bearer realm="frustum-mcp""#, |oauth| oauth.challenge());
        return (
            StatusCode::UNAUTHORIZED,
            [
                (header::WWW_AUTHENTICATE, challenge),
                (header::CACHE_CONTROL, "no-store"),
            ],
        )
            .into_response();
    }
    req.headers_mut().remove(header::AUTHORIZATION);
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
