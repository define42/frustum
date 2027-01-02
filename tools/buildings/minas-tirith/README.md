# Walkable Minas Tirith

[![Frustum model of Minas Tirith with seven terraces, the White Tower and the stone prow](../../../docs/minas-tirith.png)](../../../docs/minas-tirith.png)

Build a 404-stud-wide city through Frustum's MCP server. Its 85,427 pieces include one standing minifigure. The seven wall walks form closed loops. Six stairs connect them, a seventh leads up from the Great Gate, and five tunnels run beneath the prow. Each of the 136 homes has a route from the nearest wall walk through a six-stud entrance.

## Build and explore

From the repository root, use stable Rust and Python 3.12 with the [MCP Python SDK](https://github.com/modelcontextprotocol/python-sdk). These commands use a virtual environment on Linux or macOS.

```sh
cargo build --release --locked --manifest-path mcp/Cargo.toml
python3 -m venv target/city-env
target/city-env/bin/python -m pip install mcp==1.29.0
target/city-env/bin/python tools/buildings/minas-tirith/build.py mcp/target/release/frustum-mcp target/whitecity --verify
```

Choose a new output directory on each run. The two generated pages work offline in a browser with WebGL 2 and gzip decompression. Keep them together so the City walk link works.

- **`target/whitecity/replay.html`** shows the 21 construction stages. Drag to orbit, scroll to zoom, or choose Crown to inspect the citadel.
- **`target/whitecity/walk.html`** follows the figure. Hold the left or right arrow key to walk. Choose a level and then a house to visit its interior. Use Cutaway to see inside, Back to wall to return, or Map to pick another location.

The viewers simplify distant geometry. The output folder also contains the full instanced mesh in `city.glb`, the editable Frustum blueprint in `city.json`, the stage counts in `stages.json` and the path coordinates in `routes.json`. The HTML files in the source directory are templates. The build embeds the geometry and route data in the output pages.

## Multiplayer blueprint

The same build writes `minas-tirith.json.gz`, a compressed Frustum v1 JSON model with the demonstration minifigure removed. It retains all 85,426 building parts and their instance IDs. To update the [Alpine building](../../../crates/frustum-world/README.md#minas-tirith-in-alpine), run the verified build above and copy `target/whitecity/minas-tirith.json.gz` into [`content/templates/`](../../../content/templates/). The adjacent [template definition](../../../content/templates/minas-tirith.json) provides the entrance and grading rules. Recompile the content pack and rebuild the browser bundle. A normal game build reads the checked-in blueprint and requires no Python or MCP session.

## How the paths work

[The terrace plan](plan.py) determines the wall footprints. [The wall generator](rings.py) traces each loop and connects the stair landings. [The housing layout](quarters.py) reserves the walking space before placing [houses](houses.py). The resulting graph has 8,182 distinct positions. X and Z count studs from the minimum corner of the figure's foot grid. Y counts Quad layers.

The build checks assembly connectivity and collisions. With `--verify`, it also runs [a walk](verify.py) from the Great Gate and back along every edge in both directions. The MCP server checks two seated feet at each stop and tests clearance with a two-Quad lift above the higher tread, keeping the figure's facing fixed during each lift. Separate tests check the directions of travel at each position. The server reports are saved in `checks.json`. These grid checks do not simulate continuous turns or the structural strength of the assembly.
