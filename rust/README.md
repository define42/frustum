# Frustum for Rust

Generate a triangle mesh for any of the thirteen Frustum shapes in pure Rust.
No renderer, JavaScript runtime or external crates are required.

```rust
use frustum_brick::{Brick, Height, Shape};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let brick = Brick::new(2, 4);
    let preview = brick.mesh()?;
    assert_eq!(preview.triangle_count(), 220);
    assert_eq!(brick.print_mesh()?.triangle_count(), 268);

    let slope = Brick {
        shape: Shape::Slope,
        height: Height::Quad,
        direction: 1,
        ..Brick::new(4, 3)
    };
    let mut stl = Vec::new();
    slope.write_stl(&mut stl)?;
    assert_eq!(stl.len(), 84 + 50 * 272);
    Ok(())
}
```

## Levels of detail

Use `Brick::mesh_lod` to generate a display mesh from the same brick at any
distance. The caller chooses the level. Cache each design by level as well
as by its geometry settings. No changes to the brick ID are required.

```rust
use frustum_brick::{Brick, Lod, Shape};

let arch = Brick { shape: Shape::ArchBrick, ..Brick::new(4, 1) };
let levels = [Lod::Full, Lod::Medium, Lod::Low];
let triangles = levels.map(|lod| arch.mesh_lod(lod).unwrap().triangle_count());
assert_eq!(triangles, [228, 48, 32]);
```

| Shape | Full (0) | Medium (1) | Low (2) |
| --- | --- | --- | --- |
| Brick and tile | Standard display mesh | 12 triangles | 12 triangles |
| Slopes, corners and ridge tile | Standard display mesh | Original planes and edges | Same as Medium |
| Round brick | Detailed rim | 16 sides | 8 sides |
| Arch brick | 32 tunnel segments | 8 segments | 4 segments |
| Door | Trim, panels, handles and openings | Handles and openings | Openings only |
| Minifigure | Detailed figure | Eight-sided body sections | Four-sided body sections |

`Lod::Full` is identical to `mesh()`. The two reduced levels omit studs,
pockets and clearance recesses. They keep the body height, including the
toe height of slopes, and apply the same direction. Figures keep their
joint angles and part colours. The original part is validated at every
level. Use the full design for connections and `print_mesh()` for printing.

For a full-detail view of stacked parts, `Brick::mesh_with_hidden_studs` can
omit individual studs covered by the part above. Supply one `u32` per row
from the rotated minimum corner. Bit X in row Z identifies the cell returned
by `Brick::rotate_cell`. Missing rows hide nothing. The deck stays closed
and the original pockets and curved profiles remain intact.

```rust
use frustum_brick::Brick;

let brick = Brick { direction: 1, ..Brick::new(2, 4) };
let display = brick.mesh_with_hidden_studs(&[0b1001]).unwrap();
assert_eq!(display.stud_count, 6); // Both ends of the first four-stud row are covered.
assert_eq!(display.pocket_count, 8);
assert_eq!(brick.print_mesh().unwrap().stud_count, 8);
```

## Procedural architecture

`frustum_brick::architecture` generates `wall`, `stairs`, `arch`, `tower` and
`dome` assemblies. Each function returns a deterministic `Vec<Piece>` on
success. A piece has a regular `Brick`, its minimum corner `at` and an
`accent` flag for optionally applying a trim colour. X and Z count studs.
Y counts Quad layers, with four layers per Full brick.

```rust
use frustum_brick::architecture::{arch, dome, Profile, Smoothness};

let archway = arch(8, 20, 2, 4).unwrap();
let entrance: Vec<_> = archway.iter()
    .map(|&piece| piece.turned(1).translated([10, 0, -8]))
    .collect();
assert_eq!(entrance[0].at, [8, 0, -8]);

let roof = dome(12, 56, Profile::Onion, Smoothness::High, true).unwrap();
let placed = roof[0].translated([0, 74, 0]);
assert_eq!(placed.at[1], 74);
assert!(placed.brick.mesh().is_ok());
```

