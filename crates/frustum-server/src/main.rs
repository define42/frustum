#![forbid(unsafe_code)]

mod benchmark;
mod game;
mod net;
mod performance;
mod screenshots;
mod store;

use frustum_content::Pack;
use frustum_world::World;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

fn secret() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn token_file(path: &Path) -> Result<String, String> {
    let mut opts = fs::OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(path) {
        Ok(mut f) => {
            let token = secret()?;
            writeln!(f, "{token}").map_err(|e| e.to_string())?;
            Ok(token)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let file = fs::read_to_string(path).map_err(|e| e.to_string())?;
            let token = file.strip_suffix('\n').unwrap_or(&file);
            if token.len() != 64
                || !token
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            {
                return Err("Invalid live token file".into());
            }
            Ok(token.to_owned())
        }
        Err(e) => Err(e.to_string()),
    }
}

// A broad natural grassland with clear walking routes around the spawn.
const DEFAULT_SEED: u32 = 201;

const HELP: &str = "frustum-server [--bind 127.0.0.1:8080] [--assets target/world]
    [--db frustum-data/world.sqlite3] [--token-file frustum-data/live.token]
    [--world FILE | --seed N] [--spawn X Z]
    [--mcp-content examples/world/content]

Run npm run world for the viewer and npm run studio for optional Brick Studio at /studio.
An existing database retains its world.
Set FRUSTUM_MCP_TOKEN to enable the authenticated MCP server at /mcp.
Add FRUSTUM_OAUTH_SIGNING_KEY and FRUSTUM_OAUTH_ISSUER for ChatGPT OAuth.";

// Read the version from the exact document served at /. A server restart
// or a world edit must not change the version of an existing client build.
fn client_version(html: &str) -> Option<&str> {
    let (_, rest) = html.split_once(r#"<meta name="frustum-version" content=""#)?;
    let (version, _) = rest.split_once('"')?;
    valid_version(version).then_some(version)
}

fn valid_version(version: &str) -> bool {
    let Some((time, suffix)) = version.split_once('-') else {
        return false;
    };
    time.len() == 13
        && time.bytes().all(|b| b.is_ascii_digit())
        && suffix.len() == 16
        && suffix
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut bind = "127.0.0.1:8080".to_owned();
    let mut assets = PathBuf::from("target/world");
    let mut db = PathBuf::from("frustum-data/world.sqlite3");
    let mut mcp_content = PathBuf::from("examples/world/content");
    let mut token = PathBuf::from("frustum-data/live.token");
    let (mut world, mut seed, mut spawn) = (None::<PathBuf>, None, None);
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("Missing argument for {flag}"))
        };
        match flag.as_str() {
            "--bind" => bind = value()?,
            "--assets" => assets = value()?.into(),
            "--db" => db = value()?.into(),
            "--mcp-content" => mcp_content = value()?.into(),
            "--token-file" => token = value()?.into(),
            "--world" => world = Some(value()?.into()),
            "--seed" => seed = Some(value()?.parse()?),
            "--spawn" => spawn = Some([value()?.parse()?, value()?.parse()?]),
            "-h" | "--help" => {
                println!("{HELP}\nDefault world seed is {DEFAULT_SEED} (grassland start).");
                return Ok(());
            }
            _ => return Err(format!("Unknown option {flag}\n{HELP}").into()),
        }
    }
    if seed.is_some() && world.is_some() {
        return Err("Use either --seed or --world".into());
    }
    let html = fs::read_to_string(assets.join("index.html"))
        .map_err(|e| format!("Cannot read world viewer. Run npm run world. {e}"))?;
    if !html.contains("data-multiplayer") || !html.contains("<html lang=\"en\">") {
        return Err("Rebuild the viewer with npm run world".into());
    }
    let version = client_version(&html)
        .ok_or("Missing or invalid client version. Rebuild the viewer with npm run world")?
        .to_owned();
    let html = html.replacen(
        "<html lang=\"en\">",
        "<html lang=\"en\" data-multiplayer>",
        1,
    );
    // Existing game-only asset directories can still run without Brick Studio.
    let studio = match fs::read(assets.join("studio.html")) {
        Ok(page) => Some(page),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Cannot read Brick Studio: {e}").into()),
    };
    let bytes = fs::read(assets.join("world.frcp"))?;
    let spawn = spawn.unwrap_or(if world.is_none() && seed.is_none() {
        [4., 36.]
    } else {
        [4., 4.]
    });
    let initial = || {
        let pack = Pack::from_bytes(&bytes)?;
        let initial = match world {
            None => World::configured(seed.unwrap_or(DEFAULT_SEED), pack)?,
            Some(source) => {
                let json = fs::read(&source)
                    .map_err(|e| format!("Cannot read {}. {e}", source.display()))?;
                World::restore(
                    serde_json::from_slice(&json).map_err(|e| e.to_string())?,
                    pack,
                )?
            }
        };
        initial.spawn_player(spawn)?;
        Ok(initial.changes().clone())
    };
    for path in [&token, &db] {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
    }
    let listener = tokio::net::TcpListener::bind(bind).await?;
    // Validate the MCP source before creating a world. Only install it once
    // the saved world, pack and spawn are known to be usable.
    let remote = net::PreparedMcp::from_env(&db, &mcp_content)?;
    let admin_token = token_file(&token)?;
    let game = game::Game::open(&db, &bytes, initial, spawn)?;
    let remote = remote.map(net::PreparedMcp::open).transpose()?;
    println!(
        "Frustum listening on http://{}\nClient {version}\nDatabase {}\nLocal MCP token file {}",
        listener.local_addr()?,
        db.display(),
        token.display()
    );
    if remote.is_some() {
        println!("Remote MCP enabled at /mcp (bearer authentication required)");
    }
    net::serve(listener, html, studio, version, admin_token, remote, game).await?;
    Ok(())
}
