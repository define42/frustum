//! Read-only loopback preview. Model changes go exclusively through MCP.
use crate::Shared;
use axum::{
    body::Bytes,
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::{net::TcpListener, sync::Mutex};

struct Preview {
    editor: Shared,
    // Shares the editor's Bytes allocation until the next edit.
    last: Mutex<Option<(u64, Bytes)>>,
}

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
        .with_state(Arc::new(Preview {
            editor,
            last: Mutex::new(None),
        }));
    tokio::spawn(async move {
        if let Err(e) = axum::serve(socket, app).await {
            eprintln!("Preview stopped: {e}");
        }
    });
    Ok(format!("http://{addr}/"))
}

async fn state(State(preview): State<Arc<Preview>>) -> Json<Value> {
    let e = preview.editor.lock().await;
    if e.model.parts.is_empty() {
        preview.last.lock().await.take();
    }
    Json(json!({"name":e.model.title(),"brickCount":e.model.parts.len(),"revision":e.revision}))
}

async fn model(State(preview): State<Arc<Preview>>, headers: HeaderMap) -> Response {
    tokio::task::spawn_blocking(move || {
        let mut e = preview.editor.blocking_lock();
        let data = match e.glb() {
            Ok(data) => data,
            Err(msg) => return (StatusCode::NOT_FOUND, msg).into_response(),
        };
        let revision = e.revision;
        let previous = preview
            .last
            .blocking_lock()
            .replace((revision, data.clone()));
        drop(e); // Do not block edits while comparing the two snapshots.

        let base = headers
            .get("x-frustum-base")
            .and_then(|v| v.to_str().ok()?.parse().ok());
        match delta(previous, base, revision, &data) {
            Some((ranges, body)) => (
                [
                    (
                        "content-type",
                        "application/vnd.frustum.glb-delta".to_string(),
                    ),
                    ("x-frustum-revision", revision.to_string()),
                    ("x-frustum-delta", ranges),
                ],
                body,
            )
                .into_response(),
            None => (
                [
                    ("content-type", "model/gltf-binary".to_string()),
                    ("x-frustum-revision", revision.to_string()),
                ],
                data,
            )
                .into_response(),
        }
    })
    .await
    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

// Keep all GLB headers verbatim. Compare JSON and BIN independently so a
// longer scene description can still reuse the entire binary mesh buffer.
fn delta(
    previous: Option<(u64, Bytes)>,
    base: Option<u64>,
    revision: u64,
    data: &[u8],
) -> Option<(String, Vec<u8>)> {
    let (id, old) = previous?;
    if base? != id || id.checked_add(1)? != revision {
        return None;
    }
    let chunks = |glb: &[u8]| {
        let end = 20 + u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        [20..end, end + 8..glb.len()]
    };
    // Each copy is [destination offset, source offset, length]. The body
    // contains only the intervening literals, in output order.
    let mut copies = Vec::new();
    let mut size = data.len();
    for (a, b) in chunks(&old).into_iter().zip(chunks(data)) {
        let left = &old[a.clone()];
        let right = &data[b.clone()];
        let common = left.len().min(right.len());
        let prefix = if left[..common] == right[..common] {
            common
        } else {
            left.iter().zip(right).take_while(|(l, r)| l == r).count()
        };
        let suffix = left[prefix..]
            .iter()
            .rev()
            .zip(right[prefix..].iter().rev())
            .take_while(|(l, r)| l == r)
            .count();
        if prefix > 0 {
            copies.push([b.start, a.start, prefix]);
        }
        if suffix > 0 {
            copies.push([b.end - suffix, a.end - suffix, suffix]);
        }
        size -= prefix + suffix;
    }
    let header = json!({"base":id,"length":old.len(),"copies":copies}).to_string();
    if size + header.len() + 40 >= data.len() {
        return None;
    }
    let mut body = Vec::with_capacity(size);
    let mut start = 0;
    for [to, _, len] in copies {
        body.extend_from_slice(&data[start..to]);
        start = to + len;
    }
    body.extend_from_slice(&data[start..]);
    Some((header, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{blueprint::Part, glb};
    use frustum_brick::Brick;

    fn snapshot(widths: &[u8]) -> Bytes {
        let parts: Vec<_> = widths
            .iter()
            .enumerate()
            .map(|(z, &width)| Part {
                finish: Default::default(),
                brick: Brick::new(width, 1),
                pos: [0, 0, z as i32],
                color: 0,
                instance_id: None,
            })
            .collect();
        glb::encode(&parts, &[("Red".into(), 0xff0000)])
            .unwrap()
            .0
            .into()
    }

    #[test]
    fn deltas_recreate_complete_glbs_after_inserts_and_deletions() {
        let first = snapshot(&[2, 4]);
        for second in [snapshot(&[2, 2, 4]), snapshot(&[2, 1, 4]), snapshot(&[2])] {
            for (old, new) in [(&first, &second), (&second, &first)] {
                let (header, mut bytes) = delta(Some((7, old.clone())), Some(7), 8, new).unwrap();
                assert!(bytes.len() + header.len() < new.len());
                let mut meta: Value = serde_json::from_str(&header).unwrap();
                assert_eq!(meta["base"], 7);
                assert_eq!(meta["length"], old.len());
                let copies: Vec<[usize; 3]> =
                    serde_json::from_value(meta["copies"].take()).unwrap();
                for [to, from, count] in copies {
                    bytes.splice(to..to, old[from..from + count].iter().copied());
                }
                assert_eq!(bytes.as_slice(), new.as_ref());
            }
        }
    }

    #[test]
    fn only_patch_the_requested_immediate_predecessor() {
        let old = Some((7, snapshot(&[2, 4])));
        let new = snapshot(&[2, 4, 2]);
        assert!(delta(None, Some(7), 8, &new).is_none());
        for (base, revision) in [(None, 8), (Some(6), 8), (Some(7), 7), (Some(7), 9)] {
            assert!(delta(old.clone(), base, revision, &new).is_none());
        }
    }
}
