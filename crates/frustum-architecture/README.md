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

The equivalent JSON is `{"kind":"shop","direction":1,"palette":"coastal"}`. Only `kind` is required. The entrance faces +Z by default. Directions 1, 2 and 3 face −X, −Z and +X. Choose `classic` (default), `coastal` or `orchard` for the palette. On houses the palette also selects the roof, exterior details and interior colours.

| Kind | Footprint at direction 0 | Front door | Destination |
| --- | --- | --- | --- |
| house | 24 × 24 | [12, 23] | Upstairs window overlooking the north side |
| shop | 24 × 16 | [12, 15] | Roof terrace overlooking the striped awning |
| tower | 16 × 16 | [8, 15] | Upper landing and a second flight to the battlements |

## House styles

| Palette | Exterior | Roof |
| --- | --- | --- |
| `classic` | Red brick and a deep green door under a glazed stone arch | Slate gable facing the street, with an arched attic window |
| `coastal` | White render with blue shutters and a blue canopy | Four hips meet at a central peak |
| `orchard` | Warm plaster, timber posts and a sage door under a tiled canopy | Terracotta ridge parallel to the street, with a projecting dormer |

The game, saved building plans and MCP world tools use the same generator. The distant landscape uses `Plan::house_roof()` and `Plan::colors()` to match the silhouette and paint. Rotating a plan turns the dormer, eaves, doors and stairs together.

Window sills have smooth Quad tiles. The overhead lintels support the ceiling or the tiled floor above. The rear centre window has a higher crossbar for an unobstructed view from the landing. The roof slopes overlap on their studded edges. Inverted slopes and corner pieces form the underside of the eaves.

The [Brick ID](../../docs/brick-id.md#material-properties) stores the colour and finish of each part. House masonry uses roughness code 14, roofing and stone sills 13, oak floors and window frames 10, and painted doors 9. Blue-grey glazing uses transmission 7, roughness 5 and opacity 7. These materials are nonmetallic.

## Living spaces

The front door opens into a hall. To the left, the four-stud staircase runs alongside the wall. Its bookcase supports the landing. The sitting room to the right has an upholstered sofa, inlaid rug, low table and reading lamp. Behind it are two breakfast chairs and a kitchen with a sink, cooktop, oven and fridge.

Upstairs, a guard runs around the stair opening. The bedroom has a wardrobe, double bed, pillows, a striped quilt and a light on each bedside table. The washroom has a three-stud aisle between the shower, toilet and vanity. Solid lower window panels give privacy and high panes let in daylight.

Furniture uses regular brick placements. Fabric uses roughness 15, the taps and fridge use metallic finishes, and the lampshades have emission 1. The furniture has collision and stays fixed. Only the entrance doors move.

## Doors

A house has one centred four-stud door by default, hinged on the left as seen from outside. Two bronze lanterns flank the frame. Shops and towers default to double doors. Omit `doorLayout` or set it to `"auto"` for these defaults. Houses and shops also accept `"left"`, `"right"` and `"double"`. A tower needs a pair because its centre falls on a plot boundary.

Doors open inward by default. Set `"open":false` to close the entrance or `"outward":true` to reverse the swing.

`doorDesign` selects Classic (0, default), Panelled (1), French (2), Porthole (3) or Cottage (4). `handleColor` selects a [handle colour](../../docs/brick-id.md#door-handle-colors) on both sides of each leaf, from 0 (brass, the default) through 31. Each leaf has a separate smooth 4 × 1 Quad threshold. A single house door also has a smooth outer step. Set `"doorTiles":false` to omit the threshold and step. On a double entrance, `rightDoor` can set all five options independently. This shop has an open French leaf with silver handles on the left and a closed Cottage leaf with copper handles on the right.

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

Pass the absolute northwest plot to `generate_at(&plan, [plot_x, plot_z])` on level terrain. `generate(&plan)` uses plot `[0, 0]`. Both return local placements in studs for X and Z and Quad layers for Y. A continuous Full foundation starts at layer zero. Full oak-coloured tiles and inlaid rug tiles sit flush with the studded furniture bases. The bedroom walkway and bathroom use Quad tiles over three supporting plates at the same height as the landing.

After rotation, matching bricks in one course can join across plots into rectangles up to 8 × 8 studs. A mounting footprint stays inside one 64 × 64 stud chunk. The plot containing the minimum X and Z owns a spanning brick. A house stair support can be a single 4 × 8 brick across a plot boundary. At a chunk boundary that support stays split. The steps and walking surface have the same dimensions at either site.

The generator first joins complete bricks. It then moves joints in matching opaque courses when that reduces the piece count without changing the covered cells. For example, a single piece can span a plot boundary beside an attic window. Changing a door’s swing keeps the mounting positions and placement keys stable.

The leaves and their individual tiles stay separate. A single deep window seat above the house entrance joins the bedroom floor to the lintel. Open leaves can swing outside the plot. Each outer hinge meets the adjacent wall. Above a double entrance in a house or shop, the 8 × 2 lintel attaches at both ends to the adjoining floor beams.

Shop and tower walls retain their upright posts and clear window panels. A shop counter replaces the lowest row of glass on either side of the entrance.

For a direction-zero house, start at local X = 12 and Z = 27. Walk north through the entrance to Z = 17. Turn left to X = 4, climb north to Z = 3 and turn right to X = 12 for the view from the middle window. The lower floor is at layer 4 and the landing at layer 28. Each of the five Full support courses has a pair of Quad bricks along its leading edge. A final pair sits beside the landing. The opening extends two studs past the lowest tread for headroom. Eleven one-stud treads and the landing each rise two Quad layers. The shorter shop and tower flights use five Full treads. In the tower, go west from this landing to X = 4, then south up the return flight to layer 52.

`Plan::flights()` gives the rotated stair footprints in the same coordinates as the building parts. Frustum World uses these bounds to support continuous movement on the stairs. The individual treads remain in the model for rendering and camera collision.

Run `cargo test --locked -p frustum-architecture` to check chunk boundaries, seating, clearances and walking routes with the Frustum player.
