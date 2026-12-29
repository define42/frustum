# Frustum brick specification

The reference brick has two rows of four square studs on a **10 mm grid**. Its body height is **4/3 of the stud spacing**. Each stud sits directly above an individual pocket with the same orientation. The four sloping faces taper **20° from vertical**. The body has straight outer walls.

All dimensions are nominal and in millimetres. The geometry defines a prototype. Manufacturing tolerances and pull-off force remain open.

![Top view and section A–A of the 2 × 4 brick showing the stud grid, 20° taper, body height and underside pockets](docs/brick-2x4.svg)

## Reference dimensions

| Feature | Dimension (mm) |
| --- | ---: |
| Body width × length | 19.80 × 39.80 |
| Body height and fully seated layer spacing | 13⅓ |
| Overall height including studs | ≈ 15.53 |
| Centre-to-centre spacing along both axes | 10.00 |
| Outer wall to nearest stud or pocket centre | 4.90 |
| Gap between adjacent brick bodies on the grid | 0.20 |

Measure the square profiles across opposite flat faces. The edges of every square run parallel to the edges of the brick. The nominal geometry has sharp corners and flat stud tops and pocket ceilings.

| Profile | Width at body surface (mm) | Width at flat end (mm) | Height or depth (mm) |
| --- | ---: | ---: | ---: |
| Stud | 6.80 | ≈ 5.19853 | 2.20 above the top face |
| Pocket | 6.75 | ≈ 5.14853 | 2.20 into the underside |

### Constructing the taper

In a section through the centre perpendicular to a square edge, each face moves inward by `d × tan(20°)` over a vertical distance `d`. Use the formula for the geometry to avoid rounding the end widths.

```text
0 ≤ d ≤ 2.20
stud width   = 6.80 − 2 × d × tan(20°)
pocket width = 6.75 − 2 × d × tan(20°)
```

For the stud, measure `d` upwards from the top face. For the pocket, measure it upwards from the underside.

## Layer heights

The 4:3 ratio applies to the full brick's body height divided by horizontal stud spacing. For a 10 mm pitch, use the exact fractions below in models. Round only for display.

| Part | Body height (mm) | Height with studs (mm) | Layers per full brick |
| --- | ---: | ---: | ---: |
| [Full brick](docs/brick-2x4.svg) | 40/3 = 13⅓ | ≈ 15.53 | 1 |
| [Half plate](docs/half-plate-2x4.svg) | 20/3 = 6⅔ | ≈ 8.87 | 2 |
| [Quarter plate](docs/quarter-plate-2x4.svg) | 10/3 = 3⅓ | ≈ 5.53 | 4 |

All three parts use the same stud and pocket profiles. For a [fully seated stack](docs/layer-heights.svg), add the body heights and count the 2.20 mm exposed studs once. Three quarter plates span one horizontal pitch, and three full bricks span four pitches, measured between seating faces.

## Grid and placement

For an `Nx × Nz` brick, use positive integer stud counts across the width (X) and along the length (Z). Centre the brick on X and Z with the underside at Y = 0 and positive Y pointing up. Each grid point carries one stud and one pocket.

```text
width  = 10 × Nx − 0.20
length = 10 × Nz − 0.20

x(i) = 10 × (i + 0.5 − Nx / 2)     i = 0 … Nx − 1
z(j) = 10 × (j + 0.5 − Nz / 2)     j = 0 … Nz − 1
```

Set each outer wall 0.10 mm inside the grid boundary. Keep the centre spacing unchanged. For the 2 × 4 brick, the eight centres combine X = −5, +5 with Z = −15, −5, +5, +15. For a body of height `H`, the pocket ceilings lie at Y = 2.20, the top face at Y = H and the stud tops at Y = H + 2.20.

## Fit and prototype testing

The pocket is **0.05 mm narrower** than the stud at every corresponding height. At full seating this gives 0.025 mm of horizontal interference on each side and zero nominal gap between the stud top and pocket ceiling. The 0.20 mm gap between neighbouring bodies applies only to bricks side by side.

With perfectly rigid parts, the tapered faces first touch about 0.069 mm before the bodies meet (`0.025 / tan(20°)`). Full seating requires elastic deformation. Specify manufacturing tolerances separately from this nominal interference.

ABS is the candidate material for the first prototype. Test one stud and pocket, then all eight together. Check that the bodies seat fully and measure insertion and pull-off forces. Repeat after 24 hours assembled and after repeated assembly cycles to check for loss of grip, wear or cracking. For the quarter plate, also check whether lifting a corner permanently bends the plate or cracks the area around a stud.
