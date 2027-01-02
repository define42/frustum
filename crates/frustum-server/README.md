# frustum-server

Play in a shared Frustum world with up to 32 simultaneous guests. The Rust server owns the clock, player movement, mining, doors and world edits. The [wgpu renderer](../frustum-renderer) runs in each browser. It draws the terrain, minifigures and player labels. The server needs no GPU.

<img src="../../docs/grassland-multiplayer.png" alt="Two players on open grassland facing snow-covered hills" width="720">

## Run with Docker

From the repository root, build and start the game with Docker.

```sh
docker build -t frustum-server .
docker run --rm --name frustum-server -p 127.0.0.1:8080:8080 \
  -v frustum-data:/app/frustum-data frustum-server
```

Open [the game](http://127.0.0.1:8080/) in two tabs. The Rust server listens on `0.0.0.0:8080` inside the container for HTTP, WebSockets and [health checks](http://127.0.0.1:8080/health). The port mapping above limits access to the Docker host. The image includes the compiled viewer, [Brick Studio](http://127.0.0.1:8080/studio), content pack and optional Harbor Row save. Node.js runs only during the build.

The named volume keeps the SQLite world, checkpoints and private token when you replace the container. Use a fresh volume and append `--seed 17427` to the run command to try a different world. If using a bind mount, make the directory writable by UID 10001. For [live MCP editing](#live-mcp-editing) from the host, export `FRUSTUM_MCP_TOKEN` and add `-e FRUSTUM_MCP_TOKEN` before the image name in the run command.

## Test on DigitalOcean App Platform

[The app spec](../../.do/app.yaml) builds the Dockerfile from `define42/frustum` on `main`. One instance handles all players. The root route includes Brick Studio at `/studio` and WebSockets at `/ws`. App Platform checks `/health` on port 8080. The spec disables automatic deployment on push. After deploying, check [Brick Studio](https://frustum.oo7.dk/studio) and [the game](https://frustum.oo7.dk/) on the same host.

This configuration is for testing. App Platform [uses temporary local storage](https://docs.digitalocean.com/products/app-platform/details/limits/#storage-limits). Replacing the container or deploying again resets the world, checkpoints, MCP workspace and local token file. Anyone with the game URL can join as a guest.

To enable remote MCP, set `FRUSTUM_MCP_TOKEN` in the **frustum-server** component's environment variables as an **encrypted, runtime-only** secret. Save and deploy. Connect to `https://<your-app-domain>/mcp` with the same secret or enable [ChatGPT OAuth](#chatgpt-oauth). App Platform keeps configured secrets across deployments. The repository spec leaves their values empty. Preserve encrypted values when replacing the spec.

## ChatGPT OAuth

The hosted MCP server can authorize ChatGPT as the single Frustum administrator. The game and local stdio credentials stay separate. OAuth works without a persistent database. Use the same public HTTPS origin and signing key on every deployment.

| Runtime variable | App Platform setting | Purpose |
| --- | --- | --- |
| `FRUSTUM_MCP_TOKEN` | Encrypted secret | Existing direct bearer credential. Enter it on Frustum's approval page to grant access. |
| `FRUSTUM_OAUTH_SIGNING_KEY` | Separate encrypted secret | Signs client registrations and tokens. Generate it once with `openssl rand -hex 32`. The server requires at least 32 visible ASCII characters and rejects reuse of the admin token. |
| `FRUSTUM_OAUTH_ISSUER` | Public value | The spec uses `https://frustum.oo7.dk`. For another host, set its lowercase HTTPS origin without `/mcp`. Forward the original Host header through the TLS proxy. |

1. Configure the variables on **frustum-server**. Generate a fresh random admin token if the existing one has been shared. Keep both secrets out of Git, image builds and URLs.
2. Deploy and check `https://frustum.oo7.dk/.well-known/oauth-protected-resource/mcp` and `https://frustum.oo7.dk/.well-known/oauth-authorization-server`. Both should identify the configured issuer.
3. [Connect ChatGPT](../../mcp/README.md#chatgpt-oauth) using OAuth and dynamic client registration. Approval grants full MCP access, including world resets and player diagnostics.

An empty or absent admin token disables HTTP MCP and OAuth. An empty or absent signing key keeps HTTP MCP in direct bearer mode. When both secrets are present, invalid signing or issuer configuration stops startup.

### Credential lifetime

The server accepts confidential clients at `/oauth/register` using `client_secret_basic` or `client_secret_post`. The only allowed redirect is [ChatGPT's stable callback](https://developers.openai.com/plugins/build/auth#redirect-url), `https://chatgpt.com/connector_platform_oauth_redirect`. The authorization response includes the issuer. The flow requires S256 PKCE and a resource matching the public `/mcp` URL. The administrator approves the request at `/oauth/authorize`. The client exchanges a single-use code at `/oauth/token` within 60 seconds. Only those pending codes require in-memory state. Restart an interrupted sign-in if a deployment happens during code exchange.

Access tokens expire after **15 minutes**. Clients registered for `refresh_token` receive a refresh token at approval that works with their client credentials for up to **30 days**. Renewal returns a new access token and keeps the original refresh token and expiry. Reauthorize at the end of that period. Signing uses HMAC-SHA256 with separate purposes for each credential, bound to the issuer, MCP resource and callback.

Individual tokens cannot be revoked early. Rotate the signing key and redeploy to invalidate **all OAuth tokens and registered clients**. Reconnect ChatGPT with a fresh registration. Rotating only the admin token changes direct bearer access and future approvals. It leaves issued OAuth tokens valid. Rotate both secrets if the administrator credential was compromised.

## Try it in two tabs

Use stable Rust, Node.js 22 or newer and a browser with WebGPU or WebGL 2. Run these commands from the repository root.

```sh
rustup target add wasm32-unknown-unknown
npm ci
npm run multiplayer
```

Open [the game](http://127.0.0.1:8080/) in two tabs. In a new world, players start on open grassland. Hold **W** in the first tab and watch the minifigure walk in the second. The **?** menu shows the seed, revision and online count.

**V** cycles between chase, first person and explorer. Press **M** to explore from above, then **M** again to return to your player. Jumping to a distant plot in the explorer moves the camera only. **R** returns your player to their spawn. See the [full controls](../../client/README.md#play-harbor-row) for touch and keyboard movement.

For later starts, run `cargo run --locked --release -p frustum-server` with the existing assets. Use `npm run world` after changing the viewer, Wasm generator or content pack. The standalone `target/world/index.html` still works offline.

[Brick Studio](http://127.0.0.1:8080/studio) opens without joining the game. Both `/studio` and `/studio/` support [brick ID links](http://127.0.0.1:8080/studio?id=0x17300001D40CA021). To update just Studio, run `npm run studio` and restart the server. Without `studio.html`, the server serves the game and returns 404 for Studio.

## Automatic client updates

Each `npm run world` build embeds a unique client version in `index.html`. The version starts with the build time in Unix milliseconds and ends with a random suffix. The server reads it once at startup and sends it on every successful WebSocket join. You can see the running client version in the **?** menu.

When a multiplayer tab connects or reconnects to a newer build, it automatically reloads the game at its current URL. The tab keeps its player token and can resume its checkpoint if the server still has the database. Restarting the server with the same assets, editing the world or connecting to an older build leaves the page running. A tab that receives stale HTML after a reload skips further automatic reloads for that version to prevent a loop.

Rebuild the client when upgrading from a server without version support. Players with an older, unversioned page need to refresh once to enable automatic updates.

## Select a world

With a fresh database and no world options, the server generates seed **201** with no saved edits or buildings. Players start in a grassy clearing at plot `[0,4]`, near a forest and lake. To try another seed or the [Harbor Row example](../../content/world/harbor.json), use a separate database.

```sh
cargo run --locked -p frustum-server -- --seed 17427 --db frustum-data/seed-17427.sqlite3
cargo run --locked -p frustum-server -- --world content/world/harbor.json --spawn 4 36 --db frustum-data/harbor.sqlite3
cargo run --locked -p frustum-server -- --world content/world/trail.json --db frustum-data/trail.sqlite3 --spawn 4 4
```

| Option | Default | Meaning |
| --- | --- | --- |
| `--bind` | `127.0.0.1:8080` | HTTP and WebSocket listener |
| `--assets` | `target/world` | Directory containing matching `index.html` and `world.frcp`, plus optional `studio.html` |
| `--db` | `frustum-data/world.sqlite3` | SQLite file for one world, its revision and player checkpoints |
| `--world` | unset | Initial [Changes](../frustum-world/README.md) JSON for a fresh database |
| `--seed` | `201` | Create pristine terrain from an unsigned 32-bit seed. Mutually exclusive with `--world` |
| `--spawn X Z` | `4 36` by default, `4 4` with an explicit `--world` or `--seed` | Find a dry starting point near these coordinates in studs |
| `--token-file` | `frustum-data/live.token` | Private token for the local MCP client, generated on first use |
| `--mcp-content` | [`content`](../../content/) | JSON library to copy into a new remote MCP workspace on first use |

Fresh worlds and `reset_live_world` use generator version 2 with the [world scales](../frustum-world/README.md#world-scale) compiled from [generation.json](../../content/world/generation.json). A restart preserves the saved scales, seed, generator version and edits. Imported saves without scale fields use 1 for each multiplier. This lets version 1 worlds retain their original terrain. The server checks the generator version and content checksum on every start. SQLite also stores any active MCP content pack that differs from the bundled library. Keep the matching bundled pack with database backups. Use one running server per database.

The server rejects a save whose [pack checksum](../frustum-world/README.md#pack-checksums) differs from the active pack. When changing the bundled content, use a fresh database or explicitly migrate a backup. Startup leaves mismatched saves untouched.

SQLite pins installed custom packs. A database pinned to an older pack format needs a separate migration. Keep a backup with the previous server and client assets. [Rebuild custom packs](../frustum-content/README.md#upgrade-a-library) from templates and biomes with inline Brick IDs before using them with the new server.

## Mining persistence

The development server creates SQLite schema 4 for new worlds. It rejects older databases and leaves them untouched. To start fresh, choose a new database path. There is no automatic migration.

Each individual brick removal inserts one row in `removed_bricks`. The primary key groups the mounted coordinates and full design by chunk and vertical section. The server writes the removal, world revision and any relocated checkpoints in one transaction. Regenerating the owner chunk clears its rows. Regional snapshots and portable saves represent these entries as `removed`, with hexadecimal design IDs.

Each excavated section has one row in `mining_sections`, keyed by signed chunk X, signed chunk Z and section Y. Its 216-byte mask contains 24 little-endian 64-bit words for full bricks and three for surface plates, lowest first in each group. [Portable world saves](../frustum-world/README.md#mining-cells) and network snapshots continue to use hexadecimal masks.

A mining-only batch writes the affected sections, the global revision and any dirty or relocated checkpoints in one transaction. It skips the base world JSON. Each section starts at revision 1 and advances once per committed batch that changes its mask. An unchanged mask retains its revision. Restoring the last cell deletes the row. Mining there again starts a new row at revision 1, so use the global world revision to order changes across deletions and world replacements.

The server still loads all occupied mining sections into memory on startup. It filters snapshots by region in memory. SQLite supports bounded chunk reads using the section key. A restart, live reload or whole-world replacement can still process the entire save.

## Biomes and streaming

The [world generator](../frustum-world/README.md) evaluates each 64 × 64 stud chunk independently. It discovers land biomes and one water biome from the [content pack](../frustum-content/README.md#world-biome-settings). The bundled examples are forest, grassland, desert, alpine, glacier, volcanic and ocean. The signed 32-bit plot grid spans roughly 17.18 billion studs in each direction.

The server sends the seed, generator version, world scales, pack checksum and the mined sections, plot edits and complete building plans affecting the current region. This includes nearby edits that place or suppress a large template across the region boundary. The browser uses that data with the bundled Rust generator in WebAssembly and releases distant chunks. No visited-chunk history accumulates in SQLite. The current [world save limits](../frustum-world/src/lib.rs) are 4,096 edited plots and 128 buildings per world.

Walking keeps nearby players in a 5 × 5 chunk window. Sparse edits and building plans extend 8 chunks in each direction to cover the 384-stud brick scene, the chase camera and movement across a chunk boundary. The browser generates the more distant skyline from the seed. In explorer mode, players and edits share the requested window of up to 15 × 15 chunks.

## Session and network behavior

- `GET /` serves the game. `GET /health` checks the HTTP listener. Open a same-origin WebSocket at `/ws` and send `{"type":"join"}` within five seconds.
- The browser samples `GET /clock` on connection, on tab resume and every 15 seconds while visible. The uncached response contains `unixMs`, the server’s Unix time in milliseconds. One solar tick lasts 125 ms and the cycle repeats every 9,600 ticks. The sky clock runs independently of the 60 Hz simulation and persists across world changes.
- The private `welcome` reply includes a public player ID, a random reconnect token and the server's `clientVersion` string. The browser stores the token in tab session storage. An automatic reconnect requests the checkpoint with `{"type":"join","token":"…","reconnect":true}`. Reloading the tab normally preserves its checkpoint. Closing it can discard the credential. Player IDs and shirt colors can change after reconnecting.
- The server steps [physics](../frustum-physics/README.md) at 60 Hz. Send `{"type":"input","movement":[0,-1],"jump":false,"sprint":true}` for world X/Z movement. Input expires after one second without an update. Clients cannot submit positions or simulation time. Players collide with the landscape and buildings and can pass through each other.
- When `welcome.supportsLook` is true, the browser sends a changed camera direction at most ten times per second as `{"type":"look","yaw":0,"pitch":0}`. Angles are in radians. Zero faces −Z, positive yaw turns toward −X and positive pitch looks down. The server bounds yaw to ±π and pitch to ±89°. The live screenshot follows this direction. Nearby browsers use the horizontal angle for the avatar’s gaze and its velocity for the direction of its steps. Looking around never refreshes movement input.
- At 20 Hz the server sends the latest `snapshot` with tick, world revision, online count, nearby players, local player, chunk center and player radius. Each player includes `soleLift` in studs. Add it to `position[1]` when drawing the figure. The first snapshot and changes in region, view mode or revision include `changes`. Slow connections can skip frames.
- A browser can label its inputs with an optional unsigned 32-bit `seq`. Walking snapshots include a private `prediction` object with the last simulated label, the number of ticks held under that label and the controller state needed to resume jumps and respawns. The browser replays up to 400 ms of pending input locally. The server advances on its own clock regardless of the labels. Explorer snapshots omit this field until the browser has the walking region again.
- On join and after a whole-world switch, the next snapshot includes `contentPack`. A base64 string supplies the active compiled library and `null` selects the library embedded in the viewer. Clients clear terrain and movement caches, rebuild the region and keep their open socket. Ordinary updates omit this field and use the current library.
- `mineBrick` requests one mounted brick using `brick` and `point` as described below.
- `{"type":"mine","x":7,"y":32766,"z":41}` requests a cut from the connected player. Only the target coordinates are accepted. See [Player mining](#player-mining) for validation and replies.
- `{"type":"door","revision":1}` toggles the nearest reachable door at the specified revision. For a single house door, omit `leaf`. A double entrance accepts `"leaf":"left"` or `"leaf":"right"` to operate one side as seen from outside. The server checks each moving leaf against every connected player, including the operator. If anyone occupies the swing path, the entire edit fails and the revision stays unchanged. `{"type":"respawn"}` returns to the original spawn. `{"type":"view","chunk":[-1,2],"radius":3}` changes the explorer region. Set `chunk` to `null` to follow the player.
- The server saves dry checkpoints every two seconds, on disconnect, during world edits and at orderly shutdown. It rechecks clearance on resume. A crash can lose recent movement. World edits are committed before broadcast.

### Player mining

In either walking view, aim at a brick or terrain and hold the left mouse button or touch pickaxe. The client calls `online.mine` once per completed hold interval and waits for acknowledgement and the corresponding world snapshot before starting the next cut. Release to stop. The server validates every request, including protection for other players’ spawn points that the client cannot see. The server advertises `miningReach` (12 studs) and `miningCooldownTicks` (15 simulation ticks, normally 250 ms) in `welcome`. Each attempt consumes the cooldown, including a miss. Explorer view cannot mine.

For `mineBrick`, send the full `brick` object returned by the picker and its three-component `point` in world studs. The server casts from the simulated eyes to this point and requires the first hit to match the anchor and design exactly. It rejects stale, obscured or out-of-range hits. The private `mineAck` echoes `brick` and the committed revision. Both mining commands share the same cooldown.

For `mine`, X and Z are signed world studs. Y identifies a solid Quad layer above bedrock, from 0 to 65,534. Aim at the surface with `top - 1`. The point chooses one [surface plate or aligned full brick](../frustum-world/README.md#mining-cells). The server traces from the simulated player's eyes toward the center of that stud and layer. The center must be in reach and the requested cell must be the first solid along the ray. Water does not block the ray. The target itself must be solid. Players can mine exposed terrain beneath trees and buildings. Bricks stay at their original coordinates. Players can mine natural water beds. On subdivided shores, use `mineBrick` for the individual courses. Use `mine` for the exposed 8 × 8 foundation underneath. The server protects the ground supporting connected players’ respawn points. Affected reconnect checkpoints return to the player's spawn.

After SQLite commits, the sender receives a private reply such as `{"type":"mineAck","x":7,"y":32766,"z":41,"removedQuads":1,"revision":2}`. The coordinates echo the request. The next regional snapshot supplies the authoritative terrain. Clients don’t send a revision, player ID, position or removal amount. If two players target the same cell, the first successful cut wins. An empty cell, a blocked cut or a failed save returns an error and leaves the world revision unchanged. Only authenticated administrative tools can restore cells.

### Flowing water

The server queues water updates after a cut commits or a door moves near flowing water. Every sixth simulation tick (normally 10 times a second) it processes up to 256 queued cells across the whole world before moving players. A separate limit on sampling new terrain can defer some work to the next water step. A flooded respawn point moves to dry ground without moving the player. A flooded reconnect checkpoint falls back to the dry spawn.

Every snapshot containing `changes` also carries the full regional `flow` list. Between edits the server sends `flow` only when that region’s water changes. Each entry `[x,bottom,z,top]` describes a 2 × 2 stud column starting at world coordinates X and Z, from `bottom` inclusive to `top` exclusive in absolute Quads. Replace the previous list when this field arrives. An empty list clears all flow in the region. The browser cannot submit water updates.

Flow leaves the world revision unchanged. SQLite stores the excavations and source terrain. Restarting the server or replacing the world rebuilds flow from those records over subsequent ticks. Restoring cells or replacing terrain also clears and recomputes flow so removed sources cannot keep downstream tunnels flooded.

## Browser diagnostics

The server advertises `performanceIntervalMs` (2000), `performanceDetails` (true) and `performanceGpu` (true) in `welcome`. Connected, visible multiplayer tabs automatically send `{"type":"performance","seq":7,"stats":{…}}` on their existing socket. Sharing is always on during visible multiplayer play. Browsers skip reports if the socket is backed up. The [report schema](src/performance.rs) restricts fields, numeric ranges and version strings. The 4,096-byte WebSocket message limit applies. The server accepts at most one report per second per connection and replies with `{"type":"performanceAck","seq":7}` so the browser can time the round trip.

`trianglesPerSecond` and `peakTriangles` count camera and shadow submissions. Each reporting window totals `cameraTriangles`, `shadowTriangles`, `diagnosticTriangles` and `cachedTriangles` separately. The first three sum to the actual GPU submissions. Cached scenery counts reused geometry. Check `diagnosticFrames` before using FPS or timings to assess gameplay performance. These measurements include the cost of the overlays.

`stats.diagnostics` summarizes just that reporting interval. It includes drawn frames, slow updates without a draw, counts over 16.7 and 33.3 ms, and the worst duration. `meanMs` averages each main-thread stage across draws and slow updates. `slowFrames` holds up to three of the slowest samples with their camera mode, resolution, timings, chunk counts and the four triangle counters. Worker time is separate from main-thread time.

When `performanceGpu` is negotiated, `stats.gpu` can include WebGPU queue skips, blocked time and completion latency. Where supported, browser GPU timers independently sample frame duration and selected render passes. Results count toward the window in which they arrive. A window with no new draws can still contain completed measurements. See [GPU diagnostics](../../mcp/README.md#gpu-diagnostics) for the fields and their units.

Use the authenticated [`inspect_live_performance` tool](../../mcp/README.md#inspect-live-performance) to query the latest reports. The server associates reports with the sending player and records their position at receipt. Browser measurements are untrusted and have no effect on simulation. Reports stay out of public snapshots, saves and SQLite. Each connection holds up to 15 reports in memory for 30 seconds. Disconnecting or switching worlds clears them.

## Live MCP editing

Use [`render_live_region` and `render_player_view`](../../mcp/README.md#render-the-live-world) for read-only PNGs. The simulation shares an immutable world revision and copies up to 32 player poses in one mailbox turn. A blocking worker builds the scene, rasterizes it and encodes the PNG. Edits can publish a new revision while the screenshot finishes. Both MCP transports share one render slot. The worker retains it even if the request times out or the caller disconnects.

Use [`join_live_world`, `walk_live_player` and `leave_live_world`](../../mcp/README.md#walk-in-the-live-world) to play as an MCP guest. A guest occupies one of the 32 player slots and appears in nearby players' snapshots. Each local stdio process gets its own guest. Clients of the hosted HTTP editor share one guest. The server applies movement for up to 180 ticks at 60 Hz, expires guests after five idle minutes and never saves MCP checkpoints in SQLite. Movement tools cannot target browser players.

Start with [`inspect_live_world`](../../mcp/README.md#edit-a-live-multiplayer-world) and pass its `revision` to each change. For 1–64 ordinary edits, use `edit_live_world`. Each batch validates on a copy of the world. The server rejects stale revisions, invalid actions and changes that obstruct connected players or invalidate their spawn points. Successful edits persist and reach connected clients automatically.

| Whole-world tool | Effect |
| --- | --- |
| `reload_live_world` | Read the SQLite save again. Optionally select a published `contentRelease` to [apply changed biome rules](../../mcp/README.md#change-biomes-in-the-live-world) while preserving the seed, plot edits and buildings. |
| `replace_live_world` | Overwrite the save with the current MCP draft and its original content pack, or supply a complete `changes` object and a matching pack. |
| `reset_live_world` | Generate pristine terrain for the supplied `seed`, discarding all plot edits and buildings. |

These operations validate the world and spawn points, then commit the world, pack and player checkpoints together. Connected players respawn with their existing IDs and reconnect credentials. Replacement and reset clear offline checkpoints. Reload retains them and the server checks their positions on reconnect. A failed operation leaves the running world unchanged.

**Remote MCP** exposes the [full Frustum tool catalog](../../mcp/README.md#tool-reference) over Streamable HTTP on the game port. Set `FRUSTUM_MCP_TOKEN` before starting the server. Use a strong random secret such as one generated by `openssl rand -hex 32`. The server reads it once at startup. An unset, empty or whitespace-only value disables `/mcp` (HTTP 404). Restart after rotating or removing the secret.

Send `Authorization: Bearer <token>` on every request. Use HTTPS outside loopback and keep the secret out of URLs, browser code and source control. Anyone with this token has full editor, content, export and live world access. The endpoint rejects missing or invalid credentials (401) and requests with an `Origin` header (403). HTTP MCP requests are limited to 16 MiB.

All authenticated clients share one editor per server process. The model, undo history, checkpoints and draft world stay in memory until restart. The server keeps an editable copy of the JSON library in `mcp/content-v15` beside the database and stores prefabs and exports in `mcp/exports`. These files survive restarts with a persistent data volume. Older workspaces including `mcp/content-v9` remain untouched. See [upgrading a library](../frustum-content/README.md#upgrade-a-library) for custom drafts.

For custom builds, pass the source directory used to compile your pack to `--mcp-content` on first use. The server validates the library before creating a world and installs the working copy only after the world, pack and spawn pass validation. If the world fails to load, you can retry with a different source. Once the working copy exists, subsequent starts reuse its drafts and releases.

Use `create_world` to test the current library in a separate draft. Publishing or rolling back a library leaves the running game unchanged until you explicitly select a release. To retrieve a model export remotely, pass `"embed": true` to `export_model`.

**Local MCP** uses the [stdio client](../../mcp/README.md#edit-a-live-multiplayer-world) and the separate `--token-file` credential. This works even when remote MCP is disabled.

Keep the database, backups and token private. New files use owner-only permissions on Unix. This is a guest server for trusted environments. Anyone with access to the game can join, mine reachable terrain and operate nearby doors. Use TLS and access control at a reverse proxy before sharing over an untrusted network. Forward the original Host and WebSocket upgrade for `/ws`. Keep `POST /api/live` private to the server machine. It requires a loopback connection and the server bearer token.

## Screenshot renderers

Both live PNG tools run entirely on the game server. The first request selects a renderer. Set `FRUSTUM_LIVE_RENDERER` in the server environment and restart to change the selection.

| Value | Selection |
| --- | --- |
| `auto` (native default) | Use wgpu with a Vulkan GPU, otherwise the built-in CPU renderer. |
| `wgpu` (Docker default) | Prefer hardware and also allow a software Vulkan adapter such as Mesa Lavapipe. This runs the game shader on the CPU and uses more memory. |
| `cpu` | Skip Vulkan entirely and use the built-in CPU renderer. |

The wgpu renderer uses the same solar time and cloud positions as the multiplayer game. The built-in CPU renderer uses fixed lighting.

The Docker image includes the Vulkan loader and Mesa drivers. It sets `LP_NUM_THREADS=1` to limit software rasterization on small instances. Hardware acceleration needs a compatible device and driver exposed to the server. If wgpu initialization or rendering fails, the worker can still draw the same snapshot with the CPU renderer within the remaining deadline. Read `renderer` in each reply to check the actual backend. The server logs its device selection.

## Test

```sh
cargo test --locked -p frustum-server
npm ci
npm run studio
npm run world
cargo build --locked -p frustum-server
cargo build --locked --manifest-path mcp/Cargo.toml
node tools/verification/verify-server.mjs
node tools/verification/verify-oauth.mjs
```

The OAuth test uses loopback only. It checks discovery, consent, both confidential client authentication methods, PKCE, callback and resource checks, and code replay protection. It replaces the database and token file between server starts to verify credential survival and key rotation.

The end-to-end check compares all HTTP and stdio tool names and input schemas. It exercises authentication, model editing, rendering, exports, the content library and a draft world. It also checks native and Wasm plots, all seven bundled biomes, another biome created through MCP, a door, two independent MCP guests walking alongside two WebSocket players, live MCP edits, rollback and a restart with remote MCP disabled.

On a host with a Vulkan adapter, run `FRUSTUM_LIVE_RENDERER=wgpu FRUSTUM_EXPECT_RENDERER=wgpu node tools/verification/verify-server.mjs` to require wgpu for every live image. To test fallback on Linux, set `VK_DRIVER_FILES=/dev/null` and change `FRUSTUM_EXPECT_RENDERER` to `cpu`. The test inspects the PNGs, camera direction, revision and players before and after each capture.

With Python Playwright and Chromium installed, run `python3 tools/verification/verify-live-world.py` to check a reset, biome change and draft replacement on one browser connection. Run `python3 tools/verification/verify-updates.py` to check a live tab across server restarts, an upgrade, a rollback and a stale page response. Both scripts use temporary databases.

### Concurrent mining

Run `cargo test --release --locked -p frustum-server --test multiplayer concurrent_mining -- --ignored --nocapture` to connect 32 local WebSocket players to a temporary SQLite world. Three rounds target distinct ground plates. In the last round, pairs compete for the same plate. The test checks acknowledgements, rejection of duplicate cuts, snapshot revisions and the stored revision. Timings include local protocol processing and exclude browser rendering and WAN latency.

## Live render benchmark

Run [the benchmark](../../tools/benchmarks/benchmark-live-render.py) from the repository root on Linux with Python 3.10+ and `taskset`. The examples add seven WebSocket players to a walking MCP guest. This requires Python `websockets` 15 or newer. Omit `--observers 7` for a single guest using only the standard library.

```sh
npm run world
cargo build --locked --release -p frustum-server
export LP_NUM_THREADS=1
FRUSTUM_LIVE_RENDERER=auto python3 tools/benchmarks/benchmark-live-render.py --seconds 8 --observers 7
export FRUSTUM_LIVE_RENDERER=wgpu
python3 tools/benchmarks/benchmark-live-render.py --seconds 8 --observers 7 --expect-renderer wgpu
python3 tools/benchmarks/benchmark-live-render.py --seconds 6 --observers 7 --interval-ms 1000 --expect-renderer wgpu
python3 tools/benchmarks/benchmark-live-render.py --seconds 5 --observers 7 --width 1024 --height 768 --radius 1 --expect-renderer wgpu
```

Each command starts three fresh temporary servers in succession. All use the grassland spawn, a loopback MCP connection and the same back-and-forth walk. The first server runs without screenshots. The next two capture the region and the player view respectively. Each render phase warms up with one PNG and waits one second before measuring. Without `--interval-ms`, each response triggers the next request.

The script pins the server to one logical CPU unless given `--all-cpus`. CPU includes all server threads. Peak RSS includes startup and warm-up. On a VM, `hostStealPct` estimates time the hypervisor withheld from the assigned CPUs. With `FRUSTUM_BENCHMARK_TICKS=1`, the server records scheduled and completed tick times in memory for up to five minutes and writes them to stdout on shutdown. The benchmark reports intervals between completed physics steps, lateness relative to the 60 Hz timer and skipped deadlines. Normal game servers collect no trace. Pass `--expect-renderer wgpu` or `--expect-renderer cpu` to reject a run if its backend differs.

### Measured cost

A local Linux VM with one assigned AMD EPYC 9V74 CPU, one walking MCP guest and seven WebSocket observers produced the following release-build results. The wgpu runs used Mesa Lavapipe 25.0.7 with one rasterization thread. No physical GPU was available. Each group includes its own baseline without screenshots. The tick columns measure time between completed steps in milliseconds. Peak memory is the entire server process.

| Workload | View | Median render ms | CPU | Peak MiB | Tick Hz | Tick p95 | Tick p99 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 640 × 480 CPU fallback, continuous | Baseline | — | 12% | 29 | 57.8 | 19.3 | 44.5 |
| | Region | 93 | 52% | 66 | 56.5 | 20.5 | 58.1 |
| | Player | 143 | 52% | 70 | 58.3 | 20.1 | 41.9 |
| 640 × 480 wgpu, continuous | Baseline | — | 6% | 29 | 58.8 | 18.3 | 31.0 |
| | Region | 89 | 59% | 137 | 55.3 | 19.6 | 63.1 |
| | Player | 244 | 59% | 175 | 54.9 | 21.1 | 66.3 |
| 640 × 480 wgpu, one request per second | Baseline | — | 9% | 29 | 59.2 | 19.0 | 31.3 |
| | Region | 118 | 25% | 121 | 57.2 | 20.0 | 43.4 |
| | Player | 165 | 27% | 171 | 59.8 | 18.7 | 24.1 |
| 1024 × 768 wgpu, continuous | Baseline | — | 8% | 29 | 58.2 | 19.1 | 59.6 |
| | Region, radius 1 | 434 | 62% | 274 | 58.8 | 20.4 | 30.8 |
| | Player | 447 | 62% | 173 | 50.0 | 24.8 | 160.6 |

Use occasional 640 × 480 captures on a shared one-CPU host. Continuous player screenshots at maximum resolution coincided with 58 skipped tick deadlines in 5.7 seconds. These short runs saw 8–38% CPU steal time and missed deadlines even without rendering, so they cannot isolate all sources of delay. Recheck on the deployment hardware before using frequent captures. The built-in CPU backend reduces peak memory if software Vulkan competes with the game for RAM.
