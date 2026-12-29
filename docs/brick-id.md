# Frustum 64-bit brick ID

A Frustum ID is an **unsigned 64-bit integer** that describes one rectangular brick design. It stores two stud counts, body height, optional color, finish and a surface modifier. The only valid format tag is **`0x4`**.

For example, **`0x40007CD923230461`** describes a **2 × 4 Quad** in **`#D92323`**, with the **Glow** finish at **12 out of 15**.

[Bit layout](#bit-layout) · [Shape](#shape) · [Color](#color) · [Finishes](#finish-codes) · [Encoding](#encoding) · [Decoding](#decoding-and-validation) · [Examples](#test-vectors)

![Four 16-bit rows showing where each field sits in the ID of the red 2 × 4 Quad](brick-id-layout.svg)

## Reading an ID by hand

Read from left to right, most significant byte first. Spaces here separate the fields for display.

```text
40 00    7C          D9 23 23    04 61
header   material    sRGB        shape
```

| Bytes | Meaning | Example |
| --- | --- | --- |
| 0–1 | Format, reserved bits and color flag | `40 00` selects format 4 and an explicit color. |
| 2 | Finish in the high four bits, modifier in the low four | `7C` gives Glow (`7`) and level 12 (`C`). |
| 3–5 | Red, green, blue | `D9 23 23` gives sRGB (217, 35, 35). |
| 6–7 | Reserved bits, height, Z count and X count | `04 61` gives Quad, four studs along Z and two along X. |

The last two bytes are easiest to read in binary. Split them into groups of 5, 1, 5 and 5 bits.

```text
0x0461 = 00000   1      00011   00001
         zero    Quad   Z − 1   X − 1
```

The two stored counts are 3 and 1. Add one to each, then report X first. That gives **2 × 4**. Clearing just the height bit changes the last two bytes to `00 61` and makes the brick Full.

## Bit layout

Bit 63 is the most significant bit. Bit 0 is the least significant bit. Both ends of every range are included. To extract a field, compute `(id & mask) >> shift` using an unsigned integer.

| Bits | Width | Field | Mask | Shift | Allowed stored value |
| --- | ---: | --- | --- | ---: | --- |
| 63–60 | 4 | Format tag | `0xF000000000000000` | 60 | `0x4` |
| 59–49 | 11 | Reserved | `0x0FFE000000000000` | 49 | 0 |
| 48 | 1 | Unspecified color | `0x0001000000000000` | 48 | 0 = explicit, 1 = omitted |
| 47–44 | 4 | Finish / Material Type | `0x0000F00000000000` | 44 | `0x00`–`0x08` |
| 43–40 | 4 | Surface Modifier | `0x00000F0000000000` | 40 | 0–15 |
| 39–32 | 8 | Red | `0x000000FF00000000` | 32 | 0–255 |
| 31–24 | 8 | Green | `0x00000000FF000000` | 24 | 0–255 |
| 23–16 | 8 | Blue | `0x0000000000FF0000` | 16 | 0–255 |
| 15–11 | 5 | Reserved | `0x000000000000F800` | 11 | 0 |
| 10 | 1 | Body height | `0x0000000000000400` | 10 | 0 = Full, 1 = Quad |
| 9–5 | 5 | Studs along Z minus one | `0x00000000000003E0` | 5 | 0–31 |
| 4–0 | 5 | Studs along X minus one | `0x000000000000001F` | 0 | 0–31 |

The two reserved ranges total 16 bits. Writers must clear them. Readers must reject IDs with any reserved bit set.

## Shape

Each axis accepts **1 through 32 whole studs**. Subtracting one lets five bits encode all 32 counts. A stored 0 means one stud and a stored 31 means 32 studs. Both heights support every footprint, including 1 × 1 and 32 × 32, for **2,048 ordered shapes**.

| Height | Bit 10 | Body height | Overall height with studs | Fully seated layers per Full |
| --- | ---: | ---: | ---: | ---: |
| Full | 0 | 40/3 mm | ≈ 15.53 mm | 1 |
| Quad | 1 | 10/3 mm | ≈ 5.53 mm | 4 |

The [brick specification](../SPEC.md#grid-and-placement) supplies the fixed geometry. On the 10 mm grid, the width is `10 × studsX − 0.20` mm and the length is `10 × studsZ − 0.20` mm. The Full body has a 4:3 height-to-pitch ratio. Four fully seated Quads match one Full, with only the exposed studs adding 2.20 mm. Custom pitch, taper, pocket dimensions and tolerances have no fields in the ID.

X and Z are **local axes**. A 2 × 4 and a 4 × 2 have different IDs. Rotating a mesh in a scene leaves its local axes and ID unchanged. Identical copies share the same ID. Store quantity, position, rotation and individual copy identity separately.

## Color

The three color bytes store 24-bit sRGB in `RRGGBB` order, with 16,777,216 possible colors. The first two bytes of a valid ID can take only two values.

| First two bytes | Bit 48 | RGB bytes | Interpretation |
| --- | ---: | --- | --- |
| `40 00` | 0 | `00 00 00` through `FF FF FF` | Explicit color. Zero means black. |
| `40 01` | 1 | Exactly `00 00 00` | Unspecified color. The renderer chooses a fallback. |

The [Three.js mesh helper](../src/brick-mesh.mjs) uses `#D92323` as its default fallback. Changing the fallback leaves the ID unchanged. Transparency comes from the finish. There is no alpha byte.

## Finish codes

The upper four bits of byte 2 select exactly one finish. The two-digit codes below match the exported [`Finish` enum](../src/brick-id.mjs). Only the low four bits of each code are stored.

| Code | Finish | Surface Modifier | Reference appearance |
| --- | --- | --- | --- |
| `0x00` | Solid | Unused | Opaque plastic |
| `0x01` | Transparent | Unused | Tinted plastic with 50% opacity |
| `0x02` | Chrome | Unused | Smooth, highly reflective metal |
| `0x03` | Pearl | Unused | Iridescent clear coating |
| `0x04` | Metallic | Unused | Metal with broad reflections |
| `0x05` | Satin | Roughness | Smooth through matte |
| `0x06` | Glitter | Fleck density | Reflective flecks |
| `0x07` | Glow | Luminance | Emission in the brick color |
| `0x08` | Rubber | Unused | Rough, matte surface |

Codes `0x09` through `0x0F` are reserved and invalid. The appearance column describes the reference renderer. For example, the renderer assigns 50% opacity to Transparent. Only the finish code occupies bits 47–44.

### Surface Modifier

The lower four bits of byte 2 hold one integer `m` from **0 to 15**. Read the finish before interpreting this value.

| Finish | Meaning of `m` | 0 | 12 | 15 |
| --- | --- | --- | --- | --- |
| Satin | Roughness `m / 15` | Smooth | 0.8 | Matte |
| Glitter | Fleck mask coverage `m%` | No flecks | 12% | 15% |
| Glow | Relative luminance `m / 15` | Off | 80% | 100% |

- **Satin** becomes matte at level 15. Matte has no separate finish code.
- **Glitter** uses a 40 × 40 texture mask in the reference renderer. Each step adds 16 occupied pixels while keeping existing flecks in place.
- **Glow** is the only emitting finish. The renderer applies the level to the selected color. Black emits no light. A visible halo depends on the renderer's bloom settings.

For the other six finishes, use 0 when creating a part. All 16 values are valid and must survive a round trip. A reader must preserve the stored value even if the renderer ignores it. Two different IDs can therefore look identical.

## Encoding

Use unsigned 64-bit operands before shifting. Check the original input ranges before subtracting or shifting. Truncation would let invalid inputs alias valid parts.

1. Require integer `studsX` and `studsZ` in 1–32. Choose Full or Quad. The default is Full.
2. Require an integer finish in 0–8 and an integer modifier in 0–15. The defaults are Solid and 0.
3. For an explicit color, use `unspecified = 0` and pack the three bytes as `rgb`. For an omitted color, use `unspecified = 1` and `rgb = 0`.
4. Combine the fields with bitwise OR. No reserved bit is set.

```text
rgb      = (red << 16) | (green << 8) | blue       // explicit color
shape    = (isQuad << 10) | ((studsZ - 1) << 5) | (studsX - 1)
material = (finish << 4) | surfaceModifier
id       = (4 << 60) | (unspecified << 48) | (material << 40)
           | (rgb << 16) | shape
```

For the worked example, `shape = 0x0400 | 0x0060 | 0x0001 = 0x0461`. The material byte is `(7 << 4) | 12 = 0x7C`. Combining the header, material, color and shape gives `0x40007CD923230461`.

## Decoding and validation

Reject an invalid ID before using any part of it. The single mask comparison below checks the tag and both reserved ranges. Logical right shifts fill with zeros.

```text
require an integer id with 0 <= id <= 0xFFFFFFFFFFFFFFFF
require (id & 0xFFFE00000000F800) == 0x4000000000000000

unspecified     = (id >> 48) & 1
finish          = (id >> 44) & 0xF
surfaceModifier = (id >> 40) & 0xF
rgb             = (id >> 16) & 0xFFFFFF
isQuad          = (id >> 10) & 1
studsZ          = ((id >> 5) & 31) + 1
studsX          = (id & 31) + 1

require finish <= 8
require unspecified == 0 or rgb == 0
height = "quad" if isQuad == 1 else "full"
if unspecified == 0, return color = rgb
otherwise omit the color field
```

The format accepts only tag `0x4`. Never reinterpret another tag by changing its first digit. Both five-bit count fields always decode to valid counts.

## Storage and interchange

- **Binary** uses exactly eight bytes, most significant byte first (big-endian). The example bytes are `40 00 7C D9 23 23 04 61`.
- **Text** uses `0x` followed by exactly 16 hexadecimal digits. Write uppercase digits and keep leading zeros in each field. The JavaScript parser accepts either case for the prefix and digits. Spaces, separators and signs are invalid.
- **JSON** uses a string, for example `{"brickId":"0x40007CD923230461"}`. JavaScript `Number` can lose the low bits. Use `BigInt` for arithmetic and the text representation for JSON.

### JavaScript example

Run this ES module from the repository root. The [ID module](../src/brick-id.mjs) has no Three.js dependency.

```js
import { Finish, encodeBrickId, decodeBrickId, formatBrickId, parseBrickId } from './src/brick-id.mjs';

const id = encodeBrickId(2, 4, 'quad', '#D92323', {
  finish: Finish.Glow,
  surfaceModifier: 12,
});

const json = JSON.stringify({ brickId: formatBrickId(id) });
const restored = parseBrickId(JSON.parse(json).brickId);

const wire = new DataView(new ArrayBuffer(8));
wire.setBigUint64(0, restored, false);
const part = decodeBrickId(wire.getBigUint64(0, false));
// { studsX: 2, studsZ: 4, height: 'quad', finish: 7, surfaceModifier: 12, color: 0xd92323 }
```

The encoder accepts a color as an integer from `0` through `0xFFFFFF`, a six-digit `'#RRGGBB'` string, or `undefined`. Its options object accepts only `finish` and `surfaceModifier`. The decoder returns a numeric color when specified and omits the property otherwise. Use `part.color ?? fallback` to preserve explicit black.

## Test vectors

Use these cases to verify a second implementation. A valid ID must decode to the listed values and encode back to exactly the same eight bytes.

| ID | X × Z | Height | Color | Finish | Modifier |
| --- | --- | --- | --- | --- | ---: |
| `0x4000000000000000` | 1 × 1 | Full | `#000000` | Solid | 0 |
| `0x4001000000000000` | 1 × 1 | Full | Omitted | Solid | 0 |
| `0x4001000000000061` | 2 × 4 | Full | Omitted | Solid | 0 |
| `0x4001000000000023` | 4 × 2 | Full | Omitted | Solid | 0 |
| `0x4000100080FF03E0` | 1 × 32 | Full | `#0080FF` | Transparent | 0 |
| `0x400020000000041F` | 32 × 1 | Quad | `#000000` | Chrome | 0 |
| `0x4001300000000082` | 3 × 5 | Full | Omitted | Pearl | 0 |
| `0x400040D923230461` | 2 × 4 | Quad | `#D92323` | Metallic | 0 |
| `0x40005FD923230461` | 2 × 4 | Quad | `#D92323` | Satin | 15 |
| `0x40006CD923230461` | 2 × 4 | Quad | `#D92323` | Glitter | 12 |
| `0x40007CD923230461` | 2 × 4 | Quad | `#D92323` | Glow | 12 |
| `0x40007FFFFFFF07FF` | 32 × 32 | Quad | `#FFFFFF` | Glow | 15 |
| `0x400080FFFFFF07FF` | 32 × 32 | Quad | `#FFFFFF` | Rubber | 0 |
| `0x4000050000000061` | 2 × 4 | Full | `#000000` | Solid | 5 |

### Invalid inputs

| Input | Reason to reject |
| --- | --- |
| `0x0000000000000000` | Format tag is zero. |
| `0x30004CD923230461` | Format tag differs from `0x4`. |
| `0x4002000000000000` | Reserved bit 49 is set. |
| `0x4000000000000800` | Reserved bit 11 is set. |
| `0x4000900000000000` | Finish code `0x09` is reserved. |
| `0x4001000000010000` | Color is omitted but the blue byte is nonzero. |
| `0x4000` | Text contains fewer than 16 hexadecimal digits. |

Run `node --test` from the repository root after installing Three.js to check the [ID codec](../test/brick-id.test.mjs), [material behavior](../test/brick-mesh.test.mjs) and [brick heights](../test/heights.test.mjs).
