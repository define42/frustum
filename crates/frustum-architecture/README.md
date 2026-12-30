# Frustum architecture

Generate a walkable house, shop or tower from a small plan. The same plan produces the same coloured brick IDs and local coordinates.

```rust
use frustum_architecture::{generate, Kind, Palette, Plan};

let plan = Plan {
    kind: Kind::Shop,
    direction: 1,
    palette: Palette::Coastal,
    ..Plan::default()
};
let shop = generate(&plan).unwrap();
assert_eq!(shop.size, [16, 24]);
assert_eq!(shop.door, [1, 12]);
```

The equivalent JSON is `{"kind":"shop","direction":1,"palette":"coastal"}`. Only `kind` is required. The entrance faces +Z by default. Directions 1, 2 and 3 face −X, −Z and +X. Use `"open":false` to close both door leaves. Choose `classic` (default), `coastal` or `orchard` for the trim and roof colours.

| Kind | Footprint at direction 0 | Front door | Destination |
| --- | --- | --- | --- |
| house | 24 × 24 | [12, 23] | Upstairs window overlooking the north side |
| shop | 24 × 16 | [12, 15] | Roof terrace overlooking the striped awning |
| tower | 16 × 16 | [8, 15] | Upper landing and a second flight to the battlements |

Place the northwest corner at a plot boundary on level terrain. Each placement uses studs for X and Z and Quad layers for Y. The foundation starts at layer zero. Each 8 × 8 plot has its own Full foundation brick and holds every brick above it, including after rotation. All parts are nonmetallic. The opaque bricks use roughness code 11. Clear blue window bricks use transmission code 7 and roughness code 5. The timber posts, sill and deck frame each pane. Flower boxes and shop counters replace the bottom row of glass on the ground-floor front wall.

Before rotation, the generator joins matching bricks that fill a rectangle within one plot and course. The door leaves stay separate from each other and the jambs in both positions.

In houses and shops, each corner post uses one 1 × 2 brick per course where two 1 × 1 bricks meet. Posts between windows use one 2 × 2 brick per course. Each sits entirely on one side of the plot boundary and extends one stud outside the sill, leaving the room clear.

For a direction-zero house, start at local X = 12 and Z = 27. Walk north through the six-stud entrance and keep walking to the upper window. The lower floor is at layer 4 and the landing at layer 28. Each of the five Full support courses has a pair of Quad bricks along its leading edge. A final pair fits between the newel posts. Eleven one-stud treads and the landing each rise two Quad layers. The shorter shop and tower flights use five Full treads. In the tower, go west from this landing to X = 4, then south up the return flight to layer 52.

`Plan::flights()` gives the rotated stair footprints in the same coordinates as the building parts. Frustum World uses these bounds to support continuous movement on the stairs. The individual treads remain in the model for rendering and camera collision.

Run `cargo test --locked -p frustum-architecture` to check plot boundaries, seating, clearances and walking routes with the Frustum player.
