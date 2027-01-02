# Frustum world explorer

Walk through an original brick landscape as a minifigure or explore it from above. The [world generator](../crates/frustum-world/README.md) and [wgpu renderer](../crates/frustum-renderer) are Rust crates compiled to WebAssembly. The offline explorer and the multiplayer game share the same renderer. The build embeds both Wasm modules, the content pack, font and UI in one HTML file.

The viewer selects WebGPU when the browser provides an adapter. Use HTTPS or localhost for WebGPU. On browsers without a WebGPU adapter, wgpu uses its WebGL 2 backend. Open **?** and look under **Renderer** to see which backend is active.

The [viewer](viewer.mjs) runs the frame loop and [walk.mjs](walk.mjs) connects keyboard and touch events to WebAssembly. The [Rust walking controls](../crates/frustum-world/src/controls.rs) interpret the joystick, turn and zoom the camera, and produce the same movement, sprint and jump inputs for offline and multiplayer games. The [Rust renderer](../crates/frustum-renderer/src/gait.rs) animates each player from their actual movement after collisions. [`client/build.mjs`](build.mjs) bundles the client with the [game library](../content/) and [world saves and tours](../content/world/).

## Run locally

Use stable Rust with rustup, Node.js 22 or newer and a browser supporting WebGPU or WebGL 2. From the repository root, run

```sh
rustup target add wasm32-unknown-unknown
npm run world
```

