# Frustum brick specification

The rectangular **Brick**, **[Slope](#slope)**, **[Inner Corner](#inner-corner)**, **[Tile](#tile)**, **[Convex Corner](#convex-corner)**, **[Inverted Slope](#inverted-slope)**, **[Convex Inverted Slope](#convex-inverted-slope)**, **[Inverted Inner Corner](#inverted-inner-corner)**, **[Ridge Tile](#ridge-tile)**, **[Round Brick](#round-brick)** and **[Arch Brick](#arch-brick)** share a **10 mm grid** and two body heights, **[Full](#full-brick)** and **[Quad](#quad-brick)**. Four fully seated Quad Bricks match one Full Brick. The [Minifigure](#minifigure) uses the same stud spacing.

All dimensions are nominal and in millimetres. Use the exact fractions in models and round only for display. Manufacturing tolerances and pull-off force remain open.

## Layer heights

| Part | Body height | Body height to pitch | Height with studs | Layers per Full |
| --- | ---: | ---: | ---: | ---: |
| [Full brick](docs/brick-2x4.svg) | 40/3 = 13⅓ | 4:3 | ≈ 15.53 | 1 |
| [Quad brick](docs/quad-2x4.svg) | 10/3 = 3⅓ | 1:3 | ≈ 5.53 | 4 |

Measure the body from the underside seating face to the top face, excluding any studs. For the Slope, Inner Corner and Convex Corner, use the high end of the body. Measure a Ridge Tile to its crest. For all three inverted shapes, measure from Y = 0 to the flat top face. Both heights use the same stud and pocket dimensions.

## Full brick

The reference 2 × 4 Full brick has a **19.80 × 39.80 × 13⅓ mm** body. Its eight studs rise 2.20 mm above the body. The overall height is `40/3 + 2.20` mm, approximately **15.53 mm**.

![Top view and section A–A through a 2 × 4 Full brick](docs/brick-2x4.svg)

## Quad brick

The reference 2 × 4 Quad brick has a **19.80 × 39.80 × 3⅓ mm** body. Its eight studs and eight pockets mate with either height in either stacking order. Only the body height changes.

| Feature | Quad dimension (mm) |
| --- | ---: |
| Width × length | 19.80 × 39.80 |
| Body height and fully seated layer spacing | 10/3 = 3⅓ |
| Stud height above the top face | 2.20 |
| Overall height including studs | 10/3 + 2.20 ≈ 5.53 |
| Pocket depth from the underside | 2.20 |
| Vertical distance from the pocket ceiling to the plane of the top face | 10/3 − 2.20 ≈ 1.13 |

The 1.13 mm dimension ends at the stud base plane. The solid stud continues another 2.20 mm above that plane. Use the [shared profiles](#stud-and-pocket-profiles) for both the stud and pocket.

![Top view and section A–A through a 2 × 4 Quad brick with a 3⅓ mm body and 2.20 mm studs and pockets](docs/quad-2x4.svg)

## Stack alignment

Four Quad bodies add up to `4 × (10/3) = 40/3` mm. When all three joints seat fully, the lower three sets of studs fit inside the pockets above them. Only the exposed studs add to the overall height. Both assemblies reach **13⅓ mm at the top face** and **about 15.53 mm at the stud tips** from the same base.

![One Full brick beside four fully seated Quad bricks with aligned top faces and stud tips](docs/layer-heights.svg)

For a fully seated stack of rectangular bricks, count each Full as four layers and each Quad as one. Multiply the layer count by `10/3` mm and add 2.20 mm once for the exposed studs. If a Tile or Ridge Tile caps the stack, count its layers and omit the extra 2.20 mm. Three Quad bodies span one horizontal pitch, and three Full bodies span four pitches.

## Stud and pocket profiles

Each of the four faces tapers **20° from vertical**. Measure the square profiles across opposite flat faces. The square edges run parallel to the brick edges. The nominal square profiles have sharp corners, straight sides, flat stud tops and flat pocket ceilings.

| Profile | Width at body surface (mm) | Width at flat end (mm) | Height or depth (mm) |
| --- | ---: | ---: | ---: |
| Stud | 6.80 | ≈ 5.19853 | 2.20 above the top face |
| Pocket | 6.75 | ≈ 5.14853 | 2.20 into the underside |

In a section through the centre perpendicular to a square edge, each face moves inward by `d × tan(20°)` over a vertical distance `d`. Measure `d` upwards from the top face for a stud and upwards from the underside for a pocket.

```text
0 ≤ d ≤ 2.20
stud width   = 6.80 − 2 × d × tan(20°)
pocket width = 6.75 − 2 × d × tan(20°)
```

## Grid and placement

For an `Nx × Nz` footprint, count grid cells across the local width (X) and along the local length (Z). Centre the brick on X and Z with the lowest point of the underside at Y = 0 and positive Y pointing up. The Brick has one stud and one pocket per cell. All shapes use the same grid for any studs and pockets.

```text
width  = 10 × Nx − 0.20
length = 10 × Nz − 0.20

x(i) = 10 × (i + 0.5 − Nx / 2)     i = 0 … Nx − 1
z(j) = 10 × (j + 0.5 − Nz / 2)     j = 0 … Nz − 1
```

For a rectangular footprint, set each outer wall 0.10 mm inside the grid boundary. The nearest centre is 4.90 mm from the wall. Adjacent bodies have a 0.20 mm gap side by side. For either 2 × 4 brick, the eight centres combine X = −5, +5 with Z = −15, −5, +5, +15. On a rectangular Brick of body height `H`, the pocket ceilings lie at Y = 2.20, the top face at Y = H and the stud tops at Y = H + 2.20.

### Brick and Tile triangulation

Each outer wall and each completely flat face uses two triangles. Each stud or pocket uses eight triangles for its tapered walls and two for its cap or ceiling. The flat areas around the studs and pockets have two triangulations with identical dimensions.

**Preview and GLB** use continuous strips along the longer axis and short rectangles to fill the gaps. A T-junction occurs where a vertex meets the middle of a neighbouring edge. This lets a single strip run past several studs or pockets. With `N = Nx × Nz` and `m = min(Nx, Nz)`, the flat area around a grid of features uses `N + 2m + 1` rectangles. On a 2 × 4 face, three long strips and ten short rectangles use 26 triangles. The eight studs or pockets add another 80.

**STL** uses fully matched edges for printing. The flat area connects the four body corners to the corners of the stud bases or pocket openings using `2 + 6 × N` triangles. For 1 × 1 parts both versions use this layout because strips would save no triangles.

These counts apply to both Full and Quad heights. The face counts refer to the preview and GLB.

| 2 × 4 model | Top | Underside | Outer walls | Preview and GLB total | STL total |
| --- | ---: | ---: | ---: | ---: | ---: |
| Brick | 106 | 106 | 8 | 220 | 268 |
| Brick without pockets | 106 | 2 | 8 | 116 | 140 |
| Tile | 2 | 106 | 8 | 116 | 140 |
| Tile without pockets | 2 | 2 | 8 | 12 | 12 |

### Slope and corner triangulation

The same strip layout applies to rectangular stud and pocket grids on slopes. On an Inner Corner or Inverted Inner Corner with both dimensions greater than one, the outermost strip extends past the shared corner stud or pocket. The L-shaped deck around `N` features uses `N + 5` rectangles in the preview and GLB. The STL joins the feature rims to all six edges of the L using `4 + 6 × N` triangles.

Both versions use two triangles per four-sided wall. Where the incline meets a level section, the wall has five corners and uses three triangles. Both inner corners have a special case for printing when only one axis spans a single cell. The valley ends on a straight wall edge, so the STL adds one triangle there to match that vertex.

- A Slope or Inverted Slope uses two triangles for the entire incline.
- A Ridge Tile uses two triangles on each roof face and three on each pentagonal end wall.
- An Inner Corner or Inverted Inner Corner uses one triangle on each side of the diagonal.
- A Convex Corner or Convex Inverted Slope uses one triangle on each side of the ridge and one more per plane that extends past the end of the ridge.

For example, the 4 × 3 Slope uses 10 wall triangles and two incline triangles. The row of four studs and its surrounding deck use 54 triangles, and the twelve pockets and surrounding underside use 158. The result is 224 triangles in the preview and GLB. The fully matched STL uses 66 for the stud row and 194 for the underside, giving 272 in total.

## Slope

The **Slope** (shape type 1) has a smooth top rising from the low edge, or **toe**, at local −Z to the high end at +Z. These axes refer to the unturned part. At direction 1 the toe points toward +X. Both Full and Quad support any footprint from 1 × 1 through 32 × 32.

- **Two or more rows along Z** — The rear row at +Z is level at body height `H` and carries `Nx` square studs. The slope covers the other `Nz − 1` rows. Overall height is `H + studHeight`.
- **One row along Z** — The slope spans the whole footprint. There is no level row and there are no studs. Overall height is `H`.
- **Underside** — The standard Slope has a pocket under every cell, including those beneath the slope. A custom flat bottom removes all pockets.

### Reference 4 × 3 Slope

The 39.80 × 29.80 mm base has four rear studs and twelve underside pockets. The horizontal run of the slope is 19.90 mm, leaving 9.90 mm for the level row. Measure the slope angle from horizontal. The stud and pocket faces retain their 20° taper from vertical.

| Height | High end (mm) | Toe (mm) | Drop (mm) | Slope angle | With studs (mm) | Red Slope ID |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Full | 13⅓ | ≈ 4.054 | ≈ 9.280 | 25° | ≈ 15.53 | `0x1730000762498043` |
| Quad | 3⅓ | 2.60 | ≈ 0.733 | ≈ 2.11° | ≈ 5.53 | `0x1730000762498443` |

The IDs use direction 0, input color `#D92323` (decoded `#DB2424`) and the [default material codes](#material-properties). The Quad has a gentler incline because its toe must clear the pocket ceilings.

### Slope calculation

Let `p` be pitch, `c` total clearance, `s` stud height and `H` body height. At the standard dimensions these are 10, 0.20, 2.20 and either 40/3 or 10/3 mm. The target drop scales with body height. With pockets enabled, limit the drop to keep the toe above the pocket ceiling.

```text
run         = (Nz − 1) × p − c/2       for Nz ≥ 2
run         = p − c                    for Nz = 1
targetDrop  = (2 × p − c/2) × tan(25°) × H / (4 × p / 3)
minimumToe  = s + min(0.04 × p, (H − s) / 2)
drop        = min(targetDrop, H − minimumToe)   with pockets
drop        = targetDrop                        with a flat bottom
toe         = H − drop
slope angle = atan(drop / run)
```

At a horizontal distance `d` from the toe, the top surface is at `toe + d × drop / run` for `0 ≤ d ≤ run`. Changing the width or length leaves both end heights unchanged. Increasing the run reduces the slope angle.

## Inner Corner

The **Inner Corner** (shape type 2) is a concave slope. Two planar faces meet along a single diagonal valley. At direction 0, the valley starts at the low corner (−X, −Z) and rises toward +X and +Z. Turning the part clockwise moves the low corner to (+X, −Z), (+X, +Z) and then (−X, +Z).

### Studs and pockets

- When `Nz > 1`, the outermost row along +Z is level at body height `H` and carries one stud per cell.
- When `Nx > 1`, the outermost column along +X is also level and studded. The shared cell has one stud. For two or more cells on both axes, the L-shaped surface carries `Nx + Nz − 1` studs.
- A 1 × N or N × 1 part with `N > 1` has one stud at the high end. A 1 × 1 part has two sloping faces and no studs.
- The standard underside has `Nx × Nz` pockets. A custom flat bottom removes them all. Overall height is `H + studHeight` when studs are present and `H` otherwise.

### Reference 2 × 2 Inner Corner

The base measures 19.80 × 19.80 mm. Three studs form an L around one sloped cell. The underside has four pockets. The horizontal run is 9.90 mm along each axis. Both angles below are measured from horizontal.

| Height | High end (mm) | Low corner (mm) | Each face | Along valley | With studs (mm) | Blue Inner Corner ID |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Full | 13⅓ | ≈ 4.054 | ≈ 43.15° | ≈ 33.54° | ≈ 15.53 | `0x17300008056F8021` |
| Quad | 3⅓ | 2.60 | ≈ 4.24° | ≈ 3.00° | ≈ 5.53 | `0x17300008056F8421` |

The IDs use direction 0, input color `#0055BF` (decoded `#0055BE`) and the [default material codes](#material-properties).

### Valley calculation

Use the [Slope calculation](#slope-calculation) for `toe`, the low corner height. The inclined region spans `max(1, Nx − 1)` columns and `max(1, Nz − 1)` rows. Compute the horizontal run separately on each axis. When a dimension is one cell, that axis has no level strip, so its run covers the entire width or length. Let `dx` and `dz` be horizontal distances from the low corner toward +X and +Z. The following gives the top surface before adding studs.

```text
run(N) = (N − 1) × p − c/2   for N ≥ 2
run(1) = p − c
u = min(1, dx / run(Nx))
v = min(1, dz / run(Nz))
y = toe + (H − toe) × max(u, v)
```

The faces meet where `u = v` inside the sloped area. The face angles are `atan((H − toe) / run(Nx))` and `atan((H − toe) / run(Nz))`. The longer run gives a gentler incline on unequal footprints.

## Tile

The **Tile** (shape type 3) has a flat, studless top at body height `H` across the entire footprint. Both Full and Quad support 1 × 1 through 32 × 32 cells in all four directions. The standard underside has one [tapered pocket](#stud-and-pocket-profiles) per cell, 2.20 mm deep. A custom flat bottom removes all pockets.

### Reference 2 × 4 Tile

The 19.80 × 39.80 mm base has eight pockets. The material above each pocket is `H − 2.20` mm thick.

| Height | Overall height (mm) | Above pocket ceiling (mm) | Grey Tile ID |
| --- | ---: | ---: | --- |
| Full | 40/3 | ≈ 11.13 | `0x1730000E8A6A8061` |
| Quad | 10/3 | ≈ 1.13 | `0x1730000E8A6A8461` |

Both IDs use direction 0, input color `#A0A5A9` (decoded `#A2A6AA`) and the [default material codes](#material-properties).

## Convex Corner

The **Convex Corner** (shape type 4) has two sloping faces that meet along a diagonal ridge. At direction 0, the ridge rises from (−X, −Z) toward (+X, +Z). Each clockwise quarter turn moves the high corner to (−X, +Z), (−X, −Z), (+X, −Z) and back to (+X, +Z).

When both axes span at least two cells, only the cell at the high corner is level. It carries one stud, giving an overall height of `H + studHeight`. If either axis spans one cell, the incline extends across that entire axis. There are no studs and the overall height is `H`. The standard underside has one pocket per cell. A custom flat bottom removes all pockets.

### Reference 2 × 2 Convex Corner

The base measures 19.80 × 19.80 mm with four underside pockets. The horizontal run is 9.90 mm along each axis. Measure the face and ridge angles from horizontal.

| Height | High end (mm) | Low edges (mm) | Each face | Along ridge | With stud (mm) | Dark grey Convex Corner ID |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Full | 13⅓ | ≈ 4.054 | ≈ 43.15° | ≈ 33.54° | ≈ 15.53 | `0x17300011861A8021` |
| Quad | 3⅓ | 2.60 | ≈ 4.24° | ≈ 3.00° | ≈ 5.53 | `0x17300011861A8421` |

Both IDs use direction 0, input color `#60636A` (decoded `#616169`) and the [default material codes](#material-properties).

### Ridge calculation

Use the [Slope calculation](#slope-calculation) for `toe` and the [Inner Corner runs](#valley-calculation) for `u` and `v`. The lower of the two planes gives the top surface before adding the stud.

```text
y = toe + (H − toe) × min(u, v)
```

The ridge follows `u = v` from 0 to 1. Both low edges stay at `toe`. Lengthening either run makes the corresponding face gentler without changing the end heights.

## Inverted Slope

The **Inverted Slope** (shape type 5) has the same flat top at Y = H and [solid studs](#stud-and-pocket-profiles) as a rectangular Brick. All `Nx × Nz` studs reach `H + studHeight`. At direction 0 the underside rises toward −Z, leaving a thin front edge.

- With two or more rows along Z, the rear row at +Z sits flat at Y = 0 and carries `Nx` pockets when enabled. The incline spans the remaining rows and has no pockets.
- With one row along Z, the incline spans the entire length and there are no pockets.

### Reference 2 × 2 Inverted Slope

The 19.80 × 19.80 mm footprint has a 9.90 mm run and a 9.90 mm flat rear row. The top has four solid studs and the rear row has two pockets underneath. Measure the underside angle from horizontal.

| Height | Body (mm) | Thin edge (mm) | Underside rise (mm) | Angle | With studs (mm) | Red Inverted Slope ID |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Full | 13⅓ | ≈ 4.054 | ≈ 9.280 | ≈ 43.15° | ≈ 15.53 | `0x1730001762498021` |
| Quad | 3⅓ | ≈ 1.013 | ≈ 2.320 | ≈ 13.19° | ≈ 5.53 | `0x1730001762498421` |

Both IDs use direction 0, input color `#D92323` (decoded `#DB2424`) and the [default material codes](#material-properties).

### Underside calculation

Use `run` and `targetDrop` from the [Slope calculation](#slope-calculation). The incline has no pockets, so both heights use the full target drop. The transition to the flat row is at `ridgeZ`. For one row, this is the rear edge.

```text
ridgeZ      = run − (Nz × p − c) / 2
drop        = targetDrop
toe         = H − drop
grade       = drop / run
undersideY  = max(0, ridgeZ − z) × grade
slope angle = atan(grade)
```

The generator stores `inverted: true`, `run`, `ridgeZ`, `toe`, `grade`, `angleDegrees`, `studCount`, `hasStuds` and `pocketCount` in `geometry.userData.slope`. Here `toe` measures the thickness of the thin edge.

## Convex Inverted Slope

The **Convex Inverted Slope** (shape type 6) has a flat top at Y = H with `Nx × Nz` solid studs reaching `H + studHeight`. Two inclined faces meet along a diagonal on the underside. At direction 0, the underside rises from (+X, +Z) toward the −X and −Z edges.

- When both axes span at least two cells, only the (+X, +Z) cell rests flat at Y = 0. It has one [tapered pocket](#stud-and-pocket-profiles) when pockets are enabled.
- When either axis spans one cell, the corresponding incline spans that full dimension. There is no flat cell and no pocket.

### Reference 2 × 2 Convex Inverted Slope

The 19.80 × 19.80 mm footprint has a 9.90 mm run along each axis. The top has four solid studs and the underside has one pocket. Measure the face and diagonal angles from horizontal.

| Height | Body (mm) | Thin edges (mm) | Each face | Along diagonal | With studs (mm) | White Convex Inverted Slope ID |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Full | 13⅓ | ≈ 4.054 | ≈ 43.15° | ≈ 33.54° | ≈ 15.53 | `0x1730001BFFFF8021` |
| Quad | 3⅓ | ≈ 1.013 | ≈ 13.19° | ≈ 9.41° | ≈ 5.53 | `0x1730001BFFFF8421` |

Both IDs use direction 0, white (`#FFFFFF`) and the [default material codes](#material-properties).

### Convex underside calculation

Mirror the [Convex Corner profile](#ridge-calculation) about Y = H/2 using the [Inverted Slope drop](#underside-calculation). Both Full and Quad use the full target drop because the inclined faces have no pockets. Use the [corner runs](#valley-calculation) along X and Z. Before cutting the pocket, the underside is at the higher of the two inclined planes or Y = 0.

```text
drop       = targetDrop
toe        = H − drop
runX       = run(Nx)
runZ       = run(Nz)
ridgeX     = runX − (Nx × p − c) / 2
ridgeZ     = runZ − (Nz × p − c) / 2
gradeX     = drop / runX
grade      = drop / runZ
undersideY = max(0, gradeX × (ridgeX − x), grade × (ridgeZ − z))
```

The generator stores the [Inverted Slope fields](#underside-calculation) in `geometry.userData.slope`, plus `convex: true`, `runX`, `ridgeX`, `gradeX` and `angleXDegrees`. The fields `run`, `grade` and `angleDegrees` describe the Z incline. Lengthening either run makes the corresponding incline gentler.

## Inverted Inner Corner

The **Inverted Inner Corner** (shape type 7) has a flat top with `Nx × Nz` studs. At direction 0, two inclined faces meet on the underside along a diagonal that rises toward (−X, −Z). The +X column sits flat when `Nx > 1` and the +Z row sits flat when `Nz > 1`.

- With both dimensions greater than one, the L-shaped base has `Nx + Nz − 1` pockets. The two arms share one pocket at (+X, +Z).
- A 1 × N or N × 1 part with N greater than one has a single pocket at the seated end. A 1 × 1 has no pocket.
- Disabling pockets fills the seating area and leaves both inclines unchanged.

### Reference 2 × 2 Inverted Inner Corner

The 19.80 × 19.80 mm body has four top studs and three pockets. Each incline runs 9.90 mm. Both angles are measured from horizontal.

| Height | Body (mm) | Thin corner (mm) | Each face | Along diagonal | With studs (mm) | Green Inverted Inner Corner ID |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Full | 13⅓ | ≈ 4.054 | ≈ 43.15° | ≈ 33.54° | ≈ 15.53 | `0x1730001C08D38021` |
| Quad | 3⅓ | ≈ 1.013 | ≈ 13.19° | ≈ 9.41° | ≈ 5.53 | `0x1730001C08D38421` |

### Inner underside calculation

Use the [corner runs and grades](#convex-underside-calculation) with the full inverted drop at both heights. Before cutting pockets, take the lower of the two planes and clamp it to the base.

```text
undersideY = max(0, min(gradeX × (ridgeX − x), grade × (ridgeZ − z)))
```

The JavaScript generator stores the [Inverted Slope fields](#underside-calculation) and `runX`, `ridgeX`, `gradeX` and `angleXDegrees` in `geometry.userData.slope`. The `convex` flag is absent.

## Ridge Tile

The **Ridge Tile** (shape type 8) has two smooth roof faces meeting at body height `H` along the centre line `z = 0`. The crest spans the full width along local X. The two eaves at −Z and +Z have the same height. There are no studs or level strips, even on a 1 × 1. The standard underside has a pocket in every cell. Disabling pockets leaves a flat base.

### Reference 3 × 3 Ridge Tile

The base measures 29.80 × 29.80 mm. Each face runs 14.90 mm from the eave to the ridge. Measure the angle from horizontal. The nine pockets are 2.20 mm deep.

| Height | Ridge (mm) | Eaves (mm) | Each face | Terracotta Ridge Tile ID |
| --- | ---: | ---: | ---: | --- |
| Full | 13⅓ | ≈ 4.054 | ≈ 31.91° | `0x17300023058A8042` |
| Quad | 3⅓ | 2.60 | ≈ 2.82° | `0x17300023058A8442` |

### Ridge Tile calculation

Use the [Slope calculation](#slope-calculation) for `toe`, including the minimum height above the pocket ceilings. The run is half the complete body length, so the crest stays centred for odd and even row counts.

```text
ridgeZ = 0
run    = (Nz × p − c) / 2
grade  = (H − toe) / run
y      = H − abs(z) × grade
angle  = atan(grade)
```

The JavaScript generator stores `ridgeTile: true`, `ridgeZ`, `run`, `toe`, `grade`, `angleDegrees`, `hasStuds: false`, `studCount: 0` and `pocketCount` in `geometry.userData.slope`.

## Round Brick

The **Round Brick** (shape type 9) has a circular footprint when both counts match and an elliptical footprint otherwise. The curved wall extends from the base to the level top at height `H`. Its X and Z radii are half the [body width and length](#grid-and-placement). The studs stay square and on the original grid.

### Reference 3 × 3 Round Brick

The 29.80 mm diameter body has a centre stud and four more at X = ±10 mm or Z = ±10 mm on the two axes. Five tapered pockets match these studs. Four partial pockets at (±10, ±10) mm open through the rim. They let a Round Brick sit directly on a fully studded plate while preserving the five connections in a round column.

On a 9 × 9 plate, align the centres at row 5, column 5, counting from 1. The five studs in the central cross engage the tapered pockets. The studs at rows 4 and 6 in columns 4 and 6 enter the partial pockets. They provide clearance only. The [assembly validator](mcp/README.md) counts five connections.

| Height | Body (mm) | With studs (mm) | Blue Round Brick ID |
| --- | ---: | ---: | --- |
| Full | 13⅓ | ≈ 15.53 | `0x1730002497708042` |
| Quad | 3⅓ | ≈ 5.53 | `0x1730002497708442` |

### Connector placement

Test the farthest corner of the square at each grid centre `(x, z)`. Use half the wider of the stud base and pocket opening for `a`. With pockets disabled, use half the stud base alone. The following test keeps the entire square inside the 64-sided rim with a small allowance for vertex rounding.

```text
u = (abs(x) + a) / radiusX
v = (abs(z) + a) / radiusZ
radiusLimit = cos(π / 64) − 0.00001
keep the cell if u² + v² < radiusLimit²
```

### Partial pockets

For every other cell, cut the part of the clearance square that overlaps the actual faceted rim. The cut has straight walls and extends from the base to the stud height. Its standard width is 7.00 mm and its depth is 2.20 mm, giving 0.10 mm of clearance on each side of the 6.80 mm stud base. The width allowance is limited to half the available gap between adjacent squares. Disabling bottom pockets removes both types of pocket and leaves a flat underside.

```text
width = max(stud base width, pocket opening width)
partial pocket width = width + min(clearance, (pitch − width) / 2)
```

At standard dimensions, a 1 × 1 has one stud and pocket with about 0.13 mm of material at the pocket corners. A 1 × 2 or 2 × 1 has two partial pockets. A 2 × 2 has four. These three sizes have no top studs or gripping pockets. Reducing the stud base to 3.80 mm and the pocket opening to 3.75 mm lets four connectors fit on each face of a 2 × 2. These custom sizes require matching parts.

Extra rim vertices at populated row centres and midway between adjacent rows keep the top edges matched. On the underside the pocket edges split the wall facets, keeping the mesh closed. The 3 × 3 uses 72 perimeter segments at the top and 628 triangles with pockets, or 366 without. The JavaScript generator reports the actual stud count in `geometry.userData.studCount`. In `geometry.userData.round`, `pocketCount` counts full pockets, `partialPocketCount` counts clearance cuts and `partialPocketSize` gives their nominal width. The same object includes `radiusLimit` and `segments`.

## Arch Brick

The **Arch Brick** (shape type 10) has a flat top with one stud per grid cell. An opening spans the centre of the local X axis and runs the full length along Z. Turning the brick 90° or 270° aligns the tunnel with the world X axis.

### Reference 4 × 1 Arch Brick

The body measures 39.80 × 9.80 mm across the base. The four studs lie at X = −15, −5, +5 and +15 mm. The two pockets lie at X = ±15 mm. The Full arch has a semicircular opening of radius 10 mm. The Quad keeps the same width and reduces the rise to 2.50 mm.

| Height | Opening width × rise (mm) | Thickness above crown (mm) | Amber Arch Brick ID |
| --- | ---: | ---: | --- |
| Full | 20 × 10 | 3⅓ | `0x1730002B9AD48003` |
| Quad | 20 × 2.50 | ⅚ | `0x1730002B9AD48403` |

On a standard 4 × 1 base, the Full arch seats on the two outer studs. The middle studs pass into the opening without touching it. The Quad arch hits the middle studs, so use supports beneath the feet alone. The [assembly validator](mcp/README.md) checks seated studs against the arch profile. It counts the whole footprint as occupied when checking for overlapping brick bodies.

### Opening profile

At widths of three cells or more, each foot occupies one outer column with a pocket for each row along Z. Disabling pockets leaves both feet flat. For widths of one or two cells, the opening spans half the body width and both feet are plain. The rise is always three quarters of the body height `H`.

```text
radiusX = (Nx − 2) × pitch / 2      for Nx ≥ 3
radiusX = (Nx × pitch − clearance) / 4      otherwise
rise    = 3 × H / 4
θ       = i × π / 32                i = 0 … 32
x       = −radiusX × cos(θ)
y       = rise × sin(θ)
```

Connect successive points with straight segments and extrude them along Z. The 32 curved wall panels use 64 triangles. Each end wall uses 35 triangles. Together with the two outer sides, the top and the feet, the 4 × 1 has 228 triangles in the preview and GLB, and 240 in the STL. The JavaScript generator stores `radiusX`, `rise`, `segments` and `pocketCount` in `geometry.userData.arch`.

## Door

The **Door** (shape type 11) fits an opening **4 studs wide, 1 stud deep and 20 Quad layers high**. It pivots against ordinary wall bricks. At direction 0, the axis is 0.15 studs from the left edge and centred in the depth. The leaf can turn 90° in either direction. Turn a second leaf 180° and place it beside the first to span an 8-stud opening with both pivots on the outer edges.

Leave the bottom Quad free or place a separate smooth 4 × 1 Quad Tile there at the mounting origin. The bottom of the moving leaf clears the tile by 0.046 studs. The top clears the lintel by 0.06 studs. Neither the tile nor a hinge post is part of the leaf mesh. The panel and hardware are modelled on both sides, with open windows on the designs that have them.

The [Door ID](docs/brick-id.md#door-ids) stores the design, handle colour and closed direction. The handle colour also applies to each design’s [decorative trim](docs/brick-id.md#door-handle-colors) on both faces. Store the swing separately in the [building plan](crates/frustum-architecture/README.md#doors).

## Minifigure

The **Minifigure** (shape type 42) without hair stands `16 × pitch / 3` tall, measured from the soles to the crown. At 10 mm pitch this is **53⅓ mm**, equal to 16 Quad layers. The generator uses a fixed local **2 × 1 Full** foot grid for every hairstyle and pose. The grid determines the placement origin. The body and limbs can extend past its edges. At direction 0 the figure faces +Z, with the figure’s left at +X.

The soles have [standard tapered square pockets](#stud-and-pocket-profiles) at X = ±5 mm, Z = 0. Each opening is 6.75 mm across and 2.20 mm deep at the standard pitch. There are no top studs. Each leg turns with its whole boot and pocket. Only a leg at 0° accepts a stud from below. Standing, waving and cheering have two attachment points. Walking has one and sitting has none.

| Joint | Setting | Range in whole degrees | Positive motion |
| --- | --- | --- | --- |
| Head | `head` | −90 to 90 | Clockwise from above |
| Shoulders | `leftArm`, `rightArm` | −90 to 180 | Forward and up |
| Hips | `leftLeg`, `rightLeg` | −60 to 90 | Forward |

Set `figure.pose` to `standing`, `waving`, `walking`, `sitting`, `cheering` or an object with joint angles. A new figure defaults to zero at every joint. Apply the pose before rotating the whole figure. The lowest posed point rests at Y = 0.

The [shape 42 ID](docs/brick-id.md#minifigure-ids) stores the shirt colour, hair style, hair colour and whether both legs are at 90°. The five styles are `short`, `none` (default), `swept`, `bob` and `bun`. Hair moves with the head. Set `figure.hairStyle` and `figure.hairColor` to choose a style and the nearest of 32 shades.

The ID colour applies to the torso. The optional `figure` object accepts 24-bit sRGB `headColor`, `armColor`, `handColor` and `legColor` as `#RRGGBB` strings. The head and hands default to `#FFBD45` and the legs to `#234875`. Omit `armColor` or use `"torso"` to match the sleeves to the torso. Mesh exports capture the chosen pose. The limbs and decorative details consist of overlapping closed shells.

## 64-bit brick ID

An unsigned 64-bit ID describes a part and its direction. The eleven resizable shapes are Brick (0), Slope (1), Inner Corner (2), Tile (3), Convex Corner (4), Inverted Slope (5), Convex Inverted Slope (6), Inverted Inner Corner (7), Ridge Tile (8), Round Brick (9) and Arch Brick (10). Each axis supports 1–32 cells at either height, giving 2,048 size and height combinations per resizable shape. The Door (11) uses only 4 × 1 Full. The Minifigure (42) uses only 2 × 1 Full. Each design supports four directions. A local 2 × 4 keeps its counts at every angle and has a different ID from a local 4 × 2. Store position, additional scene transforms and individual copy identity separately.

The [complete format reference](docs/brick-id.md) includes a [bit diagram](docs/brick-id-layout.svg), masks, packing and validation algorithms, and [test vectors](docs/brick-id.md#test-vectors).

### Bit layout

| Bits | Width | Field | Stored value |
| --- | ---: | --- | --- |
| 63–60 | 4 | Format tag | `0x1` |
| 59 | 1 | Reserved for future use | 0 |
| 58–56 | 3 | Opacity | 0–7 |
| 55 | 1 | Reserved for future use | 0 |
| 54–52 | 3 | Refractive index code | 0–7 |
| 51 | 1 | Reserved for future use | 0 |
| 50–48 | 3 | Emission | 0–7 |
| 47 | 1 | Reserved for future use | 0 |
| 46–45 | 2 | Direction | 0–3 clockwise quarter turns |
| 44 | 1 | Metalness | 0 = non-metal, 1 = metal |
| 43 | 1 | Reserved for future use | 0 |
| 42–40 | 3 | Transmission | 0–7 |
| 39–34 | 6 | Shape type | 0–63 |
| 33–28 | 6 | Red | 0–63 |
| 27–22 | 6 | Green | 0–63 |
| 21–16 | 6 | Blue | 0–63 |
| 15–12 | 4 | Roughness | 0–15 |
| 11 | 1 | Reserved for future use | 0 |
| 10 | 1 | Body height | 0 = Full, 1 = Quad |
| 9–5 | 5 | Length along Z | `studsZ − 1` |
| 4–0 | 5 | Width along X | `studsX − 1` |

For **shape 11**, bits 4–0 select the design and bits 9–5 index the [32 handle colours](docs/brick-id.md#door-handle-colors). Both settings default to 0 for a Classic door with brass pulls. Bit 10 must be zero.

For **shape 42**, bit 10 selects standing (0) or sitting (1), bits 9–5 index the hair colour and bits 4–0 index the hairstyle. The physical foot grid is constant.

Writers must clear all six reserved bits (59, 55, 51, 47, 43 and 11). Reject any ID with a reserved bit set or a format tag other than `0x1`. Historical layouts that used `0x1` are unsupported. The tag alone cannot distinguish them from this layout.

### Direction

Read `direction` as clockwise quarter turns around the vertical axis through the brick centre. Look down from +Y with −Z up and +X right. For codes 0, 1, 2 and 3, the local −Z axis points toward −Z, +X, +Z and −X respectively. The default is 0.

A 90° or 270° turn swaps the X and Z spans. For example, the 2 × 4 body measures 39.80 × 19.80 mm along the grid at 90°. The local geometry and grid counts stay unchanged. A 180° turn can look identical on a Brick, Tile, Ridge Tile, Round Brick or Arch Brick. Preserve all [four direction codes](docs/brick-id.md#direction).

### Shape type and color

The [shape type](docs/brick-id.md#shape) defaults to 0. The [mesh helper](src/brick-mesh.mjs) builds geometry for types 0–11 and 42. Codes 12–41 and 43–63 are unassigned. Preserve them on read and write. Requesting a mesh for an unassigned type throws `RangeError`. Materials work for all types.

Every brick requires a color. [RGB666](docs/brick-id.md#color) stores 262,144 sRGB colors. Zero means black. Round each input byte independently with `round(byte × 63 / 255)`. On decode, expand each six-bit value with `round(code × 255 / 63)`. This can change a channel by up to two units. Encoding the expanded color again reproduces the stored value.

### Material properties

The [six material codes](docs/brick-id.md#material-properties) are independent integers. The [encoder](src/brick-id.mjs) uses these defaults for omitted options.

| Field | Default code | Rendering value |
| --- | ---: | --- |
| `roughness` | 8 | [Roughness table](docs/brick-id.md#roughness), default 0.25 |
| `metalness` | 0 | 0 for non-metal or 1 for fully metallic |
| `transmission` | 0 | `transmission / 7` |
| `iorCode` | 3 | [Refractive index table](docs/brick-id.md#refractive-index), default 1.50 |
| `opacity` | 7 | `opacity / 7` |
| `emission` | 0 | Emissive intensity `2 × emission / 7` |

Opacity, transmission, emission and refractive index each use a three-bit code (0–7). All eight IOR codes select distinct values. The default code 3 selects 1.50 and code 6 selects 1.65 for crystal glass. Brick Studio saves custom indices outside the table in JSON.

Metalness accepts only the integers 0 and 1. Reject all other values, including fractional overrides in settings files.

### Example IDs

All reference models in this specification use direction 0, full opacity and zero emission. The table shows each color after RGB666 conversion.

| Example | Decoded sRGB | Roughness code | Metalness code | Transmission code | IOR code | Full | Quad |
| --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| Red plastic | `#DB2424` | 8 | 0 | 0 | 3 | `0x1730000362498061` | `0x1730000362498461` |
| Gold | `#FFD700` | 7 | 1 | 0 | 3 | `0x17301003FD407061` | `0x17301003FD407461` |
| Aluminium | `#BEBEBE` | 10 | 1 | 0 | 3 | `0x17301002FBEFA061` | `0x17301002FBEFA461` |
| Chrome | `#F7F7FF` | 3 | 1 | 0 | 3 | `0x17301003DF7F3061` | `0x17301003DF7F3461` |
| Clear glass | `#FFFFFF` | 5 | 0 | 7 | 3 | `0x17300703FFFF5061` | `0x17300703FFFF5461` |
| Crystal glass | `#FFFFFF` | 2 | 0 | 7 | 6 | `0x17600703FFFF2061` | `0x17600703FFFF2461` |

The format tag leaves bit 63 clear. Use unsigned 64-bit storage and write eight bytes, most significant byte first. In JSON, use a string with `0x` followed by 16 hexadecimal digits. Use `BigInt` for JavaScript arithmetic to preserve all 64 bits.

## Fit and prototype testing

The pocket is **0.05 mm narrower** than the stud at every corresponding height. At full seating this gives 0.025 mm of horizontal interference on each side and zero nominal gap between the stud top and pocket ceiling. With perfectly rigid parts, the tapered faces first touch about 0.069 mm before the bodies meet (`0.025 / tan(20°)`). Full seating requires elastic deformation. Specify manufacturing tolerances separately from this nominal interference.

ABS is the candidate material for the first prototype.

1. Test one stud and pocket, then all eight together. Measure insertion and pull-off forces for both heights and mixed pairs.
2. Place one Full brick and a stack of four Quads on the same flat surface. Measure the top faces and stud tips at both ends. Check all three joints after releasing assembly pressure. Any residual gaps add to the stack height. For example, 0.05 mm at each joint would make the stack 0.15 mm taller, assuming nominal body heights.
3. Repeat after 24 hours assembled and after repeated assembly cycles. Check for loss of grip, wear or cracking. On the Quad brick, also check whether lifting a corner permanently bends the body or cracks the area around a stud.
