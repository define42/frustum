# Frustum for Rust

Generate a triangle mesh for any of the eleven Frustum shapes in pure Rust.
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

## Tree demo

From the crate directory, run `cargo run --example tree` to assemble a maple
from individual bricks and export it to `target/tree.glb`. Open the accompanying
`target/tree.html` in a WebGL 2 browser to explore the model layer by layer.
The viewer works offline. The example uses Serde to load JSON. Its dependencies
are only needed when building examples and tests.

Run `cargo run --example tree -- --input examples/tree/maple.json --parts`
to also write `target/tree.parts.json` with a brick ID and grid position for
each part. You can pass that file back to `--input` to recreate the model.
See `examples/tree/README.md` for the blueprint format.

## Meshes

- `Brick::new(x, z)` selects a Full brick with pockets. Each local side accepts 1 through 32 cells. Use `Brick::default()` for a 2 × 4.
- `Shape::InvertedInnerCorner` keeps a full stud grid above two sloping underside faces. A 2 × 2 has four studs and three pockets along the +X and +Z edges.
- `Shape::RidgeTile` has two smooth roof faces meeting at local Z = 0. Each face spans half the body length. A 3 × 3 has no studs and nine underside pockets by default.
- `Shape::RoundBrick` is circular for equal side counts and elliptical otherwise. Use `brick.round_connector(x, z)` to check where a full square connector fits before rotation. With pockets enabled, straight-sided recesses clear studs that overlap the rim. Only full tapered pockets provide a connection.
- `mesh.pocket_count` counts full pockets and `mesh.partial_pocket_count` counts clearance recesses. A standard 3 × 3 Round Brick has five full pockets in a cross and four partial pockets. The 2 × 2 has four partial pockets and no full connectors. Disabling bottom pockets removes both kinds.
- `Shape::ArchBrick` has a studded top and a tunnel along local Z. The opening spans the middle columns and rises to three quarters of the body height. At widths of at least three cells, each foot has one column of pockets by default. Narrower arches have a smaller opening and no pockets. Use `brick.arch_clears_stud(x)` to check clearance in a local column.
- `mesh()` uses the compact Studio layout. It allows T-junctions where long flat strips meet shorter edges.
- `print_mesh()` matches every triangle edge to its neighbour. Both methods return non-indexed, flat-shaded vertex buffers in millimetres, centred on X and Z with Y up. Three consecutive positions form one triangle with outward winding. Normals and UVs use the same vertex order.
- `direction` counts clockwise quarter-turns from above. Positions and normals include the turn. The slope profile describes the local shape before rotation.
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
