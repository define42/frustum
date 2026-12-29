//! Read-only loopback preview. Model changes go exclusively through MCP.
use crate::Shared;
use axum::{
    extract::{Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use tokio::net::TcpListener;

pub async fn start(editor: Shared, port: u16) -> std::io::Result<String> {
    let socket = TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = socket.local_addr()?;
    let host = addr.to_string();
    let local = format!("localhost:{}", addr.port());
    let html = include_str!("../../examples/tree/viewer.html")
        .replace("TREE_DATA", "")
        .replace("MODEL_TITLE", "Live preview")
        .replace("SEED_VALUE", "");
    let app = Router::new()
        .route("/", get(|| async move { Html(html) }))
        .route("/state.json", get(state))
        .route("/model.glb", get(model))
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            let allowed = request
                .headers()
                .get(header::HOST)
                .is_some_and(|h| h == host.as_str() || h == local.as_str());
            async move {
                if !allowed {
                    return StatusCode::FORBIDDEN.into_response();
                }
                let mut response = next.run(request).await;
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response.headers_mut().insert(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                );
                response
            }
        }))
        .with_state(editor);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(socket, app).await {
            eprintln!("Preview stopped: {e}");
        }
    });
    Ok(format!("http://{addr}/"))
}

async fn state(State(editor): State<Shared>) -> Json<Value> {
    let e = editor.lock().await;
    Json(json!({"name":e.model.title(),"brickCount":e.model.parts.len(),"revision":e.revision}))
}

async fn model(State(editor): State<Shared>) -> Response {
    tokio::task::spawn_blocking(move || {
        let mut e = editor.blocking_lock();
        match e.glb() {
            Ok(data) => (
                [
                    ("content-type", "model/gltf-binary".to_string()),
                    ("x-frustum-revision", e.revision.to_string()),
                ],
                data,
            )
                .into_response(),
            Err(msg) => (StatusCode::NOT_FOUND, msg).into_response(),
        }
    })
    .await
    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