Walls, stairs and arches start at the origin and extend along positive X
and Z. Stairs ascend toward negative Z. Towers and domes start at Y = 0
and centre on the vertical axis. `turned(n)` rotates the whole placement
clockwise by `n` quarter turns about that axis, including its footprint.
`translated([x,y,z])` applies a world offset. The library produces local
placements. The MCP editor handles palettes, groups, collision checks and
connections to other parts.

## Doors

Each shape 11 ID describes a side-mounted, two-sided door leaf on a fixed
4 × 1 Full grid. The opening spans 20 Quad layers. The first layer can hold
a separate 4 × 1 Quad tile. At direction 0, the leaf faces +Z and the hinge
axis sits `DOOR_INSET` studs from the −X edge, halfway through the depth.
Turn the part twice to put the hinge on the opposite side. Store the swing
angle on the placement.

```rust
use frustum_brick::{id::{BrickId, Parameters, HANDLE_COLORS}, Shape, DOOR_DESIGNS};

let mut params = Parameters::new(4, 1, 0x287da1);
params.shape_type = Shape::Door as u8;
params.door_design = 2;
params.handle_color = 1; // Silver
let id = BrickId::encode(params).unwrap();
assert_eq!(id.to_string(), "0x1730002CA7E88022");
let door = id.brick().unwrap();
assert_eq!(DOOR_DESIGNS[door.door_design as usize], "French");
assert_eq!(HANDLE_COLORS[door.handle_color as usize], 0xc4cbd3);
assert_eq!(door.height_layers(), 20);
```

