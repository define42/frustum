use crate::{
    blueprint::Model,
    editor::{origin_mm, Editor},
};
use axum::body::Bytes;
use base64::{engine::general_purpose::STANDARD, Engine};
use rmcp::model::{CallToolResult, ContentBlock, ResourceContents};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Format {
    Json,
    Glb,
    Stl,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Export {
    /// JSON placements for editing, GLB in metres, or assembly STL in millimetres.
    format: Format,
    /// Optional file stem, ASCII letters, digits, hyphens and underscores only.
    name: Option<String>,
    /// Also return the file as an embedded MCP resource. Defaults to false.
    embed: Option<bool>,
}

pub fn export(editor: &mut Editor, dir: &Path, args: Export) -> Result<CallToolResult, String> {
    if editor.model.parts.is_empty() {
        return Err("Add a brick before exporting".into());
    }
    let stem = args
        .name
        .unwrap_or_else(|| format!("frustum-r{}", editor.revision));
    let (ext, mime, bytes) = match args.format {
        Format::Json => (
            "json",
            "application/json",
            Bytes::from(editor.model.resolved_json().map_err(|e| e.to_string())?),
        ),
        Format::Glb => ("glb", "model/gltf-binary", editor.glb()?),
        Format::Stl => ("stl", "model/stl", Bytes::from(stl(&editor.model)?)),
    };
    let (path, name) = write_file(dir, &stem, ext, &bytes)?;
    let mut result = CallToolResult::structured(json!({
        "path":path, "byteLength":bytes.len(),"format":ext,"revision":editor.revision,
        "brickCount":editor.model.parts.len()
    }));
    if args.embed.unwrap_or(false) {
        let uri = format!("frustum://exports/{name}");
        let resource = match args.format {
            Format::Json => ResourceContents::text(std::str::from_utf8(&bytes).unwrap(), uri),
            _ => ResourceContents::blob(STANDARD.encode(&bytes), uri),
        };
        result
            .content
            .push(ContentBlock::resource(resource.with_mime_type(mime)));
    }
    Ok(result)
}

pub(crate) fn valid_stem(stem: &str, max_len: usize) -> bool {
    !stem.is_empty()
        && stem.len() <= max_len
        && stem
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub(crate) fn write_file(
    dir: &Path,
    stem: &str,
    ext: &str,
    bytes: &[u8],
) -> Result<(std::path::PathBuf, String), String> {
    if !valid_stem(stem, 100) {
        return Err(
            "Use a 1–100 character file stem with letters, digits, hyphens or underscores".into(),
        );
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // create_new never replaces an existing export or follows a file symlink.
    let mut name = format!("{stem}.{ext}");
    let mut suffix = 1;
    let (path, mut file) = loop {
        let path = dir.join(&name);
        match fs::File::create_new(&path) {
            Ok(f) => break (path, f),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && suffix < 10000 => {
                suffix += 1;
                name = format!("{stem}-{suffix}.{ext}");
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    if let Err(e) = file.write_all(bytes) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(e.to_string());
    }
    Ok((path, name))
}

// STL represents the individual closed shells at their assembled positions.
// Keep the library's Z-up millimetre convention and use print-quality meshes.
fn stl(model: &Model) -> Result<Vec<u8>, String> {
    let mut data = vec![0; 84];
    for p in &model.parts {
        let [dx, dy, dz] = origin_mm(p).map(|v| v as f32);
        let mesh = p.brick.print_mesh().map_err(|e| e.to_string())?;
        for (face, normals) in mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(mesh.normals.as_chunks::<3>().0)
        {
            let [nx, ny, nz] = normals[0];
            for v in [nx, -nz, ny] {
                data.extend_from_slice(&v.to_le_bytes());
            }
            for &[x, y, z] in face {
                for v in [x + dx, -(z + dz), y + dy] {
                    data.extend_from_slice(&v.to_le_bytes());
                }
            }
            data.extend_from_slice(&[0, 0]);
        }
    }
    let count = ((data.len() - 84) / 50) as u32;
    data[80..84].copy_from_slice(&count.to_le_bytes());
    Ok(data)
}
