# Frustum architecture

Generate a walkable house, shop or tower from a small plan. The same plan and site produce the same coloured brick IDs and local coordinates.

```rust
use frustum_architecture::{generate, generate_at, Kind, Palette, Plan};

let plan = Plan {
    kind: Kind::Shop,
    direction: 1,
    palette: Palette::Coastal,
    ..Plan::default()
};
let shop = generate(&plan).unwrap();
assert_eq!(shop.size, [16, 24]);
assert_eq!(shop.door, [1, 12]);
assert_eq!(shop, generate_at(&plan, [0, 0]).unwrap());
```

The equivalent JSON is `{"kind":"shop","direction":1,"palette":"coastal"}`. Only `kind` is required. The entrance faces +Z by default. Directions 1, 2 and 3 face −X, −Z and +X. Choose `classic` (default), `coastal` or `orchard` for the colours of the trim, roof and door.

| Kind | Footprint at direction 0 | Front door | Destination |
| --- | --- | --- | --- |
| house | 24 × 24 | [12, 23] | Upstairs window overlooking the north side |
| shop | 24 × 16 | [12, 15] | Roof terrace overlooking the striped awning |
| tower | 16 × 16 | [8, 15] | Upper landing and a second flight to the battlements |

## Doors

The default entrance has two four-stud leaves that open inward. Set `"open":false` to close them or `"outward":true` to reverse the swing. Houses and shops also accept `"doorLayout":"left"` or `"doorLayout":"right"` for a centred single leaf with the hinge on that side as seen from outside. A tower needs `"doorLayout":"double"` because its centre falls on a plot boundary.

`doorDesign` selects Classic (0, default), Panelled (1), French (2), Porthole (3) or Cottage (4). `handleColor` selects a [handle colour](../../docs/brick-id.md#door-handle-colors) on both sides of each leaf, from 0 (brass, the default) through 31. Each leaf has a separate smooth 4 × 1 Quad threshold. Set `"doorTiles":false` to omit the tiles. On a double entrance, `rightDoor` can set all five options independently. This shop has an open French leaf with silver handles on the left and a closed Cottage leaf with copper handles on the right.

```json
{
  "kind": "shop",
  "doorDesign": 2,
  "handleColor": 1,
  "rightDoor": {"design": 4, "handleColor": 6, "open": false, "outward": true, "tile": false}
}
```

Each shape 11 placement keeps its closed mounting corner and ID. Use `Placement::posed()` for the current rendering ID and horizontal offset, and `Placement::door_bounds()` for collision. The opening runs from layer 4 to layer 24. The leaf clears the bottom Quad whether the threshold is present or absent.

## Assembly and stairs

Pass the absolute northwest plot to `generate_at(&plan, [plot_x, plot_z])` on level terrain. `generate(&plan)` uses plot `[0, 0]`. Both return local placements in studs for X and Z and Quad layers for Y. Each 8 × 8 plot has its own Full foundation brick starting at layer zero.

After rotation, matching bricks in one course can join across plots into rectangles up to 8 × 8 studs. A mounting footprint stays inside one 64 × 64 stud chunk. The plot containing the minimum X and Z owns a spanning brick. A house stair support can be a single 4 × 8 brick across a plot boundary. At a chunk boundary that support stays split. The steps and walking surface have the same dimensions at either site.

The generator first joins complete bricks. It then moves joints in matching opaque courses when that reduces the piece count without changing the covered cells. For example, the house roof fill follows the edges of the timber gable. Beside a single door, the corner can join the side wall so a single eight-stud brick reaches the door. Changing a door’s swing keeps the mounting positions and placement keys stable.

The leaves and their individual tiles stay separate. Open leaves can swing outside the plot. Each outer hinge meets the adjacent wall. Above a double entrance in a house or shop, the 8 × 2 lintel attaches at both ends to the adjoining floor beams.

All parts are nonmetallic. The opaque bricks use roughness code 11. Clear blue window bricks use transmission code 7 and roughness code 5. Glass panes keep their original surfaces across plot boundaries. The timber posts, sill and deck frame each pane. Flower boxes and shop counters replace the bottom row of glass on the ground-floor front wall.

In houses and shops, each corner post uses one 1 × 2 brick per course where two 1 × 1 bricks meet. Posts between windows use one 2 × 2 brick per course. Each sits entirely on one side of the plot boundary and extends one stud outside the sill, leaving the room clear.

For a direction-zero house, start at local X = 12 and Z = 27. Walk north through the eight-stud entrance and keep walking to the upper window. The lower floor is at layer 4 and the landing at layer 28. Each of the five Full support courses has a pair of Quad bricks along its leading edge. A final pair sits just beyond the newel posts. The flight starts four studs inside the doorway to clear the swinging leaves. Eleven one-stud treads and the landing each rise two Quad layers. The shorter shop and tower flights use five Full treads. In the tower, go west from this landing to X = 4, then south up the return flight to layer 52.

`Plan::flights()` gives the rotated stair footprints in the same coordinates as the building parts. Frustum World uses these bounds to support continuous movement on the stairs. The individual treads remain in the model for rendering and camera collision.

Run `cargo test --locked -p frustum-architecture` to check chunk boundaries, seating, clearances and walking routes with the Frustum player.