Open `target/world/index.html` in a browser. Alternatively, run `npm ci` and `npm start` and visit [the explorer in Brick Studio](http://127.0.0.1:4173/web/world.html). The same build writes the reusable pack to `target/world/world.frcp`.

The opening view, seed field and shuffle button use **generator version 2**. Check **? → Terrain** when sharing coordinates. Both the generator version and the [world scales](../crates/frustum-world/README.md#world-scale) affect where you end up. Saved worlds and authored tours retain their own settings.

The default seed is **201**. New worlds use half-width climate regions, 75% water scale and full-size terrain formations. In Explore, use **? → Jump to a plot** to visit the lake shore at `[0,-5]`, the ocean at `[-24,-30]`, the desert at `[-31,41]` or a snowy summit at `[-160,-50]`.

Try a [road tour](#plan-a-vehicle-route) to follow the 32-stud main street through Grassland. In Explore, jump to plot `[-78,35]` to see the paving change between Volcanic and Forest terrain.

Open **?** for shortcuts to buildings with [instance limits](../crates/frustum-content/README.md#instance-limits-and-placement). On the default seed, **View Minas Tirith** takes the camera to the southern entrance in Alpine. In multiplayer your character stays in place.

**Swim the reef** and **Walk the grassland** use generator version 1. **Visit volcano** and **Cross the glacier** use version 2. Plants and buildings depend on your pack. Tours require their biome in the active pack. Saved worlds such as Harbor Row and [Cross the glacier](../content/world/glacier.json) also require the pack used to author their edits.

## Plan a vehicle route

In the offline viewer, choose a road tour under **?** or append its fragment to the viewer URL. Each tour opens the [unedited road world](../content/world/roads.json) on seed 201 and fills in a sample trip. Reopen **? → Plan a vehicle route** and select **Plan route**.

| Tour | Fragment | From plot | To plot |
| --- | --- | --- | --- |
| Walk Main Street | `#roads` | `[11,70]` | `[37,72]` |
| Cross the river bridge | `#bridge` | `[87,56]` | `[87,68]` |
| Climb the switchback | `#switchback` | `[220,-262]` | `[231,-257]` |
| Explore the forest roundabout | `#roundabout` | `[83,118]` | `[89,124]` |
| Walk the alpine tunnel | `#tunnel` | `[212,183]` | `[230,184]` |

In any world with [generated roads](../crates/frustum-world/README.md#generated-roads) enabled, enter **From** and **To** as whole X and Z plot coordinates on connected streets. The [planner](navigation.mjs) snaps each end to a lane and shows the distance in studs and directions by plot. Planning leaves your minifigure in place. Close the guide to follow the cyan line on the minimap. White marks the start and green marks the destination. On short landscape screens, switch to Explore to see the minimap.

Use **Clear** to remove the directions and line. If terrain edits clear the route, choose **Plan route** again. The same [vehicle routing tool](../mcp/README.md#plan-a-vehicle-route) is available in MCP.

## Multiplayer

Run `npm ci` and `npm run multiplayer`, then open [the shared world](http://127.0.0.1:8080/) in two tabs. Each tab gets its own minifigure. The server supplies the generator version, seed and edits to every player. To play Harbor Row together, [load the example save explicitly](../crates/frustum-server/README.md#select-a-world). The [Rust server](../crates/frustum-server/README.md) handles physics, shared doors, checkpoints and [live MCP changes](../mcp/README.md#edit-a-live-multiplayer-world). In multiplayer, **Walk** returns to your player wherever you have moved the explorer camera.

Multiplayer tabs [reload automatically](../crates/frustum-server/README.md#automatic-client-updates) when they reconnect to a newer client build. Open **?** to see your client version alongside the world revision. The offline explorer never checks for updates.

## Play Harbor Row

Choose **? → Play Harbor Row** or open [the village directly](http://127.0.0.1:4173/web/world.html#village). You start in the market square facing the red brick house with a slate roof.

1. Hold **W** to cross the square. A door button appears within reach. Try **E** to close the front door, then **E** again to open it.
2. Walk through the doorway. Continue straight to explore the sitting room and kitchen. To go upstairs, move left with **A** just past the open door and climb the stairs along the wall with **W**.
3. Move right with **D** across the landing to the middle window. Press **V** once to see across the harbor at the figure's eye height. Drag to look around. Press **V** again to explore from above, and once more to return to the figure.
4. Press **R** to return to the square. The shop has a roof terrace. The stone tower has a second staircase leading to the battlements.

<img src="../docs/harbor-window.png" alt="The view from the upstairs window across the water to the lookout tower and ferry house" width="640">

The [camera](../crates/frustum-camera/README.md) moves closer when a wall blocks the view. In a tight space it switches temporarily to eye level. When the path clears, it eases back to the requested distance. The system’s reduced motion setting makes this return immediate. Drag to rotate.

In chase or first person, **double-click the scene** to capture your mouse. Move it to look around without holding a button. Press **Esc** to release the cursor and stay in the same camera view. A second press returns to the explorer. If your browser blocks mouse capture, drag the scene to look around.

Mining is always available on foot. Aim at a nearby brick or the ground. A green outline shows the piece or terrain cell you can mine, red marks known protection such as your spawn, and amber means the server is confirming a cut. Hold still with the mouse unlocked, or capture it to aim while holding. The ring fills once per cut. Moving to another brick or cell restarts progress. Release to stop. In multiplayer, each cut waits for the server to update the terrain. Explorer stays read-only for mining.

On a shoreline you can remove the small bricks individually. The exposed studs beneath them belong to an 8 × 8 foundation. After any thin surface plates, each cut removes a full brick. You can mine through water. In multiplayer, [water flows](../crates/frustum-world/README.md#flow-after-mining) into openings and down shafts, and you can swim in it. The server sends nearby changes to all players. Offline water stays in place.

Move with the joystick or keyboard. In both walking views, pushing sideways strafes and pulling back walks backward. Hold forward while turning to follow the new view. Sliding along a wall leaves the camera pointed where you aimed it.

On touchscreens you can drag with a second finger or tap Jump while holding the joystick. Tap the camera name to switch views.

| Control | Action |
| --- | --- |
| V or camera name | Cycle chase → first person → explorer |
| M or Walk / Explore | Switch directly between walking and the aerial view |
| H or **? → Stats** | Show or hide position and performance |
| X or **? → Overlays → X-ray** | Reveal triangles hidden behind opaque surfaces |
| T or **? → Overlays → Triangle mesh** | Outline visible triangles |
| F or **? → Overlays → Full wireframe** | Show all triangle edges through walls, including back faces |
| O or **? → Overlays → Overdraw heatmap** | Count layers of geometry per pixel |
| E or door button | Open or close the entire entrance |
| [ or ] | Operate one side of a double door as seen from the street |
| Shift + E, [ or ] | Pull the door toward you when opening. Otherwise it swings away from you. |
| WASD or arrows | Walk relative to the camera or pan in explore mode |
| Shift, Space, R | Sprint, jump and return to spawn while walking |
| Hold left mouse button or the touch pickaxe | Mine the brick or terrain cell under the crosshair in either walking view |
| Touch joystick and jump button | Walk, sprint at the rim or jump |
| Shift or down button in deep water | Dive |
| Space or up button in deep water | Swim up or climb a bank |
| Right drag or two fingers | Pan in explore mode |
| Left drag or one finger | Look around on foot or orbit in explore mode |
| Double-click the scene / Esc | Capture or release the mouse on foot |
| Scroll, pinch or + and − | Zoom |
| Click a plot | Center the camera |
| Click the minimap | Toggle the overhead map |
| Compass or target | Face north or return to the origin |
| Seed field or shuffle button | Enter a 32-bit unsigned seed or generate a new one |
| Question mark | Jump to signed plot coordinates or open a saved world |

Choose **? → Walk the riverside trail** or open [the trail directly](http://127.0.0.1:4173/web/world.html#walk). Walk north with **W**. The steps are one Full brick high. Keep moving and press **Space** at each of the two granite boulders. At the top, the flowers mark the far side of the chunk boundary. Going south from the start leads into the river. Press **R** to return to the trailhead.

In an offline world, choose **Walk** to start near the center of the view. Drag to turn the camera. **Explore** returns to the aerial view at your new location. The [Rust controller](../crates/frustum-physics/README.md) advances at 60 ticks per simulated second. The avatar uses poses generated from Frustum's type-42 shape. The feet stay level during contact, then lift for the next step. The figure shifts weight between feet, shortens its stride when backing up and leans forward at a sprint.

**? → Sound** controls footsteps and splashes for you and nearby players. They start after a key press or tap, follow foot contact and stop while airborne or swimming. The browser remembers this setting when local storage is available.

In multiplayer, the browser runs the same Rust controller immediately for your own character. It replays up to 24 unconfirmed ticks against the latest server position. The server decides where you can move and saves the checkpoint. Other players use delayed snapshots to smooth movement between updates.

Choose **? → Visit Riverbank village** to inspect [15 original plot edits](../content/world/riverbank.json) made through MCP.

Choose **? → Walk the grassland** or open [the grassland start](http://127.0.0.1:4173/web/world.html#grassland) for seed **29836** on version 1. You start at plot `[0,4]`. Turn left to see the nearest house. Its entrance faces east at about `[-17,28]` in studs. Walk past the open door and look to your left for the stairs.

<img src="../docs/grassland-house.png" alt="The view facing west from the clearing, with a two-storey house and trees beside a minifigure" width="720">

## Offline tours and surface effects

[Tour definitions](../content/world/tours.json) supply the offline help buttons and URL fragments. Each entry selects a seed and generator version or a saved world, plus a biome, position in studs and camera angles. Road tours also set `destination` to an `[x,z]` plot for the planner. The build skips tours whose biome is absent or whose save uses another pack. The radar and particle renderer read the active pack’s [surface settings](../crates/frustum-content/README.md#formations-and-surfaces). The health panel shows the current damage rate in HP per second.

Choose **? → Explore the cave** to walk down from the surface into a dry tunnel and a pool chamber. The same save works on a local multiplayer server. [Cave route and server setup](../docs/world-tours.md#walk-through-the-cave)

### Find terrain formations

In Explore, enter seed **201**, then choose **? → Jump to a plot**. These coordinates use generator version 2 with the bundled [generation settings](../content/world/generation.json).

| Biome | Formation | Plot |
| --- | --- | --- |
| Desert | Sandstone arch | `[64,-41]` |
| Desert | Canyon | `[-33,36]` |
| Desert | Mesa | `[-41,49]` |
| Desert | High and low dunes | `[-31,41]` and `[-24,52]` |
| Alpine | Cliff | `[-4,86]` |
| Alpine | Ridge | `[10,96]` |
| Alpine | 80-stud summit | `[-160,-50]` |
| Volcanic | Lava crater | `[-116,29]` |
| Forest | Ravine | `[21,-14]` |
| Forest | Terrace | `[-39,13]` |

### Cross the glacier

Choose **? → Cross the glacier** or open [the frozen lake on seed 2622](http://127.0.0.1:4173/web/world.html#glacier). Start on the ice at plot `[12,9]` and hold **W** to walk north into the [red timber refuge](../content/templates/glacier-refuge.json) at `[12,5]`. The darker blue on the radar marks solid ice. You can spawn and walk on it with normal traction.

On the default seed **201**, use **? → Jump to a plot** in Explore to visit the [ice arch](../content/templates/glacier-arch.json) at `[22,-99]`, the frozen channel at `[25,-91]` or the frozen basin at `[49,-96]`.

### Visit the volcano

Choose **? → Visit volcano** in the bundled offline game or open [the crater rim on seed 17427](http://127.0.0.1:4173/web/world.html#volcano). The river runs through the breach on your left. Orange areas on the map mark lava. Step back onto basalt to stop taking damage. At zero health you return to your dry spawn.

### Particle effects

Use **? → Cross the glacier** for snow or **? → Visit volcano** for steam, smoke and glowing sparks. Look for falling maple leaves in Forest, dust in Desert, bubbles in water and fireflies in Grassland at night. Customize them in the biome's [particle rules](../crates/frustum-content/README.md#particle-rules). Rebuild the offline bundle with `npm run world` or publish and reload the multiplayer pack through MCP.

The viewer caches emitters with the chunk and reuses their phase across window shifts. WebGPU and WebGL 2 draw up to 480 depth-tested sprites in one instanced draw. Reduced motion freezes their animation. Diagnostic overlays omit particles so the mesh stays readable.

## Swim the reef

Choose **? → Swim the reef** or open [the beach on seed 42](http://127.0.0.1:4173/web/world.html#swim). Hold **W** to move southwest from plot `[3,-8]`. Wade through the shallows until the readout says **Swimming**. Continue to plot `[0,-3]`. Press **V** for first person, hold **Shift** to dive and look down toward the coral at `[-1,-2]`. Hold **Space** to swim up faster or release both buttons to float. On a touchscreen, steer with the joystick and hold **↓** to dive or **↑** to rise.

To find the river waterfall on the same seed, switch to Explore and use **? → Jump to a plot** with `[19,-15]`. The spring is on the west bank. Deep channels carry swimmers downstream. Aim at a low bank to get out, or hold **Space** while moving toward a higher ledge. **R** returns to the dry spawn.

For a lake with a small island, jump to `[53,41]` from the reef tour. The shoreline, minimap and depth readout follow 2 × 2 stud height samples on the banks, even where one brick spans several samples. Dry patches support a player even where the surrounding plot is mostly water.

The [water shader](../crates/frustum-renderer/README.md#water) blends turquoise shallows into deeper blue water. When mining lets a lake, river or ocean spread across a bank, its waves continue over the newly flooded cells at sea level. Lower pools and underground streams keep their own surfaces. Walk mode adds reflections of nearby scenery and refraction over the reef. Explore uses sky reflections. Distant water uses a simpler opaque surface. The browser's reduced motion preference freezes the water animation.

## Sun, moon and clouds

A full day lasts 20 minutes. The sun rises in the east, reaches 63° above the horizon at noon and sets in the west. Clouds stay over the same ground while the shadows move with the sun and moon. In multiplayer, everyone shares the server clock. Offline tours start at noon. Reduced motion holds the offline sky at noon.

For a fixed offline time, put the hour before the tour name, as in `index.html?time=17.5#village` for 5:30 pm at Harbor Row. Hours from 0 up to 24 (exclusive) override the offline clock, including reduced motion.

Under **? → Shadows**, **Sun shadows** controls shadows cast by solid objects in sunlight and moonlight. **Cloud shadows** controls the shade that clouds cast on the world. The sky stays visible with either setting off. Both start enabled and the browser remembers your choices when local storage is available. If you need a faster view, try switching off **Sun shadows** first to skip the shadow map pass.

## Drawing overlays

Choose **? → Overlays** or use a shortcut. Tap the on-screen legend to return to the normal view. All overlays start off. They add rendering work, so turn them off before measuring normal performance. Objects culled before submission stay hidden.

- **X-ray** (X) shows triangles hidden behind opaque surfaces. Amber marks solids and cyan marks glass and water.
- **Triangle mesh** (T) draws mint edges over dark faces to show visible triangles. Combine it with X-ray to compare visible and hidden geometry.
- **Full wireframe** (F) replaces the other views. It draws every triangle edge without testing depth. Mint edges mark front faces and lilac edges mark back faces.
- **Overdraw heatmap** (O) also replaces the other views. It counts layers of camera geometry at each pixel before depth testing. It includes cached scenery and keeps normal face culling. The legend runs from blue for one layer to pink for 33 or more. A high count can include fragments the GPU rejects before shading.

Enable **Triangle counts** to inspect the last rendered frame in any view, even with the performance strip hidden. **Submitted** is the sum of **Camera** (including sky, background copies and labels), **Shadows** and **Diagnostics** (extra overlay draws). **Cached** counts scenery triangles reused from a previous frame. They are excluded from the submitted total. The counts stay visible when you dismiss the legend.

## Position and performance

The strip at the top left shows **X, Y, Z** rounded to whole studs. It follows the figure’s feet while walking and the camera’s focus on the terrain while exploring. The minimap still shows plot coordinates for the jump form. In multiplayer, the player badge shows how many people are online.

The strip identifies the active graphics backend and updates the following measurements about once a second.

- **FPS** counts frames the renderer successfully submitted. The sky requests up to 8 redraws per second. A still view with a fixed sky can show **0 FPS (idle)** because the viewer skips unnecessary draws. In chase mode, the figure’s idle animation can keep drawing at about 5 FPS. Animated water requests up to 24 redraws per second when idle.
- **Peak** is the longest gap between consecutive rendered frames. It includes deliberate pauses between redraws.
- **CPU** averages the time spent updating the game and submitting a rendered frame on the main thread. GPU completion is asynchronous.
- **tri/frame** shows the average number of triangles submitted per rendered frame over the last second. It includes camera, shadow and diagnostic draws. Idle callbacks and cached geometry are excluded. The strip shows zero when no frames were rendered. Multiplayer reports still track gameplay triangles per second separately from diagnostic draws.
- **Over 16.7 ms** counts frames and updates exceeding this time budget during the last measurement window. The count turns amber when a sample exceeds 33.3 ms. Browser timers can round a steady 60 Hz interval to 17 ms. Check the longer intervals first when investigating a visible hitch.

The readout counts physical bricks in the active window, including buried courses. Each flat land plot starts with as many 8 × 8 Full bricks as fit. The remaining zero to three Quad plates go on top. A flat water bed uses one Quad. On detailed shores, each layer uses rectangular bricks up to 8 × 8 studs. A piece can run under a step or across a plot boundary within a chunk. The minimap and the original water surfaces use the generated 2 × 2 height samples. The nearby scene also shows water from the server at the same resolution. Nearby exposed bricks use exact meshes. Flat terrain combines the pieces underneath into a single column and shades the joints at the original brick boundaries. Studs and bevels fade with distance. Each chunk sends repeated tree templates to the viewer once. Distant trees use a trunk and simplified foliage tiers. The renderer uses chunk-local coordinates to maintain precision far from the origin.

The minimap caches the terrain under the direction arrow. Turning only redraws the arrow over that background. Moving to a new plot, shifting the loaded window or editing nearby terrain refreshes the map. When the walking layout hides it, the compass and location readout still update.

Visible multiplayer tabs automatically share [performance diagnostics](../mcp/README.md#inspect-live-performance) with server admins every two seconds. **? → Diagnostics** describes the data shared. **H** only controls the local display. Previous sharing preferences no longer apply. Hidden tabs pause reporting, and the offline viewer sends nothing.

Reports include the client version, touch capability, display and renderer settings, camera mode, activity, scene counts and timings. Updated servers also receive the stage averages, both slow counts and up to three individual samples with the longest delays in each report. The server adds the player ID and position at receipt and keeps reports in memory for up to 30 seconds. To investigate a slowdown, give an admin your player number and move around the problem area for about ten seconds while they inspect the reports.

When the server advertises [GPU diagnostics](../mcp/README.md#gpu-diagnostics), WebGPU reports how often a full queue delayed rendering and the time from submission to the completion callback. That delay includes earlier GPU work and browser scheduling. Where the browser exposes a GPU clock, reports also include sampled frame durations and, on WebGPU, separate timings for shadow, water background and composition passes when present. WebGL 2 uses one elapsed-time query at a time and discards results if the GPU clock changed during measurement.

The client samples GPU timings roughly four times per second during active play and reports each result when it becomes available. It keeps drawing while the measurement is pending. A missing duration means there were no valid samples in that window. These measurements leave resolution and quality settings unchanged.

### Inspect a slow frame

Tap the chart on the performance strip or use **? → Stats → View frame report**. Choose **Show stage timings while playing** to pin the breakdown for the slowest frame in each one-second window. To check a particular route, clear the history, close the report, walk the route and reopen the report. Choose a frame from the list to inspect it. **Save JSON** downloads `frustum-frames.json`.

The [local recorder](diagnostics.mjs) starts after the first successful draw. It keeps totals, the latest 120 samples over 16.7 ms and the slowest such sample since clearing. The report opens on that slowest sample, then groups recent entries by duration. In the JSON download, `worstFrame` preserves the longest delay even after it leaves the newest-first `slowFrames` list. Each sample includes timings, camera mode, resolution, chunk counts and the [triangle breakdown](#drawing-overlays). The download includes the client version and omits positions and inputs.

Recording continues while the strip is hidden. It pauses in Help, in the report and in hidden tabs. Returning to the tab starts a fresh measurement window and preserves local history. Closing or reloading the tab discards that history. Clearing it leaves the current multiplayer reporting window intact.

**Interval** measures the time from the draw's animation callback to the next callback, even when that callback skips drawing. This keeps deliberate gaps between idle redraws out of the count. The larger of interval and main-thread CPU time determines the frame's duration, rounded to 0.1 ms. The two counts overlap. A frame over 33.3 ms also counts toward the 16.7 ms total. Updates taking over 16.7 ms without a draw appear as **Update** with CPU time only.

| Stage | Main-thread work |
| --- | --- |
| Motion & physics | Movement input, offline physics, multiplayer movement prediction or interpolation, and camera collision checks |
| Chunks | Prefetching along the walking route, local chunk selection, detail changes, synchronous generation and packing |
| Uploads | Shared mesh registration, local chunk buffer preparation, shoreline updates and window commits |
| Landscape | Distant page and horizon updates, including page uploads |
| Shadows | Encoding the sun or moon shadow pass. Cached frames take zero here. |
| Render | Remaining renderer work, including command submission |
| Other | Lighting, avatars, map and other frame updates |

Worker time for a newly staged chunk appears separately because it runs in parallel. GPU execution also runs asynchronously. A long interval with little CPU work can indicate a delay outside the measured stages. The report cannot identify the cause of that delay on its own.

## Renderer

Chase and first person use three levels of detail.

| Range | What you see |
| --- | --- |
| Local 5 × 5 chunks | Playable bricks, collisions, doors and nearby players. The brick and chunk counts describe this window. |
| Chunks within 384 studs of the camera | Merged terrain and building surfaces, simplified shaped bricks and grouped tree tiers. Multiplayer includes edits and building plans in this range. |
| [Landscape out to 4,096 studs](../crates/frustum-world/README.md#distant-landscape) | Stepped hills, snowy peaks, water, tree crowns and building silhouettes. Haze fades the distant terrain into the sky. Multiplayer uses the seed outside the received edits. |

The local window stays in place until the walker travels 16 studs past a 64-stud chunk boundary on either axis. Stepping across a corner and back can therefore leave all 25 chunks in place. A one-chunk shift along one axis keeps 20 chunks and brings in five. A diagonal shift keeps 16 and brings in nine.

The [walking client](preload.mjs) starts preparing the next strip 32 studs before the switch, using the direction the player actually travels. A [worker](chunk-worker.mjs) runs the Rust world generator in its own Wasm instance and [packs the geometry](chunks.mjs). Up to three chunks can be in flight or waiting for installation. The viewer stages at most one new chunk per frame and prepares shoreline changes separately. It checks a 4 ms budget between operations. An individual upload can take longer. Local preparation takes priority over distant page uploads.

The player can keep moving while the previous window remains visible. If the new window is still incomplete after one second or another 16 studs, the viewer finishes the missing work synchronously. It also loads synchronously on startup, after teleports and when workers are unavailable. A single ring of nearby chunks stays available for quick reversals. Edits discard predictions and refresh affected active chunks and nearby river banks.

A [background worker](landscape.mjs) builds the landscape first, then streams groups of 4 × 4 chunks starting with the closest. The landscape fills in while these groups load. Distant scenery adds no collisions, selectable objects or shadow casters. Fog stays close until the landscape is ready or if the browser blocks workers. Explorer and map views keep their existing ranges.

The worker [removes hidden faces](../crates/frustum-world/README.md#brick-pages) between touching boxes inside a chunk and combines matching surfaces into larger rectangles. The renderer expands each rectangle into two triangles. This preserves openings and colors while reducing geometry for buildings and terrain. Editing a door or structure refreshes the affected pages.

Mining updates the plot containing the removed brick. A terrain cut also updates the four plots sharing its sides. The walking client reuses packed records for unchanged plots and uploads the affected chunk. The client caches generated shoreline layouts across mining snapshots. It patches plots touched by a removed course, possible owners of the supporting bricks and adjacent terrain walls. Intact shoreline bricks keep their original owners. Retained neighbours skip unchanged water uploads. When only water changes and the existing buffer has room, the renderer writes only the water portion.

The 5 × 5 walking window hides the corresponding distant geometry. The client batches mining edits there until the affected chunks leave the window. For a visible distant edit the worker rebuilds one 64 × 64 stud chunk at a time in its original page coordinates. Each old buffer remains visible until its replacement is ready. A replacement takes over the original chunk’s draw ranges and keeps the surrounding page intact.

To inspect the horizon, open [the riverside trail](http://127.0.0.1:4173/web/world.html#walk), jump to plot **[-7, -6]**, enter Walk and press **V** for first person.

The browser selects a [brick mesh level](../rust/README.md#levels-of-detail) for each plot using horizontal distance from the plot centre to the camera in Walk mode or to the focus point in Explorer. The viewer checks after two studs of movement. A four-stud margin on either side of each threshold keeps small reversals from repeatedly switching detail. Walking and close explorer views use full detail within 84 studs. Medium detail extends to 135 studs when walking, 205 when exploring and 145 at map scale. Beyond that, low detail keeps the shape of roofs, arches, round parts and placed figures. Plain bricks and tiles can share a scaled box. Terrain bricks and groups of distant trees use the separate optimizations described above.

The viewer and walking worker write each instance directly into a growable `Float32Array`. Each row contains 11 values for the mesh, position, dimensions, color and material. The worker trims spare capacity before transferring the buffer.

[World generation](../crates/frustum-world/README.md#stud-coverage) checks each stud on a feature, ground plate or detailed shore brick. An opaque piece hides only the studs that meet its solid underside. A brick under two columns can still show the studs between them. The viewer and walking worker reuse coverage for repeated templates, including trees. Editing a building gives its replacement parts a fresh coverage check.

The viewer caches each mesh by design, detail level and hidden stud pattern. Walking also keeps the alternative instances on the GPU. Switching detail sends one byte per plot to Rust to select which ranges to draw. Explorer and map views cover larger areas and only upload the selected level. When a building brick spans plots, its northwest plot selects the detail level for the whole brick. Rust groups instances by location and checks their full bounds against the camera view. The [WGSL shaders](../crates/frustum-renderer/src/world.wgsl) draw the sky, fog, brick relief, shadows and player labels. Animated players share one mesh and a texture containing the animation poses. The vertex shader blends the poses for each player.

While walking, the [shadow map](../crates/frustum-renderer/README.md#daylight-and-shadows) uses the solid shapes of bricks and terrain. Changing stud detail reuses the map. Moving sunlight, local edits, window changes and walking beyond the map’s central area refresh it.

The [renderer](../crates/frustum-renderer/README.md#brick-edges-and-finishes) reads all six material settings from the brick ID. Roughness and refractive index control highlights and reflection. Metal reflects the color of its paint. Emissive parts stay bright at night. Opacity and transmission work on every shape, including slopes and arches. A transparent piece leaves the studs below visible. These settings affect rendering only, so even fully invisible bricks keep their collision bounds.

Placed minifigures use the shirt color, hairstyle, hair shade and standing or seated posture encoded in the ID. The head, hands, trousers and other details keep their own colors.

JavaScript handles browser events, the HUD, WebSocket messages and the handoff between the generator and renderer. The viewer decodes bundled Wasm and content packs with `Uint8Array.fromBase64` when available and falls back to copying bytes from `atob` on older browsers. The build runs [frustum-bindgen](../crates/frustum-bindgen) using Cargo.lock, so no global wasm-bindgen installation is needed. Brick Studio uses Three.js separately.

## Customize the world

Edit [harbor.json](../content/world/harbor.json) to move or rotate a building, choose another palette, change a door state or reroute paving. Each entry under `buildings` stores a [plan](../crates/frustum-architecture/README.md) and a northwest plot. See [multi-plot construction](../crates/frustum-world/README.md#multi-plot-construction) for the placement rules. Open the edited file through the question mark menu or rebuild to update the bundled village. The old Riverbank example keeps its original miniature scenery.

The [default game library](../content/) contains 52 templates and seven biomes. The five tall woodland trees each use 50–69 bricks and stand 20–23 studs tall. Each trunk layer is a single 2 × 2 Full brick. Oak and pine trunks have six layers. Maple, fir and snow fir have five. Edit the [forest weights](../content/biomes/forest.json) or [grassland building weights](../content/biomes/grassland.json) directly. Run `node tools/content/grow-trees.mjs` to regenerate the tall tree templates from the [woodland generator](../tools/content/grow-trees.mjs). Build again after changes. To use your own copy, run `npm run world -- /path/to/your/library`. The [biome settings](../crates/frustum-content/README.md#world-biome-settings) control the terrain, vegetation, scenery, buildings and radar colors. Multiplayer servers can [load new biomes over MCP](../mcp/README.md#change-biomes-in-the-live-world) without rebuilding the client.

To use MCP edits in the browser, launch the server with `--content-dir` pointing to the same library used to build the page. Call `create_world`, `edit_terrain` or `place_structure`, then `inspect_chunk` with `includeChanges` set to true. Save its `changes` object as JSON. In the explorer, choose **? → Open saved world** and select that file. The viewer also accepts the full structured result of `inspect_chunk`. This is a snapshot. Later edits require another import.

## Verify the build

```sh
cargo test --locked -p frustum-renderer -p frustum-architecture -p frustum-camera -p frustum-physics -p frustum-world
cargo build --locked --manifest-path mcp/Cargo.toml
npm run world
node tools/verification/verify.mjs
```

The Wasm checks cover the joystick dead zone, buffered jumps, camera rotation, zoom and sliding along a wall. The parity check compares native MCP and WebAssembly terrain, feature choices and brick counts across signed chunks. It switches between generator versions for the same seed, checks the distant terrain and restores an edited world. It validates each edited chunk on the [trail](../content/world/trail.json) and compares player states after jumps, chunk crossings, a dive and a return to the surface. The same check validates Harbor Row, compares generated chunks and replays the street-to-window route with the front door both open and closed. It also checks each of the nine approaches from the street and both tower staircases.

Run `node tools/benchmarks/benchmark-brick-pages.mjs` after the default build to compare ordinary and merged pages for three seeds. The benchmark reports generation time, transfer size and triangle counts. The `inRange` column excludes the local 5 × 5 chunks and the preload margin. It counts every camera direction before view culling. Use the in-game HUD to measure frame rates on a particular device.

Run `python3 tools/benchmarks/benchmark-mining.py` with Playwright and Chromium after the default build to measure mining uploads. The benchmark replays identical sets of 120 tree removals and 120 terrain cuts in a stationary 5 × 5 walking window. It groups edits at the server’s 20 Hz snapshot cadence and reports bytes per simulated second. Use `--shore` for single shoreline edits, chunk boundaries and batches of six or twenty removals. Each case measures 100 updates per repeat after warmup and excludes drawing and network time. The default uses SwiftShader. Pass `--hardware` to request the system WebGPU adapter and check the reported architecture.

The rate sweep times snapshot loading and local scene updates. It excludes drawing, network traffic, distant workers and GPU completion. `p95WriteMs` measures CPU time inside WebGPU write calls. `singleSpanPercent` estimates the share of bytes still needed if each buffer received one contiguous write from its first changed instance to its last. `changedRowsPercent` counts only differing instances at matching offsets. Both estimates include new buffers in full. The separate `draws` probes measure vertex uploads on the next rendered frame after a single edit.

To check both graphics backends in Chromium, install Python Playwright and Pillow in a virtual environment, then run the browser checks. Pass `--chromium /path/to/chromium` to select an executable. The checks use software rendering and save screenshots in `target/renderer-check`.

The boundary check compares worker geometry with the synchronous path and checks that a diagonal crossing and reversal use prepared chunks. It also compares the grass at a fixed camera position before and after shifting the window across Z = 64 on both backends. Both renderer checks verify that double-click captures the mouse, movement turns the camera and Esc releases the cursor. The WebGPU check uses a desktop viewport. The WebGL 2 check emulates a touchscreen and verifies that spreading two fingers across the game buttons leaves the page at 1× zoom. The offline check also places four identical bricks flush together and verifies that the two joints are visible and each face is smooth across its triangle diagonal. It checks all six face directions against unmerged boxes, compares terrain and water colors, and verifies that evicting a page reveals the landscape. It compares sun highlights on smooth and rough tiles and checks how three refractive indices affect reflections at two viewing angles. It also checks the day and night sky, cloud alignment across chunk boundaries, moving shade and independent shadow controls.

```sh
python3 tools/verification/verify-boundary.py
python3 tools/verification/verify-renderer.py
# Optionally check a local multiplayer server with a fresh database.
python3 tools/verification/verify-renderer.py --url http://127.0.0.1:8080
```
