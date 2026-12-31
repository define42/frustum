# Frustum example worlds

See the [browser client](../../client/README.md) for build instructions, controls and multiplayer setup. In the offline explorer, open the **?** menu to choose a world.

[generation.json](generation.json) sets the [world scales](../../crates/frustum-world/README.md#world-scale) for new games. Rebuild the viewer, server and MCP after changing these defaults. The authored examples below keep their original terrain.

| Example | What to try |
| --- | --- |
| [Harbor Row](harbor.json) | Walk past the open door, take the stairs on the left and turn right on the landing for a view across the harbor. |
| [Riverside trail](trail.json) | Jump over two granite boulders and cross a chunk boundary. |
| [Swim the reef](../../client/README.md#swim-the-reef) | Wade into the sea on seed 42 and dive to the coral. |
| [Cross the glacier](../../client/README.md#cross-the-glacier) | Walk across the frozen lake on seed 2622 to a timber refuge. |
| [Riverbank village](riverbank.json) | Inspect 15 plots edited through MCP. |

The [content library](content) stores [Brick IDs](../../docs/brick-id.md) directly in template parts and biome ground fields. Nested templates refer to each other by name. See [Customize the world](../../client/README.md#customize-the-world) to edit the library or regenerate trees with [grow-trees.mjs](grow-trees.mjs).

This directory also contains the [client verification scripts](../../client/README.md#verify-the-build), [terrain benchmark](benchmark-brick-pages.mjs) and [multiplayer benchmark](benchmark-live-render.py).
