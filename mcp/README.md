# Frustum MCP server

Connect an MCP client to the Frustum brick engine to build a model, inspect it from different angles and edit individual bricks. A local WebGL 2 viewer follows each revision. The server renders model PNGs on the CPU. [Live multiplayer screenshots](#render-the-live-world) support server-side wgpu with a CPU fallback. Neither requires an open browser.

## Connect a client

### Remote Streamable HTTP

Set [`FRUSTUM_MCP_TOKEN` on the multiplayer server](../crates/frustum-server/README.md#live-mcp-editing) and supply the same secret in the client environment. Use HTTPS and keep the token private. This Codex CLI example reads the bearer token from the environment.

```sh
codex mcp add frustum-remote --url https://your-app.example/mcp \
  --bearer-token-env-var FRUSTUM_MCP_TOKEN
```

The endpoint exposes the full tool set, including model editing, architecture, minifigures, PNG rendering, prefabs, exports, the content library, draft worlds and the live game. Every client with the token shares one editor and can change the running multiplayer world. Call `get_statistics` before editing a model and `inspect_live_world` before editing the multiplayer world.

The editor remains available across requests and reconnects. Restarting the process clears its model, checkpoints and draft world. Use `render_model` for a remote preview and `export_model` with `"embed": true` to receive the file directly. The browser viewer is local to the stdio process.

### ChatGPT OAuth

After [configuring the hosted server](../crates/frustum-server/README.md#chatgpt-oauth), create a ChatGPT MCP connection to `https://frustum.oo7.dk/mcp` using **OAuth** with **dynamic client registration**. Leave manual client credentials empty. If you host Frustum elsewhere, use that server's public MCP URL.

Check that the approval page is on your own Frustum origin and returns to `https://chatgpt.com/connector_platform_oauth_redirect`. Enter the administrator token only on that page and choose **Allow access**. The signing key stays on the server. Approve only a connection you started. ChatGPT gets the same full tool access as an administrator using the direct bearer token.

ChatGPT can renew its 15-minute access token for up to 30 days when registered for the refresh grant. Existing credentials survive redeployments with the same issuer and signing key, even if the multiplayer world resets. After expiry or signing key rotation, reconnect to authorize again.

### Local stdio

Build from the Frustum repository root with a current stable Rust toolchain. The server has its own Cargo manifest and lockfile. The core `frustum-brick` library keeps its original dependency set.

```sh
cargo build --release --locked --manifest-path mcp/Cargo.toml
```

With the Codex CLI, run the following command from the same directory and start a new session.

```sh
codex mcp add frustum -- "$PWD/mcp/target/release/frustum-mcp" --output-dir "$PWD/frustum-exports"
```

For another stdio client, use absolute paths in its configuration. On Windows the binary name ends in `.exe`.

```json
{
  "mcpServers": {
    "frustum": {
      "command": "/absolute/path/to/frustum/mcp/target/release/frustum-mcp",
      "args": ["--output-dir", "/absolute/path/to/frustum-exports"]
    }
  }
}
```

Try asking your client to run this sequence.

> Create an autumn maple with seed 42. Give me the live preview URL. Check whether the bricks connect, show me a PNG from above, and save the model as JSON and GLB.

The client starts one process and communicates over **stdio**. Each process owns one in-memory model. Export the JSON before ending the session to keep your work. The server prints the local preview URL to stderr and returns it as `previewUrl` in the statistics and edit results.

| Startup option | Behaviour |
| --- | --- |
| `--input FILE` | Load an editable or resolved [v1 blueprint](../examples/tree/README.md). Defaults to an empty model. |
| `--output-dir DIR` | Write exports here. Defaults to `frustum-exports` in the working directory. |
| `--content-dir DIR` | Enable [content](#manage-a-content-library) and [world](#explore-a-world) tools. Open or create the local library directory. Disabled by default. |
| `--live-server URL` | Connect [live multiplayer tools](#edit-a-live-multiplayer-world) to a numeric loopback HTTP address. Requires `--live-token-file`. |
| `--live-token-file FILE` | Absolute path to the multiplayer server’s token file. Requires `--live-server`. |
| `--preview-port 4175` | Use a fixed local port for the model viewer. By default the OS chooses a free port for each session. |
| `--no-preview` | Disable the local HTTP model viewer. The PNG renderer and all enabled editing tools still work. |

The browser connects to the server's own machine at `127.0.0.1`. Its three read-only routes serve the viewer, revision information and the current GLB. The viewer checks for new revisions, keeps the camera and layer controls, and lets you save the GLB. For consecutive revisions, the viewer can reuse unchanged GLB bytes from the last download. The server sends a full snapshot on first load, a skipped revision, a cache miss or when a delta would save no space. The viewer retries a failed delta with a full download. Edits go through MCP only. A remote client can use the PNG and embedded exports without reaching the preview port.

## Tool reference

[Multiplayer](#edit-a-live-multiplayer-world) · [Content](#manage-a-content-library) · [Worlds](#explore-a-world) · [Vehicle routes](#plan-a-vehicle-route) · [Buildings](#build-a-street-and-check-access) · [Player](#move-a-player) · [Architecture](#generate-architecture) · [Minifigures](#pose-a-minifigure) · [Pick and connect](#pick-a-brick-and-inspect-a-connection) · [Groups and prefabs](#reuse-assemblies) · [Views, previews and analysis](#inspect-the-interior-and-try-changes) · [Export](#check-the-result-and-save)

| Tool | Example arguments |
| --- | --- |
| `create_model` | `{"template":"maple","season":"autumn","seed":42}` |
| `get_model` | `{"details":true,"limit":10,"offset":0}` |
| `add_bricks` | `{"bricks":[{"at":[0,0,0],"size":[2,4],"color":"#DC2424"}]}` |
| `update_bricks` | `{"changes":[{"instanceId":1,"at":[1,0,2],"direction":1,"color":"#2461DB"}]}` |
| `remove_bricks` | `{"instanceIds":[1]}` |
| `render_model` | `{"yaw":29,"pitch":20,"width":800,"height":800}` |
| `validate_model` | `{}` |
| `get_statistics` | `{}` |
| `undo` | `{}` |
| `export_model` | `{"format":"glb","name":"maple","embed":true}` |

### Start and inspect a model

`create_model` replaces the current model. Use `{"name":"Tower"}` to start empty, select the `maple` or `sapling` template, or supply a complete JSON object as `blueprint`. Templates and editable groups accept `seed` and `season` overrides. The generator expands groups into placements before editing begins. Resolved blueprints can omit the palette. For example, `{"blueprint":{"version":1,"name":"Glass","parts":[{"brickId":"0x17600703FFFF2061","at":[0,0,0]}]}}` derives its colour and finish from the ID.

`get_model` returns the resolved `blueprint`, or `null` for an empty model. Omit filters to read the entire assembly. To inspect specific placements, supply `instanceIds`. For large models use `limit` and `offset` and continue at `nextOffset` until it is null. A filtered blueprint contains only the requested placements. Use `details: true` to include readable sizes, shapes, turns, colours and positions.

A **brickId** is a 64-bit design ID represented as a hex string. Two identical bricks share it. A numeric **instanceId** identifies one placement. Moving or recolouring a brick preserves its instance ID. Use the actual IDs returned by `add_bricks` or `get_model`. A full JSON export preserves them for the next session.

### Use a Brick ID or edit a material

This `add_bricks` request places a crystal glass brick and a gold brick side by side. The first uses a complete ID and the second uses individual fields.

```json
{
  "bricks": [
    {"at": [0, 0, 0], "brickId": "0x17600703FFFF2061"},
    {"at": [2, 0, 0], "size": [2, 4], "color": "#FFD700",
     "material": {"roughness": 7, "metalness": 1}}
  ]
}
```

`add_bricks`, `update_bricks` and `find_placements` accept a complete v1 `brickId` in place of the individual design fields. A minifigure can also include `figure` for secondary colours and joint angles. Hair and sitting state must agree with the ID. Use `get_model` with `{"details":true}` to read the exact ID and decoded material for each placement.

To frost the glass, pass `{"changes":[{"instanceId":1,"material":{"roughness":12}}]}` to `update_bricks` using the returned instance ID. Only the supplied codes change. The same edits work in `preview_edits`. New designs use the [v1 defaults](../docs/brick-id.md#material-properties).

| Integer code | Range | Default |
| --- | --- | --- |
| `roughness` | 0–15 | 8 |
| `iorCode` | 0–7 | 3 |
| `metalness` | 0–1 | 0 |
| `transmission` | 0–7 | 0 |
| `opacity` | 0–7 | 7 |
| `emission` | 0–7 | 0 |

`fill_region`, `add_minifigure`, editable blueprint pieces and architecture components also accept `material`. Set `accentMaterial` on a component to override individual codes for its trim. Invisible bricks still take up space and participate in connections.

### Edit a live multiplayer world

The [remote server](#remote-streamable-http) enables all eleven live tools automatically, including [live screenshots](#render-the-live-world), [browser performance reports](#inspect-live-performance) and [multiplayer movement](#walk-in-the-live-world). For local stdio with [frustum-server](../crates/frustum-server) running on the same machine, add **both** live options to the MCP client configuration. This Codex CLI example uses the default server address and token file from the repository root.

```sh
codex mcp add frustum-live -- "$PWD/mcp/target/release/frustum-mcp" \
  --live-server http://127.0.0.1:8080 \
  --live-token-file "$PWD/frustum-data/live.token"
```

For local draft promotion or selecting a content release, also pass `--content-dir` pointing to your authoring library. Ordinary live operations work without it. Restart the stdio process after rotating the local token.

| Tool | Example arguments |
| --- | --- |
| `inspect_live_world` | `{"chunk":[0,0],"includeChanges":true}` |
| `edit_live_world` | `{"revision":7,"edits":[{"kind":"door","id":"home","open":true}]}` |
| `reload_live_world` | `{"revision":7}` reads the SQLite save again. Add `"contentRelease":3` to apply a published library. |
| `replace_live_world` | `{"revision":7}` promotes the current `create_world` draft with its original pack. To import a save instead, supply the entire `changes` object and optionally its matching `contentRelease`. |
| `reset_live_world` | `{"revision":7,"seed":17427}` generates pristine terrain with the current pack. Optionally select a `contentRelease`. |

Inspect first. The response includes the live `revision`, `generatorVersion`, `biomeScale`, `waterScale`, `formationScale`, `roads`, `contentChecksum`, simulation `tick`, seed, players and counts. Both inspection arguments are optional. Request a chunk to see its plots or use `includeChanges` to retrieve a complete save. Replace the example revision and building ID with values from that inspection.

**Replacement and reset overwrite the current save and clear offline player checkpoints.** Keep a copy of `changes` and the matching content pack if you want to restore the world later. Reload, replacement and reset each advance the live revision once, respawn connected players and refresh their terrain without disconnecting them. A stale revision, incompatible save, missing biome or invalid spawn leaves the live world unchanged. Model undo and draft edits are independent of these operations.

Send 1–64 ordered actions in `edits`. **Live changes affect connected players.** Use plot coordinates and Quad-layer elevations as in [world editing](#explore-a-world). The following table shows the fields alongside each `kind`.

| Kind | Fields |
| --- | --- |
| `door` | `id`, `open`, optional `leaf` and `outward` |
| `building` | `building` containing the complete [placement and plan](#build-a-street-and-check-access) |
| `removeBuilding` | `id` |
| `terrain` | `plot`, `elevation` |
| `column` | `plot`, `column` |
| `mineCell`, `restoreCell` | Signed world studs `x` and `z`, absolute Quad layer `y` above bedrock |
| `section` | `chunk`, `section`, `min`, `max`, `fill` as in [edit_section](#explore-a-world) |
| `structure` | `plot`, `template` |
| `pave` | `from`, `to`, `elevation`, `paving` |
| `regenerate` | `chunk` |

After a stale revision, timeout or lost connection, inspect again before retrying. The server may already have applied the edit. The remote HTTP request limit is 16 MiB. The local stdio client connects directly to a numeric loopback address, bypasses proxies and rejects redirects. Local calls have a five-second deadline. Inspection and edit requests are limited to 64 KiB, and ordinary responses to 1 MiB. Live PNG responses allow up to 4 MiB. Whole-world requests including encoded packs and inspection responses with `includeChanges` allow up to 16 MiB each.

### Render the live world

These read-only tools work over authenticated HTTP and live-enabled stdio. Neither joins the game, moves a player, renews an idle guest nor changes the world. You can capture a region with no players connected.

| Tool | Example arguments | View |
| --- | --- | --- |
| `render_live_region` | `{}` | Isometric view of chunk `[0,0]`, including terrain, structures, edits and avatars. |
| `render_live_region` | `{"chunk":[-1,2],"radius":1,"width":1024,"height":768}` | The selected chunk and its eight neighbors. Radius 0 selects only the center chunk. |
| `render_player_view` | `{"playerId":7}` | Perspective from the player's eyes. Get an ID from `inspect_live_world` → `players[].id` or `join_live_world` → `playerId`. |

Chunks span 64 × 64 studs. To select the chunk containing a position, round `x / 64` and `z / 64` down, including for negative coordinates. The player view uses the latest reported viewing direction, even while stationary. Chase mode supplies the direction, but the camera starts 4.65 studs above the player's feet and hides their own figure. Explorer mode leaves the last direction intact. Guests and older clients without a camera report face their last movement direction, initially −Z.

Each result contains one `image/png` MCP image and JSON metadata in `structuredContent`. The world `revision`, simulation `tick` and poses come from one snapshot. `cameraPosition` and `cameraTarget` are absolute `[x,y,z]` coordinates in studs, with +Y up. `triangleCount` and `avatarCount` count the scene submitted to the renderer before occlusion. `renderMs` measures scene construction through PNG encoding. Results also include `renderer` (`wgpu` or `cpu`), `width` and `height`. Perspective results add `playerId` and `verticalFovDegrees`.

Both tools default to **640 × 480**. Each side must be 128–1024 pixels and the image may contain at most 786,432 pixels. A scene can contain up to 300,000 triangles. For dense regions, try radius 0. The player view samples up to 12 plots in each direction from the player's plot, culls off-camera terrain and fades distant details.

**Matching the game.** Server-side wgpu uses the game's world shader, including bevels on rectangular faces, Fresnel reflections and GGX highlights. The [CPU fallback](../crates/frustum-server/README.md#screenshot-renderers) uses simpler lighting. Both paths shade studs on rectangular bricks. Terrain walls show the joints between Full bricks and up to three thin Quad pieces at the top. Shoreline and building bricks can span several plots within a chunk. Both renderers draw each visible brick once, even when only part of it is in view. They omit the browser UI, use a field of view based on the output aspect ratio and never capture pixels from a player's device.

`render_player_view` and `render_live_region` use the game's [stud coverage](../crates/frustum-world/README.md#stud-coverage) for detailed meshes. They skip individual studs beneath opaque pieces and reuse meshes with matching coverage. Rectangular bricks already use flat faces with shaded stud relief. Fully covered feature and ground bricks skip that relief, and partially covered ones keep it on visible surfaces.

One live render can run per server across both transports. A concurrent call returns a busy error immediately. For repeated captures, the server spaces out worker runs by the previous render duration, up to 500 ms. It takes the snapshot before that pause. The three-second deadline covers snapshot acquisition, any pause and rendering. After a timeout, wait for the worker to stop before retrying. See the [server benchmark](../crates/frustum-server/README.md#live-render-benchmark) for costs.

### Inspect live performance

Call the read-only `inspect_live_performance` tool with `{}` to list connected browser players and their latest reports. Match `playerId` to the number on the player's badge. MCP guests have no browser and are excluded. This tool is available with authenticated HTTP MCP and live-enabled stdio.

To investigate a slowdown, call `inspect_live_performance` with `{"playerId":7,"samples":10}` while that player walks or turns the camera. Omit `playerId` to compare players. `samples` accepts 1–15 reports per player and defaults to 1. Browser reports typically cover about two seconds each and appear newest first in `players[].samples`. The server holds reports in memory for up to 30 seconds and drops them on disconnect. An empty list means no recent reports. Check `ageMs` before interpreting a spike.

Each sample includes the server's `tick`, world `revision`, player `position` in studs at receipt and browser-reported `stats`. Compare the current `serverTickHz` with its 60 Hz target. The rate is measured over 60 simulation steps and is initially null. Treat client measurements as diagnostic hints. Visible multiplayer tabs automatically send reports even with the performance strip hidden. Hidden tabs pause reporting and a busy socket can skip a report.

| What to check | Fields in `stats` |
| --- | --- |
| Client settings | `clientVersion`, `backend`, `touch`, `camera`, CSS `viewport`, device `pixelRatio`, actual render `resolution` in pixels and MSAA `samples` |
| Frame pacing | `windowMs`, `frames`, `fps` and longest gap between submitted frames (`peakMs`). Look for windows with `active` true, when the local view changed. Idle views can deliberately show zero FPS. |
| Browser cadence | `callbackHz` and `peakCallbackGapMs` measure browser animation callbacks, even when the game skips a redraw. An idle 5 FPS with 60 callbacks per second is normal in chase mode. |
| Main thread | `cpuMs` averages game updates and render submission per drawn frame. Compare `peakCpuMs` with the number of scene rebuilds (`sceneBuilds`) and the slowest rebuild (`peakSceneMs`). GPU completion is asynchronous. |
| GPU | Check [`gpu`](#gpu-diagnostics) for WebGPU queue stalls and sampled GPU durations. Timing support depends on the browser and graphics backend. |
| Geometry | `chunks`, `bricks` and static `instances` describe the loaded scene. `trianglesPerSecond` and `peakTriangles` measure gameplay draws, including shadows. The window totals `cameraTriangles`, `shadowTriangles` and `diagnosticTriangles` sum to the actual submissions. `cachedTriangles` counts scenery reused from earlier frames and adds no submissions. |
| Drawing overlays | `diagnosticFrames` counts frames with extra geometry inspection draws. `diagnosticTriangles` includes the overdraw colour pass. Timings and FPS still include overlay costs. For gameplay comparisons, use windows with zero diagnostic frames. |
| Connection | Expect about 20 `snapshots` per second. Compare `peakSnapshotGapMs` with the usual 50 ms interval. `rttMs` measures a report's round trip including browser and server scheduling. It is null until a reply arrives. |

When both ends support detailed reporting, inspect `players[].samples[].stats.diagnostics` for the [frame breakdown](../client/README.md#inspect-a-slow-frame). Older clients may omit it.

- `frames` matches `stats.frames`. The client finalizes each draw's interval at the next animation callback before closing the reporting window. Startup and dialogs are excluded. `slowUpdates` counts updates over 16.7 ms without a draw.
- `over16` and `over33` count all samples exceeding 16.7 ms and 33.3 ms respectively. Browser clock precision and scheduling can push an otherwise steady interval just over either threshold. These counts alone cannot establish dropped frames. Start with `over33` and `worstMs`, the maximum of callback interval and CPU time across the window.
- `meanMs` gives average CPU costs for motion, chunks, uploads, landscape, shadows, rendering and other work across the draws and slow updates. Shadow encoding is separate from the rest of rendering.
- `slowFrames` holds up to three individual samples over 16.7 ms, slowest first. Check `frameMs`, `intervalMs`, `cpuMs`, the stage breakdown, `resolution` and `camera`. The draw number `frame` is relative to this report. For an update without a draw, `submitted` is false and `frame` is the number of draws so far. A missing interval is null.
- Each slow sample has its own `cameraTriangles`, `shadowTriangles`, `diagnosticTriangles` and `cachedTriangles`. An update without a draw reports zero for all four.
- A true `shifted` flags a local window move. Compare chunks `staged` ahead of travel, `reused` from prepared buffers, `loaded` synchronously or `repacked` from cached tiles. `workerMs` measures earlier background generation for chunks staged in this sample. Keep it separate from CPU time. A long interval with little CPU work requires further investigation because GPU completion is asynchronous.

#### GPU diagnostics

Look in `players[].samples[].stats.gpu` when the server advertises `performanceGpu`. Results are asynchronous and count toward the reporting window in which they arrive. Compare several active windows with the same resolution, camera and overlay settings.

- On WebGPU, `queue.skipped` counts animation callbacks where the viewer deferred a draw because three submissions were outstanding. `queue.blockedMs` sums the time from those callbacks to the next callback, bounded by the reporting window. It estimates the time affected by a full queue.
- `queue.completions` counts callbacks for completed submissions. `queue.meanMs` and `queue.peakMs` measure the delay from submission to callback delivery, including earlier queued work and browser scheduling. Both are zero when no completion arrived. WebGL 2 omits `queue`.
- `timer` identifies the GPU clock. WebGPU can use `timestamp-query` and WebGL 2 can use `disjoint-timer-query`. When the clock is `unavailable`, WebGPU queue measurements can still help diagnose stalls.
- Each available timing contains `samples`, `meanMs` and `peakMs`. The client omits timings with no valid samples. GPU durations can round to zero. `frame` measures the sampled frame. On WebGPU this spans the first render pass through the last, excluding timestamp readback.
- WebGPU can also report `shadow` when the shadow map refreshes, `opaque` when the renderer captures a separate water background, and `composition` when it composites water over new or cached scenery. Each pass has its own sample count. Pass averages can cover different frames, so use `frame` for the total.

### Walk in the live world

Open the game in a browser to watch. These calls use the live server's physics and clock. The draft player controlled by `step_player` stays in the draft world.

| Tool | Arguments | Result |
| --- | --- | --- |
| `join_live_world` | `{}` | Spawn a minifigure or return this editor's existing guest. |
| `walk_live_player` | `{"movement":[1,0],"steps":60}` | Walk east for one second. |
| `walk_live_player` | `{"movement":[0,-1],"jump":true,"sprint":true,"steps":30}` | Press jump and sprint north for half a second. |
| `leave_live_world` | `{}` | Remove the guest. Returns `left: false` if it already left. |

Join and walk return `playerId`, `player`, `tick` and `revision`. Use the player's `position` in studs, `velocity`, `grounded`, `distance` and `respawns` to check what happened. Nearby players can see the minifigure. These calls leave the world revision unchanged.

Each `movement` axis in `[x,z]` accepts −1 to 1 and defaults to zero. A walk waits for 1–180 server ticks at 60 Hz (default 60), then releases the controls. Wait for it to finish before starting another walk. Leaving or switching worlds interrupts a pending walk. After a world switch the guest respawns with the same ID.

Each stdio process controls its own guest. All clients of the same hosted HTTP editor share one guest. The tools accept no player ID or reconnect token. Call `leave_live_world` when done. After five minutes without a join or walk the server removes the guest automatically.

### Change biomes in the live world

1. To add a biome, pass the [jungle example](../crates/frustum-content/README.md#world-biome-settings) as `asset` to `create_content`. To edit one, read `get_content` with `{"id":"forest"}`, adjust the asset, increase its `version` and send the complete asset to `update_content` with its previous version as `expectedVersion`.
2. Inspect the flat layout with `preview_biome`. To test actual terrain, start a fresh draft with `create_world` and check its `biomeIds`. Use `find_location` with a biome ID and `preview_world` around a matching plot. For a small biome you may need to search several areas or seeds.
3. Call `publish_content` and keep the returned `release`. Each release includes the entire library. Publication alone leaves the multiplayer world unchanged.
4. Call `inspect_live_world` and pass its revision and the release number to `reload_live_world`, for example `{"revision":12,"contentRelease":3}`. The server validates the existing builds and plot edits against the selected pack before switching. Players see the new biome rules automatically.

To reapply a previous release, repeat step 4 with its number and the current live revision. Release numbers belong to the library of the MCP process handling the request. A draft keeps the pack it had when created, even if you publish further changes.

### Manage a content library

Remote MCP starts with a private copy of the game’s source library. For stdio, add `--content-dir /absolute/path/to/content` to enable these tools. The directory holds editable JSON definitions in `templates/` and `biomes/`, each named after its asset ID. Changes persist across sessions independently of model undo.

If you used a previous pack format, [upgrade your library](../crates/frustum-content/README.md#upgrade-a-library) before starting MCP. A remote server seeds a new working copy in `mcp/content-v15` beside the game database and leaves earlier workspaces intact.

In a template with explicit `parts`, give each part a unique `key`, its grid position `at` and either a `brickId` for one brick or an `asset` naming another template. Optional `direction` adds clockwise quarter turns. A biome’s `ground` holds the Brick ID of a studded 8 × 8 Quad brick. Write [Brick IDs](../docs/brick-id.md) as hex strings so all 64 bits survive JSON round trips.

For a [procedural building template](../crates/frustum-content/README.md#building-templates), supply a `generator` such as `{"type":"shop","palette":"coastal","doorDesigns":[0,3]}` and omit `parts`. Pass the template ID to `preview_template`. For repeated buildings, add template IDs and weights to `buildings` and set `buildingChance`. Use `maxInstances` on an entry to [limit its count](../crates/frustum-content/README.md#instance-limits-and-placement) independently of the weighted draw. A template with `"blueprint":true` loads its parts from the adjacent `<id>.json.gz` in the content directory.

Try these calls in an empty library. Create the post first, then place it in a meadow and change its top brick.

| Tool | Example arguments |
| --- | --- |
| `get_content_schema` | `{}` |
| `create_content` | `{"asset":{"kind":"template","id":"post","version":1,"parts":[{"key":"bottom","brickId":"0x17300003678CB001","at":[0,0,0]},{"key":"top","brickId":"0x17300003678CB001","at":[0,4,0]}]}}` |
| `create_content` | `{"asset":{"kind":"biome","id":"meadow","version":1,"ground":"0x173000015891B4E7","temperature":[0,30],"moisture":[0,100],"density":0,"sceneryChance":100,"scenery":[{"template":"post","weight":1}]}}` |
| `list_content` | `{}` |
| `get_content` | `{"id":"post"}` |
| `validate_content` | `{"asset":{"kind":"template","id":"post","version":2,"parts":[{"key":"bottom","brickId":"0x17300003678CB001","at":[0,0,0]},{"key":"top","brickId":"0x17300002A658B001","at":[0,4,0]}]}}` |
| `update_content` | `{"expectedVersion":1,"asset":{"kind":"template","id":"post","version":2,"parts":[{"key":"bottom","brickId":"0x17300003678CB001","at":[0,0,0]},{"key":"top","brickId":"0x17300002A658B001","at":[0,4,0]}]}}` |
| `reload_content` | `{}` |
| `preview_template` | `{"id":"post","camera":{"width":512,"height":512}}` |
| `preview_biome` | `{"id":"meadow","seed":7,"origin":[-5,6],"size":[2,1]}` |
| `preview_region` | `{"seed":7,"origin":[-5,6],"size":[2,1]}` |
| `insert_content` | `{"id":"post","at":[0,0,0],"name":"lamp"}` |
| `publish_content` | `{}` |
| `rollback_content` | `{"release":1}` |

Use `validate_content` with an `asset` to check a candidate and its dependants against the loaded definitions. To replace an asset, supply its current `expectedVersion` and a higher `version` with the same ID and kind. After external edits, `validate_content` with `{}` checks the files on disk. Call `reload_content` to adopt them without restarting. A failed reload keeps the last working definitions.

The three previews return a PNG, counts and grid `validation` for a temporary model of up to 1,000,000 triangles. Preview IDs are local to the result. For each ID in `validation.collisions[].instanceIds` or `validation.separated`, `validation.placementKeys` provides the stable placement key, such as `tile/-4/6/post/top`. Separate ground plates can appear as disconnected components.

All previews accept an optional `camera` with the same fields as `render_model`. For a single template use `preview_template`. For a fixed biome use `preview_biome`, or let `preview_region` choose by climate. Both default to seed 42, origin `[0,0]` and size `[2,2]`. Origin and size use 8 × 8 stud plots, with 1–16 plots per axis.

`insert_content` places the minimum corner of an expanded template at `[x,layer,z]` as one undoable group with fresh instance IDs. Run `validate_model` to check the fit. Previews and insertions preserve all six material codes, including when a template rotates the brick.

`publish_content` saves an immutable numbered local pack in `.frustum/` and returns its `release`. `rollback_content` switches the published pointer to an existing release. Both leave the working definitions and active model unchanged. Previews and insertions always use the loaded working definitions.

### Explore a world

For stdio, start with `--content-dir /absolute/path/to/frustum/content` to use the [default game library](../content/). The world discovers biome IDs automatically. Include at least one land biome and exactly one biome defining [`world.water`](../crates/frustum-content/README.md#water-and-shorelines). Each `create_world` takes a snapshot of the loaded library and replaces the session’s previous world on success. Later library changes take effect when you create another world. World edits leave the open model, its revision and undo history unchanged.

New worlds use the [generation profile](../content/world/generation.json). For a different map, supply any of the three scales to `create_world`. For example, `{"seed":201,"biomeScale":0.5,"waterScale":1,"formationScale":1}` halves the climate spacing and keeps the original water and formation scales. The [multipliers](../crates/frustum-world/README.md#world-scale) accept 0.50 through 2.00 in steps of 0.01. Use `{"seed":201,"roads":{"enabled":false}}` to disable [generated roads](../crates/frustum-content/README.md#roads-between-buildings) on a fresh world. When restoring a save, pass only `changes`. Omitted scales in a save mean 1 and omitted road settings keep generated roads off.

The `create_world` result includes `particlesByBiome` and `particlesBySurface` for the active pack. To change an effect, edit the biome's [particle rules](../crates/frustum-content/README.md#particle-rules) through `get_content` and `update_content`. Test with a new session world. Publish the release and use `reload_live_world` with that release to send the rules to connected clients. The browser animates the effects. Static MCP views omit them.

A **plot** covers 8 × 8 studs. A **chunk** contains 8 × 8 plots, or 64 × 64 studs. Both use signed `[x,z]` coordinates. Plot `[-1,0]` lies in chunk `[-1,0]`, which spans plots −8 through −1 on X and 0 through 7 on Z. Try raising this plot and building a cottage.

| Tool | Example arguments |
| --- | --- |
| `create_world` | `{"seed":42}` |
| `preview_world` | `{"origin":[-64,-64],"size":[128,128]}` |
| `find_location` | `{"near":[0,0],"radius":128,"water":"river"}` |
| `edit_terrain` | `{"plot":[-1,0],"elevation":42}` |
| `mine_cell`, `restore_cell` | `{"x":-1,"y":28800,"z":0}` |
| `edit_section` | `{"chunk":[-1,0],"section":300,"min":[56,0,0],"max":[64,18,8],"fill":"air"}` |
| `place_structure` | `{"plot":[-1,0],"template":"cottage"}` |
| `inspect_chunk` | `{"chunk":[-1,0],"details":true,"includeChanges":true}` |
| `validate_world` | `{"chunk":[-1,0]}` |
| `regenerate_chunk` | `{"chunk":[-1,0]}` |

Try `create_world` with `{"seed":80,"biomeScale":1,"waterScale":1,"formationScale":1}` and `inspect_chunk` with `{"chunk":[-1,3]}`. The `scenery` list includes the Glacier ice arch at `[-10,23]` even though its anchor lies in a different chunk. Run `validate_world` on any of its four chunks to check the entire arch. The result includes `checkedScenery`.

For manual placement, use `place_structure` with `{"plot":[-10,23],"template":"glacier-arch"}`. The northwest plot anchors the whole [template](../crates/frustum-content/README.md#large-scenery-templates). The returned `size` is in plots. Replace the template at its anchor or use `regenerate_chunk` on any intersecting chunk to clear the placement along with that chunk’s other edits.

The terrain PNG shows relief, biomes and water. Reserved building footprints, roads, paths and squares use flat colours. Their legend entries appear only when visible. X increases to the right and Z down from the top-left `origin`. The default view covers 128 × 128 plots centred on `[0,0]`. Each axis accepts 1–256 plots. Use the returned `pixelsPerPlot` and `legend` to read the map. `inspect_chunk` counts bricks and features. Set `details` to include the surface and feature on each plot. Each shoreline, scenery or building brick spanning several plots counts once, in the `partCount` of the plot containing its northwest corner.

`find_location` returns the nearest plot matching all supplied filters within a radius of 0–128 plots (default 64). Set `biome`, `water` (`dry`, `river`, `lake` or `ocean`), `surface` (an ID from `create_world.surfaceIds`), `hasSurface` (boolean), `formation` (a [shape type](../crates/frustum-content/README.md#formations-and-surfaces)), `formationId` (a biome-local name), `minElevation` or `maxElevation`. A dry plot has no water and may contain a damaging surface. Use `{"water":"dry","hasSurface":false}` to find ordinary land.

Use `create_world` with `{"seed":201}` to list `formationsByBiome`. Try `find_location` with `{"biome":"desert","formation":"dune","formationId":"high-dunes","near":[-31,41]}`. Changing the ID to `low-dunes` finds the second dune profile. Use `{"formation":"arch","near":[64,-41]}` for the sandstone arch. Both `preview_world` and `inspect_chunk` count plots by type in `formations` and by ID in `formationIds`.

Try seed `17427` with `{"surface":"lava","formation":"crater","radius":32}`. The resulting plot reports `surfaceId` and `formation`. The map reports counts by `surfaces` and `formations` and the configured RGB colors in `surfaceLegend`. Ground contact applies the configured `damagePerSecond`. Players respawn at zero health.

On seed `80`, call `find_location` with `{"surface":"ice","formation":"channel","radius":36}` to find the frozen channel at plot `[7,-8]` in Glacier. Use `"formation":"basin"` to find the frozen lake. Both are safe to walk on and count as dry terrain.

Generated water uses sea-relative layer 0. Use `inspect_chunk` with `details: true` to read `basin.depth` in Quad layers and `basin.spring` on wet plots. Generated land and terrain edits span −32,748 to 32,787 sea-relative Quads. Absolute column heights range from bedrock at 0 to the sky at 65,535. Buildings and templates must fit inside these boundaries. On seed 201, use `find_location` with `{"near":[-160,-50],"radius":0,"minElevation":200}` to inspect an 80-stud summit. Setting an elevation clears water and any feature. A structure replaces the feature on one dry plot and must fit within 8 × 8 studs.

Use [mining cells](../crates/frustum-world/README.md#mining-cells) for globally aligned excavations. The point selects one 8 × 8 surface plate or an aligned 8 × 8 full brick four Quads high. For a surface cut use the absolute terrain top minus one. `mine_cell` returns `removedQuads` and `restore_cell` returns `restored`. Both clear the draft player only on change. Live edit batches accept `mineCell` and `restoreCell` with the same coordinates.

Use `edit_section` to change only the terrain inside a box. The table example excavates the last plot along X at the northern edge of chunk [-1,0], from absolute layer 28,800 up to 28,818. Use `air`, `solid` or `water` for `fill`. Bounds are section-local [x,y,z] with an exclusive maximum. X/Z use 8-stud steps from 0 to 64 and Y uses Quad layers from 0 to 96 (63 in the final section). The result includes `changedPlots`. Inspect the result with `inspect_chunk` using the same `chunk` and `section`. For live editing add `"kind":"section"` to these fields in an `edit_live_world` action. See [terrain restrictions and save limits](../crates/frustum-world/README.md#editing-a-section).

To create a column with a flooded passage, call `edit_terrain` with `{"plot":[-1,0],"column":{"top":32768,"cavities":[{"bottom":32640,"top":32670}],"water":[{"bottom":32640,"top":32644}]}}`. Column boundaries use absolute Quad layers measured from bedrock. Use `inspect_chunk` with `{"chunk":[-1,0],"section":340}` to inspect the passage and its exposed faces. On a running server, send the same `plot` and `column` in a `kind: "column"` action through `edit_live_world`, then use `inspect_live_world` with the chunk and section.

To find an independent lake in the bundled pack, use `create_world` with `{"seed":201}` and `find_location` with `{"formation":"lake","water":"lake","near":[249,-84],"radius":0}`. Read `surface.lakeLevel` for the waterline and `surface.elevation` for the bed, both relative to sea level in Quads. The shaft is at `surface.caveEntrance`. Try `[185,-151]` for a sealed cave with a dry entrance. Detailed chunk plots include absolute `column.cavities` and `column.water` intervals.

In packs with seeded caves, `find_location` accepts `{"formation":"cave"}` and reports the landing as `surface.caveEntrance` in world plots. Use `{"formation":"dry-basin","maxElevation":-1}` to find exposed dry ground below sea level.

`validate_world` checks surface bricks and features for grid collisions and stud connections. It checks all shoreline layers in the chunk together, treating their 8×8 supports as a shared foundation even at different heights. It checks each building touching the chunk once, treating its ground bricks as one foundation and including parts across chunk boundaries. Other plots are independent. Tunnel floor tiles and lintels use the floor and ceiling of the cavity as supports. A bridge girder spanning open water can bear on neighbouring plots. Where a pier exists, the validator checks its connections down to the bed. The result lists up to four failures with stable placement keys. `checkedPlots` can exceed 64 when a building or large template extends beyond the chunk. A chunk can contain up to 100,000 bricks. Validation allows up to 6,000,000 triangles across the checked parts.

`regenerate_chunk` clears plot edits within a chunk and removes every whole building that touches it. To keep the world beyond the session, save the `changes` object returned by `inspect_chunk` with `includeChanges:true`. It includes the seed (default 42), world scales and overrides for up to 4,096 plots and 128 building plans across the whole world. Pass it as `changes` to `create_world` and omit `seed`. Restore requires a matching content checksum and preserves the saved generator version (1 or 2). New worlds and `reset_live_world` use version 2.

### Plan a vehicle route

`vehicle_route` finds a lane between two `[x,z]` plots on [generated streets](../crates/frustum-world/README.md#generated-roads) in the session world. It leaves the player and world unchanged. Try crossing the river bridge with the default game library.

| Tool | Example arguments |
| --- | --- |
| `create_world` | `{"seed":201}` |
| `vehicle_route` | `{"from":[87,58],"to":[87,65]}` |

This trip covers 56 studs on the southbound lane, 8 studs above sea level. The planner snaps both endpoints to lane centres. On two-lane roads it keeps right. Local streets use a shared lane.

- `distanceStuds` is the length of the route through the ordered `waypoints`. Each waypoint is an absolute `[x,y,z]` position in studs with Y relative to sea level.
- Each entry in `steps` names its routing cell by the northwest plot (`cell`) and gives a zero-based `firstWaypoint` index. The `maneuver` is `straight`, `left`, `right` or `roundabout`. The `bridge`, `tunnel` and `switchback` flags identify special sections.

Footpaths and manually paved streets are outside the network. Editing or removing generated paving can close a routing cell. A disconnected trip or a search exceeding 256 cells returns an error. For other sample trips, see the [viewer’s road tours](../client/README.md#plan-a-vehicle-route).

### Build a street and check access

In a fresh world, build a house with a path outside the front door. Check the same walk twice. The closed door blocks the first attempt. With the door open, the player walks north through the entrance, moves west to the side stairs, climbs north and crosses the landing east to the middle window.

| Tool | Example arguments |
| --- | --- |
| `create_world` | `{"seed":17427}` |
| `place_building` | `{"id":"home","plot":[7,-1],"elevation":12,"plan":{"kind":"house","open":false}}` |
| `pave_street` | `{"from":[7,2],"to":[9,2],"elevation":12,"paving":"path"}` |
| `check_route` | `{"near":[68,19],"target":[68,-5],"targetY":13.333,"inputs":[{"movement":[0,-1],"steps":69},{"movement":[-1,0],"steps":56},{"movement":[0,-1],"steps":110},{"movement":[1,0],"steps":60}]}` |
| `set_door` | `{"id":"home","open":true}` |
| `check_route` | `{"near":[68,19],"target":[68,-5],"targetY":13.333,"inputs":[{"movement":[0,-1],"steps":69},{"movement":[-1,0],"steps":56},{"movement":[0,-1],"steps":110},{"movement":[1,0],"steps":60}]}` |
| `validate_world` | `{"chunk":[0,-1]}` |
| `remove_building` | `{"id":"home"}` |

`place_building` flattens the site to `elevation` in Quad layers. The northwest corner after rotation is `plot`. Use a `house` (3 × 3 plots), `shop` (3 × 2) or `tower` (2 × 2). Optional `plan.direction` counts clockwise quarter turns from a south-facing entrance (0–3). Choose a `plan.palette` of `classic` (default), `coastal` or `orchard`. Use 1–64 lowercase letters, digits, hyphens or underscores for the ID. Reuse an ID with a complete plan to move or replace a building. `inspect_chunk` lists the buildings touching that chunk.

Houses default to one four-stud door hinged on the left as seen from outside. Shops and towers default to double doors. Doors start open and swing inward. For houses and shops, set `plan.doorLayout` to `left`, `right` or `double` to choose another layout. Towers require a pair. See [door options](../crates/frustum-architecture/README.md#doors) for the five designs and optional threshold tiles.

The `set_door` tool and live `door` action operate the whole entrance by default. For a double entrance, set `leaf` to `left` or `right` to operate one side. Set `outward` to `true` for a swing toward the street or `false` for a swing into the room. Omit it to preserve the swing direction.

Set `plan.handleColor` to a [door handle colour](../docs/brick-id.md#door-handle-colors) from 0 to 31. Both leaves of a double entrance share this colour unless you override the right leaf in `plan.rightDoor`. For example, `{"kind":"house","doorLayout":"double","handleColor":1,"rightDoor":{"handleColor":6}}` gives the left leaf a silver handle and the right leaf a copper one.

Buildings reserve their plots and require a site free of other buildings and plot edits. `pave_street` lays a straight inclusive strip along X or Z using `road`, `path` or `square`. Paving adds one Quad layer above the given ground elevation. It replaces existing plot edits and stops with an error if any plot is reserved.

`check_route` replays 1–64 [player inputs](#move-a-player) for up to 3,600 steps with a temporary player. The session player stays unchanged. Use absolute studs for `near` and `target` on X and Z. Add `targetY` for a 3D distance check at a particular floor. `reached` requires a grounded position within `tolerance` (0–8 studs, default 1) and no respawns during the replay. Check `start` for the actual spawn point, `firstReachedStep` for the first hit and `end` for the final state. A failed walk describes that input sequence only.

### Move a player

With `--content-dir` and the [default game library](../content/), try this short jump. The MCP session controls one player independently of the web explorer and the editable brick model. Only `step_player` advances the simulation.

| Tool | Example arguments |
| --- | --- |
| `create_world` | `{"seed":17427}` |
| `spawn_player` | `{"near":[4,4]}` |
| `step_player` | `{"movement":[1,0],"sprint":true,"jump":true,"steps":12}` |
| `get_player` | `{}` |
| `step_player` | `{"steps":60}` |

`spawn_player` searches for a clear, dry start near absolute `[x,z]` in **studs**, defaulting to `[0,0]`. Plot `[x,z]` has centre `[8x+4,8z+4]`. The search extends up to 128 plots in each direction and checks at most 4,096 candidate positions.

All three player tools return `position` at the feet in `[x,y,z]` studs, `velocity` in studs per second, `grounded`, horizontal `distance` in studs, `respawns` and the step duration `dt` in seconds. One stud of height equals three Quad layers.

Each call holds the world-axis `movement` vector, `sprint` and `jump` for 1–600 steps at 60 Hz. Defaults are one step, `[0,0]` and both buttons released. Each axis accepts −1 through 1. Hold jump for a single takeoff, then release it before the next jump. In deep water, hold `sprint` to dive or `jump` to rise. Release both to float back up. A river current can carry a swimmer even when `movement` is zero.

Invalid input or failure to find a dry start leaves the current player unchanged. Creating or restoring a world and any successful terrain, structure, street, door or chunk edit clear the player. Spawn again before inspecting or stepping. The world’s `changes` object excludes the player.

### Generate architecture

Start an empty model, then call `generate_assembly` with this gateway recipe. The base and arch become separate groups. A single `undo` removes both.

```json
{
  "requireConnected": true,
  "components": [
    {"kind":"wall", "name":"Landing", "at":[-6,0,-3], "width":12, "depth":6, "height":2},
    {"kind":"arch", "name":"Gate", "at":[-6,2,-1], "span":8, "accentColor":"#CB9038"}
  ]
}
```

You can also call any generator directly. Each example below assumes an empty model. To put the same structure in a recipe, add a `kind` field such as `"dome"` to its arguments.

| Tool | Example arguments |
| --- | --- |
| `generate_wall` | `{"at":[0,0,0],"width":24,"height":12,"depth":2,"brickLength":8}` |
| `generate_stairs` | `{"at":[0,0,0],"width":6,"steps":4,"rise":2,"tread":2}` |
| `generate_arch` | `{"at":[-6,0,-1],"span":8,"clearance":20,"depth":2,"pierWidth":2}` |
| `generate_tower` | `{"center":[14,0,14],"radius":4,"height":32,"symmetry":{"center":[0,0],"copies":4}}` |
| `generate_dome` | `{"center":[0,74,0],"radius":12,"height":56,"profile":"onion","smoothness":"high","hollow":true,"color":"#FFF7E4"}` |

**Placement.** X and Z count studs. Y, height, clearance and rise count Quad layers (4 per Full brick). Use `direction` from 0 to 3 for clockwise quarter turns. Rectangular structures use the minimum world corner `at: [x,y,z]` after rotation. Domes and towers use the base centre `center: [x,y,z]` on a grid intersection. The optional `symmetry` rotates the entire placement about a vertical axis through `[x,z]`. Use 2 or 4 copies including the original. All copies share a group.

**Dimensions.** Values are integers. Each generator uses ordinary Frustum parts with existing brick IDs.

| Generator | Required | Options and defaults |
| --- | --- | --- |
| Wall | `width` and `height` 1–256 | `depth` 1–32 (1), `brickLength` 2–32 (8). Staggered joints tie the courses together. A one-layer wall must fit on one brick. |
| Stairs | `width` and `steps` 1–32 | `rise` 1–8 (2), `tread` 1–16 (2). The steps ascend toward local −Z. Total depth is steps × tread. |
| Arch | `span` 1–30 | `clearance` 1–256 (20), `depth` and `pierWidth` 1–32 (2). Width is span + two piers. The Arch Brick adds 4 layers above the clearance. |
| Tower | `radius` 2–16, `height` 2–256 | `hollow` defaults to true for interlocking stepped rings. Set false for stacked Round Bricks. |
| Dome | `radius` 3–16, `height` 8–96 | `profile` defaults to `hemisphere` and also accepts `onion`. Use `smoothness` of `high` (default) or `standard`. Set `hollow` to false to fill the shell. Radius describes the widest section. |

**Tower and dome courses.** Each generator joins adjacent opaque rectangular pieces in the same course into bricks up to 8 × 8 studs. It keeps existing larger pieces, sloped and round shapes, and translucent joints intact. Trim stays separate even when both colours match. Joining happens before rotation, symmetry copies and instance ID assignment, so every copy has the same layout. Walls keep their requested `brickLength` and staggered joints.

**Editing.** Set a unique `name` or let Frustum choose `wall`, `wall-2` and so on. `color` accepts a palette name or hex colour and defaults to `#FFF7E4`. Optional `accentColor` highlights details such as ribs, caps or alternating steps. Use `get_model` with a `group` to inspect its bricks, or `save_prefab` to keep it. The response includes `instanceIds`, `addedCount`, `connectedComponents` and a summary per component with its group, minimum corner `at` and exclusive upper bound `endExclusive`.

**Validation.** Every generator checks the entire result for collisions. `generate_assembly` accepts 1–128 components and checks them together. Set `requireConnected` to true to reject disconnected assemblies, including any previously placed bricks. It defaults to false so you can build separate sections. A rejected request leaves the model, groups, history and next ID unchanged. The [model limits](#edit-on-the-grid) apply to the entire result. Use `analyze_support` to check support from below.

To select a custom slope, call `suggest_bricks` with `{"angleDegrees":25,"width":1,"maxLength":8,"limit":3}`. It ranks actual slope profiles by angular error from horizontal, including the flat stud row in the footprint. A 1 × 3 Full Slope matches 25°. Use `inverted:true` for Inverted Slopes and `height:"quad"` for Quad bodies. Omitted width, maximum length and result limit default to 1, 32 and 3. This tool leaves the model unchanged.

See the [garden pavilion](../examples/architecture/README.md) for a runnable example of all five generators in one recipe.

### Edit on the grid

To make a two-piece stack, first call `create_model` with `{"name":"Stack"}`, then pass this object to `add_bricks`.

```json
{
  "bricks": [
    {"at": [0, 0, 0], "size": [2, 4], "color": "#2461DB"},
    {"at": [0, 4, 1], "size": [2, 2], "shape": "slope", "color": "#FFBA24"}
  ]
}
```

- `at` is the minimum corner `[x,y,z]`. Each coordinate ranges from −32800 to 32800. X and Z count 10 mm cells. Y counts Quad layers of 10/3 mm. A `full` body adds four layers and a `quad` adds one.
- `size` is the world footprint after rotation, 1–32 cells on each axis. `direction` counts clockwise quarter-turns from above, 0–3. A turn alone keeps the local dimensions and the minimum corner.
- `shape` accepts `brick`, `slope`, `innerCorner`, `tile`, `convexCorner`, `invertedSlope`, `convexInvertedSlope`, `invertedInnerCorner`, `ridgeTile`, `roundBrick`, `archBrick`, `door` and `minifigure`. New parts default to `brick`, `full` and direction 0.
- `color` accepts a palette name or a six-digit sRGB value such as `#2461DB`. In MCP edits, a valid hex colour takes precedence over a palette name with the same spelling. The ID stores the nearest RGB666 colour. Bricks sharing one palette entry can have different finishes.
- A batch either succeeds completely or leaves the model and undo history unchanged. Each success advances the revision. The last 32 edits are undoable.
- The editor accepts up to **1,000,000 bricks** and **500,000,000 display triangles** per model. Each placement counts toward both limits, even when bricks share a mesh. Large previews, validation and exports can exhaust available memory before reaching these limits.

To build a corner overhang, place a 2 × 2 `invertedInnerCorner` on a 2 × 2 `innerCorner` with the same direction. Three pockets seat on the lower part’s L-shaped stud pattern. The top has all four studs.

To cap a roof, use `ridgeTile`. It has a pocket under every cell and a smooth top with no studs. The central ridge runs along X for directions 0 and 2, or along Z for directions 1 and 3.

To centre a column on a fully studded 9 × 9 Quad brick at `[0,0,0]`, place a 3 × 3 `roundBrick` at `[3,1,3]`. Five studs seat in a cross. Open cutouts along the rim clear the four corner studs without connecting to them. Unequal dimensions give an elliptical footprint. Sizes 1 × 2, 2 × 1 and 2 × 2 can rest on a plate but have no connectors, so `validate_model` reports them as disconnected and `find_placements` returns no matches.

For a hinged leaf in the model editor, use `{"at":[0,0,0],"shape":"door","doorDesign":2,"color":"#287DA1","handleColor":1}`. The [design code](../docs/brick-id.md#door-ids) defaults to Classic. The [handle palette](../docs/brick-id.md#door-handle-colors) has 32 colours, starting with brass (0, default), silver (1) and black (2). Change the handle independently with `update_bricks` using `{"changes":[{"instanceId":1,"handleColor":2}]}`. With `"details":true`, `get_model` reports both `handleColor` and its sRGB value in `handleColorHex`.

Leave 4 × 1 studs and 20 Quad layers clear, with wall support at the hinge side. A separate 4 × 1 Quad Tile can share the mounting origin. It occupies the bottom layer and can support an adjacent hinge regardless of placement order. The editor validates the closed mounting position. Building plans control movement in the world.

An 8 × 2 Full brick can serve as a lintel above a pair of hinged leaves. It must be the first piece above all eight cells of the doorway. A minifigure reaching into that space from the next row interrupts the span. Place Full bricks at the lintel’s height across both studs at each end. `validate_model`, `simulate_gravity` and `validate_route` use these side connections. The lintel stays attached to its end beams even if one or both leaves and their hinge posts settle lower. The hinge posts alone cannot hold the lintel.

For a semicircular opening, place a Full 4 × 1 `archBrick` on a 4 × 1 brick. The outer two studs seat in the feet. The middle two clear the opening without connecting. The Quad arch is lower and would hit those middle studs. Use separate supports under its feet. Arches spanning one or two cells have no pockets. Every size has a fully studded top.

Placement and validation check each tapered stud against the facets of the arch. The opening still counts as occupied for body collisions, so a separate brick in the tunnel can trigger an overlap warning.

### Pose a minifigure

Start with an empty model. Call `add_bricks` with `{"bricks":[{"at":[0,0,0],"size":[2,1],"color":"#304861"}]}` for a base. The following example assumes the figure receives instance 2. Use the actual `instanceId` returned by `add_minifigure`.

| Tool | Example arguments |
| --- | --- |
| `list_poses` | `{}` |
| `find_placements` | `{"shape":"minifigure","at":[0,4,0],"figure":{"pose":"waving"}}` |
| `add_minifigure` | `{"at":[0,4,0],"color":"#DE4932","armColor":"#FFF6DF","legColor":"#254260","hairStyle":"swept","hairColor":"#663D2A","pose":"waving"}` |
| `get_minifigure` | `{"instanceId":2}` |
| `pose_minifigure` | `{"instanceId":2,"pose":{"head":-18,"leftArm":32}}` |
| `update_bricks` | `{"changes":[{"instanceId":2,"figure":{"armColor":"torso","handColor":"#FFBD45"}}]}` |

Shape 42 uses a fixed local 2 × 1 Full foot grid. Omit `size` to infer the world footprint. The figure faces +Z at direction 0. Its bareheaded standing height is 16 Quad layers (53.33 mm). The `at` coordinate anchors the foot grid. Arms can extend outside it.

`standing`, `waving` and `cheering` accept two studs. `walking` plants the right foot. `sitting` has no planted feet, so use a smooth tile and expect the figure to be reported as disconnected. Calling `pose_minifigure` with a name sets all five joints. An object changes just the supplied angles, in whole degrees. Use −90 to 90 for `head`, −90 to 180 for `leftArm` and `rightArm`, and −60 to 90 for `leftLeg` and `rightLeg`. Positive limb angles swing forward. `mirror_group` swaps left and right limbs and reverses the head turn.

The torso uses `color`. Optional `headColor`, `armColor`, `handColor` and `legColor` take exact `#RRGGBB` colours. The sleeves follow the torso by default. Use `"torso"` to restore this after an override. Pass these fields and `pose` directly to `add_minifigure`, or nest them in `figure` for `add_bricks`, `update_bricks` and `find_placements`. The 64-bit `brickId` stores the shirt colour, material codes, direction, hairstyle, hair shade and sitting state. Both legs at 90° set the sitting bit. Changing these fields preserves the `instanceId`. JSON records the complete pose and other colours.

Use `hairStyle` with `short`, `none`, `swept`, `bob` or `bun`. The server snaps `hairColor` to the closest shade in the 32-colour palette. `list_poses` returns the full palette and style names. `get_minifigure` returns the chosen shade.

**Check a route.** Use an existing figure’s ID and an ordered path of 1–512 foot-grid corners. For example, on a studded floor at layer 4, call `validate_route` with the following arguments.

```json
{
  "instanceId": 2,
  "stops": [{"at":[0,4,0]}, {"at":[0,4,3]}, {"at":[2,4,3]}],
  "liftLayers": 1,
  "figure": {"hairStyle":"bun"}
}
```

The check leaves the visitor, pose and revision unchanged. It tests both feet for stud connections, checks collisions and requires one connected assembly at every stop. The check counts supported door hinges and tests whether the visitor interrupts a lintel at that stop. Each stop can override `direction`. The optional `figure` overrides the pose or appearance for the check.

By default only the stops are checked. Set `liftLayers` to 1–32 to sample vertical movement and intermediate cells above the higher of two adjacent stops. Lifted routes require axis-aligned segments and a constant facing. The server allows up to 8,192 extra collision samples and reports the first 32 failures with zero-based stop indices. The samples use conservative grid bounds. They cannot establish continuous motion or balance.

### Pick a brick and inspect a connection

The following example works in a fresh session. First call `add_bricks` with `{"bricks":[{"at":[-4,0,-1],"size":[8,2],"color":"#0077CC"}]}`. The example assumes the base gets instance ID 1 and the render returns revision 1. In a running session use the values the server returns.

| Tool | Example arguments |
| --- | --- |
| `render_model` | `{"width":400,"height":300,"pitch":90,"yaw":0}` |
| `pick_brick` | `{"width":400,"height":300,"pitch":90,"yaw":0,"x":200,"y":150,"revision":1}` |
| `highlight_bricks` | `{"instanceIds":[1],"pitch":30}` |
| `get_available_studs` | `{"instanceIds":[1],"layer":4}` |
| `find_placements` | `{"at":[-4,4,-1],"size":[2,2],"shape":"slope","direction":1}` |
| `add_bricks` | `{"bricks":[{"at":[-4,4,-1],"size":[2,2],"shape":"slope","direction":1,"color":"#CC0011"}]}` |
| `get_neighbors` | `{"instanceId":2}` |
| `measure` | `{"from":1,"to":2}` |

`pick_brick` reads zero-based pixels from the top left of the original `render_model` PNG. Reuse its width, height, yaw and pitch. Supply the returned `revision` to reject a stale pick. The result gives `instanceId`, `brickId`, the minimum grid corner `at` and the visible surface point `pointMm`. Background returns nulls. Highlighting mutes the rest of the model and leaves the palette unchanged.

`render_model`, highlights and picking omit individual studs seated between opaque parts. Layer previews recalculate coverage using only the parts in view. Sections retain internal studs so a cut can reveal them inside pockets. Model data, connection queries and exports keep every stud.

An available stud's `at` is the cell on the seating layer. Pass it to `find_placements` to seat a pocket there. Copy the chosen result's **origin** `at` to `add_bricks`, along with the same shape, size, direction and height. These coordinates can differ, particularly for inverted slopes. The search checks body occupancy and stud clearance above and below. It ranks candidates by seated stud counts below, then above. It requires support from below and returns up to 20 results by default, or 100 with `limit`. If `searchComplete` is false, narrow the search using a stud, layer or supporting IDs. `truncated` also covers results omitted by the output limit.

`get_neighbors` separates stud connections above and below from side adjacency. It and `get_available_studs` accept `offset` and `limit` (default 100, maximum 256). Continue from `nextOffset`. `measure` reports the grid offset between minimum corners, distance between base centres in millimetres and gaps between axis-aligned mesh bounds. The bounds include studs and can overlap even when surfaces clear.

### Reuse assemblies

Continue with the slope from the previous example. Each copy tool leaves the original in place, returns fresh IDs and accepts a new group `name` for the copies.

| Tool | Example arguments |
| --- | --- |
| `create_group` | `{"name":"left","instanceIds":[2]}` |
| `mirror_group` | `{"group":"left","axis":"x","plane":0,"name":"right"}` |
| `repeat_group` | `{"group":"left","step":[2,0,0],"count":2,"name":"middle"}` |
| `get_model` | `{"group":"middle","details":true}` |
| `save_prefab` | `{"group":"middle","name":"roof"}` |
| `list_prefabs` | `{}` |
| `insert_saved_prefab` | `{"prefab":"roof","at":[8,0,0],"name":"secondRoof"}` |
| `fill_region` | `{"at":[-4,8,-1],"size":[8,2],"brickSize":[4,2],"height":"quad","color":"#0077CC"}` |
| `duplicate_group` | `{"group":"middle","offset":[0,5,0],"name":"secondRow"}` |

`get_model` lists the session's named selections in `groups`. Select one using `group` or filter by `instanceIds`. Removing a placement also removes its memberships. Empty groups disappear. Undo restores both geometry and membership. Names are unique within the model and may use up to 64 bytes. The session supports 4,000,000 total memberships across all groups.

`mirror_group` reflects the footprint and slope orientation across the specified X or Z grid line. A brick covering X from −4 to −2 moves to X from 2 to 4 when mirrored about zero. `repeat_group` adds `count` copies at successive multiples of `step`. Like ordinary additions, copies may overlap or float while editing. Check them with `validate_model`. `fill_region` fills a single course, trims end pieces and rejects any result with collisions.

Group names and checkpoints live in the current process. The v1 model export retains all placements and IDs. To reuse a group across sessions, `save_prefab` writes and returns a standalone JSON blueprint with its minimum corner at the origin, only the colours it needs and no placement IDs. Call **`insert_prefab`** with that returned `blueprint` object, an `at` corner and a fresh group `name`. It reconciles colours by RGB and assigns new IDs. You can also load the saved file with `--input`.

Sessions sharing the same `--output-dir` can reuse prefabs by name. `save_prefab` returns the actual `prefab` stem, including any numeric suffix, and writes an empty `.prefab` marker beside its JSON. Keep both files together. `list_prefabs` returns the marked stems in sorted order. Pass one to `insert_saved_prefab` with an `at` corner and a new group `name`. Older JSON files still work with `insert_prefab`.

### Inspect the interior and try changes

| Tool | Example arguments |
| --- | --- |
| `render_views` | `{"views":["front","right","top","isometric"],"width":512,"height":512}` |
| `render_section` | `{"axis":"z","at":0.5,"keep":"lower","yaw":0,"pitch":15}` |
| `render_layers` | `{"minLayer":4,"maxLayer":7}` |
| `preview_edits` | `{"update":{"changes":[{"instanceId":2,"color":"#339933"}]},"camera":{"width":400,"height":300}}` |
| `save_checkpoint` | `{"name":"before-roof"}` |
| `restore_checkpoint` | `{"name":"before-roof"}` |
| `get_inventory` | `{}` |
| `analyze_support` | `{}` |
| `simulate_gravity` | `{"groundLayer":0}` |
| `optimize_bricks` | `{"apply":false}` |

`render_views` labels each PNG in the requested order. It also supports `back`, `left` and `bottom`. Dimensions range from 64 to 800 pixels per view. A section clips the mesh at an X, Y or Z grid coordinate and tints cut surfaces amber. Keep `lower` or `upper` coordinates and look from the removed side. For a horizontal cut from above, use `axis:"y"`, `keep:"lower"` and `pitch:90`. Layers show whole bricks whose base Y falls between inclusive bounds. At least one bound is required.

`preview_edits` takes any combination of `remove`, `update` and `add` with the corresponding tool arguments, in that order. It returns counts, validation and a PNG for nonempty results. Preview IDs are provisional. The model, revision and undo history stay unchanged. Save up to eight named checkpoints per process. Use `replace:true` to reuse a checkpoint name. Restoring one is undoable, even after `create_model`.

- `get_inventory` counts exact design IDs, including colour and orientation.
- `analyze_support` treats the lowest occupied layer as the base and follows seated studs downward. It flags unsupported pieces and overhangs beyond the outer rows and columns carrying each part. Internal gaps and loads are outside this check.
- `simulate_gravity` suggests downward grid moves for a collision-free assembly. Seated connections, supported door hinges and fixed lintels over paired doors stay rigid. The floor defaults to the lowest occupied layer. Inspect the returned `changes` with `preview_edits` or pass them to `update_bricks`. This calculation ignores rotation, friction and tipping.
- `optimize_bricks` proposes full-edge merges of standard bricks or tiles at the same layer with matching colour, material codes, height and shape. It preserves studs and pockets, skips named groups and keeps the lowest ID per merge. A merge that resizes a paired door’s lintel must include all of its end supports, even when the selection covers only part of the doorway. Merging transparent bricks removes internal faces and can change their apparent tint. Use `instanceIds` to limit the search or group panes that should stay separate. Review `replacements` before using `apply:true` to commit one undoable edit. The greedy search can leave further possible savings.

### Check the result and save

`render_model` returns PNG image content in the tool response. Yaw starts at +Z and turns towards +X. Pitch runs from −90° underneath to 90° overhead. Each image dimension accepts 64–1600 pixels. The server frames the entire model automatically.

`get_statistics` reports counts by shape, unique designs, dimensions in millimetres including studs, and display triangles. `validate_model` checks occupied cells, stud clearance and connected components. Repeated validation of the same revision reuses the report. After edits, Frustum refreshes the affected grid columns and recomputes connectivity. It uses a full sweep for ordered collision diagnostics. Overlapping and disconnected pieces can be edited. The report lists up to 32 collision pairs and 64 placements outside the largest component. Round bricks leave cells wholly outside the ellipse free. Posed figures use vertical bounds per occupied cell. Partly covered cells, arch openings and inclined bodies occupy full grid cells for body collisions, so the report may flag overlaps even when the surfaces clear. Validation does not predict strength, balance or print tolerances.

`export_model` always writes a fresh file in the configured directory and returns its path. An optional `name` is a file stem of 1–100 ASCII letters, digits, hyphens or underscores. Existing names receive a numeric suffix. With `embed: true`, the result also includes an MCP resource containing the file.

| Format | Contents |
| --- | --- |
| `json` | Resolved v1 placements, palette, instance IDs, exact brick IDs including material codes, and figure settings. Reload with `--input` or `create_model`. |
| `glb` | Y-up scene in metres with one node per placement. Node `extras` include both IDs and any `figure` settings. PBR materials carry colour, roughness, metalness, alpha and emission. Viewers need the corresponding glTF extensions for transmission, custom IOR and emissive strength above 1. |
| `stl` | Z-up binary STL in millimetres. Each brick contributes its own closed print mesh at its assembly position. Shells remain separate, with no colours or IDs. Posed limbs overlap at the joints and do not move in the print. |

## Development

```sh
cargo test --locked --manifest-path mcp/Cargo.toml
cargo clippy --locked --manifest-path mcp/Cargo.toml --all-targets -- -D warnings
```

The integration tests launch the actual executable, exchange MCP messages over stdio, and check the loopback preview against the exported model.
