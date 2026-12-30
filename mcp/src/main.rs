#![forbid(unsafe_code)]

use frustum_mcp::Frustum;
use rmcp::ServiceExt;
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut input = None;
    let mut content_dir = None;
    let mut live_server = None;
    let mut live_token = None;
    let mut output_dir = PathBuf::from("frustum-exports");
    let mut port = Some(0_u16);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--input" => input = Some(args.next().ok_or("Missing --input JSON file")?),
            "--output-dir" => output_dir = args.next().ok_or("Missing --output-dir path")?.into(),
            "--content-dir" => content_dir = Some(args.next().ok_or("Missing --content-dir path")?),
            "--live-server" => live_server = Some(args.next().ok_or("Missing --live-server URL")?),
            "--live-token-file" => {
                live_token = Some(args.next().ok_or("Missing --live-token-file path")?)
            }
            "--no-preview" => port = None,
            "--preview-port" => port = Some(args.next().ok_or("Missing port")?.parse()?),
            "--help" | "-h" => {
                println!("frustum-mcp [--input blueprint.json] [--output-dir frustum-exports] [--content-dir DIR] [--live-server http://127.0.0.1:8080 --live-token-file ABSOLUTE_PATH] [--preview-port PORT | --no-preview]\nRun as an MCP stdio server. The read-only viewer uses an available loopback port by default.");
                return Ok(());
            }
            _ => return Err(format!("Unknown option {flag}").into()),
        }
    }
    let input = input.map(std::fs::read_to_string).transpose()?;
    let content = content_dir.map(frustum_content::Store::open).transpose()?;
    let mut server = Frustum::new(
        input.as_deref(),
        std::env::current_dir()?.join(output_dir),
        content,
    )?;
    match (live_server, live_token) {
        (None, None) => {}
        (Some(url), Some(token)) => server = server.with_live_server(&url, token.as_ref())?,
        _ => return Err("Supply --live-server and --live-token-file together".into()),
    }
    if let Some(port) = port {
        let url = server.start_preview(port).await?;
        eprintln!("Frustum preview at {url}");
    }
    server
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}