For doors, bits 0–4 hold the design index, bits 5–9 select the handle
colour in `id::HANDLE_COLORS` and bit 10 is zero. Handle index 0 keeps the
original brass finish. Design indices 0–4 select Classic, Panelled, French,
Porthole and Cottage. The handle colour also applies to the
[decorative trim](../docs/brick-id.md#door-handle-colors) on both faces.
French, Porthole and Cottage window frames keep their colour at every
detail level.
Unassigned indices round-trip through `BrickId` until a caller asks for
geometry. Use the door colour for `None` entries in `Mesh::colors`.
The printable mesh contains one closed leaf with open window cutouts.

## Minifigures

```rust
use frustum_brick::{Brick, Figure, Pose, Shape};

let actor = Brick {
    shape: Shape::Minifigure,
    figure: Figure {
        pose: Pose::named("waving").unwrap(),
        hair_style: 2, // swept
        hair_color: frustum_brick::id::hair_color_index(0x663d2a),
        arm_color: Some(0xfff6df),
        leg_color: 0x254260,
        ..Figure::default()
    },
    ..Brick::new(2, 1)
};
let mesh = actor.mesh().unwrap();
assert_eq!(mesh.pocket_count, 2);
assert_eq!(mesh.colors.len(), mesh.triangle_count());
```

Shape 42 requires a local 2 × 1 Full grid. The standing height without hair is 53⅓ mm.
Choose a name from `POSES` or set individual angles on `Pose` in degrees.
At zero degrees each foot mates with one standard stud. Only a planted foot
can connect, even though a raised boot still has a pocket.

The ID stores the shirt colour, indices into `HAIR_STYLES` and
`id::HAIR_COLORS`, and whether both legs are at 90°. Pass the figure in
`id::Parameters::figure` when encoding. Save `Brick::figure` separately for
the exact joint angles and remaining colours. For figures, `Mesh::colors` contains one optional
24-bit sRGB colour per triangle. Use the torso colour for `None`. Uniform parts
leave this vector empty. STL captures the pose as overlapping closed shells
without colours or working hinges.

For animation, `Brick::figure_mesh_with_parts()` returns the full mesh and one
`FigurePart` per triangle. Use these labels to rotate the pelvis, limbs, torso
and head independently while keeping accessories attached.

## Tree demo

From the crate directory, run `cargo run --example tree` to assemble a maple
from individual bricks and export it to `target/tree.glb`. Open the accompanying
`target/tree.html` in a WebGL 2 browser to explore the model layer by layer.
The viewer works offline. The example uses Serde to load JSON. Its dependencies
are only needed when building examples and tests.

Run `cargo run --example tree -- --input rust/model/presets/maple.json --parts`
to also write `target/tree.parts.json` with a brick ID and grid position for
each part. You can pass that file back to `--input` to recreate the model.
See the [blueprint format](../examples/tree/README.md) and [model presets](model/presets/).

## Meshes

- `Brick::new(x, z)` selects a Full brick with pockets. Each local side accepts 1 through 32 cells. Use `Brick::default()` for a 2 × 4.
- `brick.has_stud(x, z)` checks for a stud in a zero-based local cell. Use `brick.rotate_cell(x, z)` to map a local cell to the rotated footprint, measured from its minimum corner.
- `Shape::InvertedInnerCorner` keeps a full stud grid above two sloping underside faces. A 2 × 2 has four studs and three pockets along the +X and +Z edges.
- `Shape::RidgeTile` has two smooth roof faces meeting at local Z = 0. Each face spans half the body length. A 3 × 3 has no studs and nine underside pockets by default.
- `Shape::RoundBrick` is circular for equal side counts and elliptical otherwise. Use `brick.round_connector(x, z)` to check where a full square connector fits before rotation. With pockets enabled, straight-sided recesses clear studs that overlap the rim. Only full tapered pockets provide a connection.
- `mesh.pocket_count` counts full pockets and `mesh.partial_pocket_count` counts clearance recesses. A standard 3 × 3 Round Brick has five full pockets in a cross and four partial pockets. The 2 × 2 has four partial pockets and no full connectors. Disabling bottom pockets removes both kinds.
- `Shape::ArchBrick` has a studded top and a tunnel along local Z. The opening spans the middle columns and rises to three quarters of the body height. At widths of at least three cells, each foot has one column of pockets by default. Narrower arches have a smaller opening and no pockets. Use `brick.arch_clears_stud(x)` to check clearance in a local column.
- `mesh()` uses the compact Studio layout. It allows T-junctions where long flat strips meet shorter edges.
- `print_mesh()` matches every triangle edge to its neighbour. Both methods return non-indexed, flat-shaded vertex buffers in millimetres, centred on X and Z with Y up. Three consecutive positions form one triangle with outward winding. Normals and UVs use the same vertex order.
- `direction` counts clockwise quarter-turns from above. Positions and normals include the turn. Use `brick.slope_profile()` to read the same local incline dimensions as `mesh.slope` before rotation, without allocating a mesh.
- `write_stl(writer)` builds the print mesh and writes a binary STL in millimetres with Z up.

## Custom dimensions

```rust
use frustum_brick::{Brick, Dimensions, Shape};

fn main() -> Result<(), frustum_brick::Error> {
    let part = Brick {
        shape: Shape::ConvexInvertedSlope,
        dimensions: Dimensions {
            pitch: 12.0,
            clearance: 0.4,
            include_bottom_pockets: false,
            ..Dimensions::default()
        },
        ..Brick::new(2, 2)
    };
    let mesh = part.mesh()?;
    assert_eq!((mesh.stud_count, mesh.pocket_count), (4, 0));
    Ok(())
}
```

## Studio IDs

A standard ID encodes shape, size, height, direction and appearance. It uses
the default dimensions. The decoded colour and material codes are available
separately so you can choose how to render the part.

```rust
use frustum_brick::{id::BrickId, Shape};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let id: BrickId = "0x1730000762498043".parse()?;
    let part = id.brick()?;
    assert_eq!(part.shape, Shape::Slope);
    assert_eq!(part.mesh()?.triangle_count(), 224);
    assert_eq!(id.decode().color, 0xDB2424);
    Ok(())
}
```
