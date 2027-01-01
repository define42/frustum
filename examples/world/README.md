# Frustum example worlds

See the [browser client](../../client/README.md) for build instructions, controls and multiplayer setup. In the offline explorer, open the **?** menu to choose a world.

[generation.json](generation.json) sets the [world scales](../../crates/frustum-world/README.md#world-scale) for new games. Rebuild the viewer, server and MCP after changing these defaults. The authored examples below keep their original terrain.

| Example | What to try |
| --- | --- |
| [Harbor Row](harbor.json) | Walk past the open door, take the stairs on the left and turn right on the landing for a view across the harbor. |
| [Riverside trail](trail.json) | Jump over two granite boulders and cross a chunk boundary. |
| [Playable cave](cave.json) | Walk down a stepped entrance, cross X = 0 underground and swim in a side chamber. |
| [Karst pack](karst) | Generate dry caves in Karst and below-sea-level basins in Salt Pan from the world seed. |
| [Swim the reef](../../client/README.md#swim-the-reef) | Wade into the sea on seed 42 and dive to the coral. |
| [Cross the glacier](../../client/README.md#cross-the-glacier) | Walk across the frozen lake on seed 2622 to a timber refuge. |
| [Riverbank village](riverbank.json) | Inspect 15 plots edited through MCP. |

The [content library](content) stores [Brick IDs](../../docs/brick-id.md) directly in template parts and biome ground fields. Nested templates refer to each other by name. See [Customize the world](../../client/README.md#customize-the-world) to edit the library or regenerate trees with [grow-trees.mjs](grow-trees.mjs).

## Generate caves and dry basins

Build the [Karst pack](karst) with `npm run world -- examples/world/karst`. Open the viewer and choose **? → Walk into a seeded cave**. On seed 201, the tour starts on the surface one plot west of the generated landing at plot `[-36,-7]`. Walk east down the steps. A dry salt-pan basin starts below sea level near plot `[10,24]`. Run `npm run world` to restore the bundled viewer.

## Walk through the cave

Choose **? → Explore the cave** in the offline viewer, or add `#cave` to its URL. The tour starts at X = −44, Z = 36 facing the entrance. Walk east down the steps and through the dry tunnel. Around X = 13, turn right toward increasing Z. The side chamber has a dry ledge, a shallow entry along its west side and a deeper pool on the east. Take the same route back to the surface.

To share the cave on a local multiplayer server, start it with the same save. The spawn is on the surface. Turn east to find the entrance.

```sh
cargo run --locked -p frustum-server -- --world examples/world/cave.json --spawn -44 36 --db :memory:
```

This directory also contains the [client verification scripts](../../client/README.md#verify-the-build), [terrain benchmark](benchmark-brick-pages.mjs) and [multiplayer benchmark](benchmark-live-render.py).
