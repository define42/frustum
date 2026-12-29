# Frustum brick specification

Frustum supports two body heights, **[Full](#full-brick)** and **[Quad](#quad-brick)**. Four fully seated Quad bricks match one Full brick. Both use a **10 mm grid** with a square pocket directly under each flat-topped square stud.

All dimensions are nominal and in millimetres. Use the exact fractions in models and round only for display. Manufacturing tolerances and pull-off force remain open.

## Layer heights

| Part | Body height | Body height to pitch | Height with studs | Layers per Full |
| --- | ---: | ---: | ---: | ---: |
| [Full brick](docs/brick-2x4.svg) | 40/3 = 13⅓ | 4:3 | ≈ 15.53 | 1 |
| [Quad brick](docs/quad-2x4.svg) | 10/3 = 3⅓ | 1:3 | ≈ 5.53 | 4 |

Measure the body from the underside seating face to the flat top face at the base of the studs. Both heights use the same stud and pocket dimensions.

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

For a fully seated stack, count each Full as four layers and each Quad as one. Multiply the layer count by `10/3` mm and add 2.20 mm once for the exposed studs. Three Quad bodies span one horizontal pitch, and three Full bodies span four pitches.

## Stud and pocket profiles

Each of the four faces tapers **20° from vertical**. Measure the square profiles across opposite flat faces. The square edges run parallel to the brick edges. The nominal geometry has sharp corners, straight outer walls, flat stud tops and flat pocket ceilings.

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

For an `Nx × Nz` brick, use positive integer stud counts across the width (X) and along the length (Z). Centre the brick on X and Z with the underside at Y = 0 and positive Y pointing up. Each grid point carries one stud and one pocket.

```text
width  = 10 × Nx − 0.20
length = 10 × Nz − 0.20

x(i) = 10 × (i + 0.5 − Nx / 2)     i = 0 … Nx − 1
z(j) = 10 × (j + 0.5 − Nz / 2)     j = 0 … Nz − 1
```

Set each outer wall 0.10 mm inside the grid boundary. The nearest centre is 4.90 mm from the wall. Adjacent bodies have a 0.20 mm gap side by side. For either 2 × 4 brick, the eight centres combine X = −5, +5 with Z = −15, −5, +5, +15. For body height `H`, the pocket ceilings lie at Y = 2.20, the top face at Y = H and the stud tops at Y = H + 2.20.

## 64-bit brick ID

The [complete ID format reference](docs/brick-id.md) includes a [bit diagram](docs/brick-id-layout.svg), field masks, byte order, validation rules and [test vectors](docs/brick-id.md#test-vectors).

A part ID records local X and Z stud counts, Full or Quad height, optional sRGB color, finish, surface modifier and opacity. Each side can have 1–32 studs, giving 2,048 shapes. The largest supported plate is a 32 × 32 Quad.

The order of the axes matches the geometry generator. A 2 × 4 and a 4 × 2 have different IDs. Moving or rotating a brick in a scene leaves its ID unchanged. Identical part specifications share an ID. Store placement and individual copy identity separately.

### Finish / Material Type

Bits **47–44** hold exactly one finish code. Each code occupies four bits even though it is written with two hex digits. The names below match the exported [`Finish` enum](src/brick-id.mjs).

| Code | Finish | Surface Modifier | Reference appearance |
| --- | --- | --- | --- |
| `0x00` | Solid | Surface roughness | Smooth to matte plastic |
| `0x01` | Transparent | Transparency | Clear, tinted plastic |
| `0x02` | Chrome | Reflectivity | Sharp reflections |
| `0x03` | Pearl | Iridescence | Color shift under a glossy coating |
| `0x04` | Metallic | Metallic intensity | Broad metallic reflections |
| `0x05` | Satin | Roughness | Soft sheen to matte |
| `0x06` | Glitter | Fleck density | Reflective flecks |
| `0x07` | Glow | Luminance | Soft emission in the brick color |
| `0x08` | Rubber | Surface roughness | Weak highlights |
| `0x09` | Milky | Light scattering | Increasing haze |
| `0x0A` | Speckle | Fleck density | Dark flecks |
| `0x0B` | Opalescent | Opalescence intensity | Color shift and sheen in a light-transmitting material |
| `0x0C` | Translucent | Transmission | Frosted, light-diffusing plastic |
| `0x0D` | Neon | Emission intensity | Bright emission in the brick color |

Codes `0x0E` and `0x0F` are reserved. Readers and writers must reject them.

### Surface Modifier

Bits **43–40** store an integer from **0 to 15**. The default is 0 for every finish. A higher value increases the property listed in the table. For example, Glitter and Speckle use the level as a percentage of the fleck mask. At level 12, both have 12% coverage. Glow at the same level has 80% of its maximum emission. Satin at level 15 gives a matte surface.

The [reference material mappings](docs/brick-id.md#surface-modifier) specify how the Three.js renderer interprets each level. Set a nonzero level to see the effect of finishes such as Transparent, Glitter or Glow.

### Opacity

Bits **59–56** store an independent integer from **0 to 15**, defaulting to **15**. The [mesh helper](src/brick-mesh.mjs) sets surface alpha to `opacity / 15`. At 0, the entire brick is invisible, including any emission. The ID still preserves its material and color.

Opacity controls how strongly the whole surface contributes to the image. Transmission controls how much light passes through the material. At opacity 15 and modifier 15, Transparent looks clear and Translucent looks frosted. Reducing opacity fades either surface, including its highlights.

### Bit layout

Use an unsigned 64-bit integer with bit 0 at the least significant end. Subtract one from each count before packing so that 32 fits in five bits. Only the format tag `0x5` is valid.

| Bits | Width | Field | Value |
| --- | ---: | --- | --- |
| 63–60 | 4 | Format tag | `0x5` |
| 59–56 | 4 | Opacity | 0–15 |
| 55–49 | 7 | Reserved | All zero |
| 48 | 1 | Unspecified color | 1 if omitted, 0 if specified |
| 47–44 | 4 | Finish / Material Type | `0x00`–`0x0D` |
| 43–40 | 4 | Surface Modifier | 0–15 |
| 39–32 | 8 | Red | 0–255 |
| 31–24 | 8 | Green | 0–255 |
| 23–16 | 8 | Blue | 0–255 |
| 15–11 | 5 | Reserved | All zero |
| 10 | 1 | Body height | 0 = Full, 1 = Quad |
| 9–5 | 5 | Length along Z | `studsZ − 1` |
| 4–0 | 5 | Width along X | `studsX − 1` |

Use unsigned 64-bit arithmetic for every shift. Validate the fields before packing. Store a 24-bit sRGB color in `0xRRGGBB` order. An unspecified color requires zero RGB bits. Bit 48 distinguishes unspecified color from black. Reject any other format tag, nonzero reserved bits and inconsistent color fields.

```text
shape = (isQuad << 10) | ((studsZ - 1) << 5) | (studsX - 1)
id = (5 << 60) | (opacity << 56) | (unspecified << 48)
     | (finish << 44) | (surfaceModifier << 40) | (rgb << 16) | shape

studsX = 1 + (id & 31)
studsZ = 1 + ((id >> 5) & 31)
isQuad = (id >> 10) & 1
rgb = (id >> 16) & 0xFFFFFF
surfaceModifier = (id >> 40) & 15
finish = (id >> 44) & 15
hasColor = ((id >> 48) & 1) == 0
opacity = (id >> 56) & 15
```

### Example IDs

In `0x5A006CD923230461` the first byte `5A` selects format 5 and opacity 10. The material byte `6C` selects Glitter with 12% fleck coverage. Replacing `5A` with `5F` changes only the opacity.

| X × Z | sRGB color | Finish | Modifier | Opacity | Full | Quad |
| --- | --- | --- | --- | --- | --- | --- |
| 1 × 1 | Omitted | Solid | 0 | 15 | `0x5F01000000000000` | `0x5F01000000000400` |
| 2 × 4 | `#D92323` | Solid | 0 | 15 | `0x5F0000D923230061` | `0x5F0000D923230461` |
| 2 × 4 | `#D92323` | Transparent | 12 | 15 | `0x5F001CD923230061` | `0x5F001CD923230461` |
| 2 × 4 | `#D92323` | Glitter | 12 | 15 | `0x5F006CD923230061` | `0x5F006CD923230461` |
| 2 × 4 | `#D92323` | Glitter | 12 | 10 | `0x5A006CD923230061` | `0x5A006CD923230461` |
| 2 × 4 | `#D92323` | Glow | 12 | 8 | `0x58007CD923230061` | `0x58007CD923230461` |
| 32 × 32 | `#FFFFFF` | Rubber | 10 | 7 | `0x57008AFFFFFF03FF` | `0x57008AFFFFFF07FF` |
| 32 × 32 | `#FFFFFF` | Neon | 15 | 15 | `0x5F00DFFFFFFF03FF` | `0x5F00DFFFFFFF07FF` |

Store the ID as eight bytes, most significant byte first. In JSON, use a string with `0x` followed by 16 hexadecimal digits, as shown above. The [JavaScript implementation](src/brick-id.mjs) uses `BigInt` because `Number` can lose the low bits of these IDs.

## Fit and prototype testing

The pocket is **0.05 mm narrower** than the stud at every corresponding height. At full seating this gives 0.025 mm of horizontal interference on each side and zero nominal gap between the stud top and pocket ceiling. With perfectly rigid parts, the tapered faces first touch about 0.069 mm before the bodies meet (`0.025 / tan(20°)`). Full seating requires elastic deformation. Specify manufacturing tolerances separately from this nominal interference.

ABS is the candidate material for the first prototype.

1. Test one stud and pocket, then all eight together. Measure insertion and pull-off forces for both heights and mixed pairs.
2. Place one Full brick and a stack of four Quads on the same flat surface. Measure the top faces and stud tips at both ends. Check all three joints after releasing assembly pressure. Any residual gaps add to the stack height. For example, 0.05 mm at each joint would make the stack 0.15 mm taller, assuming nominal body heights.
3. Repeat after 24 hours assembled and after repeated assembly cycles. Check for loss of grip, wear or cracking. On the Quad brick, also check whether lifting a corner permanently bends the body or cracks the area around a stud.
