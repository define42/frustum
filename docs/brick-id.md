# Frustum 64-bit brick ID

A Frustum ID is an **unsigned 64-bit integer** describing a standard brick. It stores the footprint, body height, optional sRGB color and six independent material properties. Readers accept only format **`0x6`**.

**`0x6F700FFFFFFF2061`** describes a **2 × 4 Full** brick in **crystal glass**. Its roughness is 0.02 and its refractive index is 1.65. Both transmission and opacity are 1. The surface keeps its reflections while letting light through.

[Bit layout](#bit-layout) · [Shape](#shape) · [Color](#color) · [Material properties](#material-properties) · [Encoding](#encoding) · [Decoding](#decoding-and-validation) · [Storage](#storage-and-interchange) · [Test vectors](#test-vectors)

![Four 16-bit rows showing the fields of the 2 × 4 Full crystal glass brick](brick-id-layout.svg)

## Reading an ID by hand

Read the eight bytes from left to right, most significant first. Each hexadecimal digit holds four bits.

| Bytes | Example | Meaning |
| --- | --- | --- |
| 0 | `6F` | Format 6 and opacity 15 |
| 1 | `70` | Refractive index code 7 and emission 0 |
| 2 | `0F` | Metalness 0 and transmission 15 |
| 3–5 | `FF FF FF` | White, sRGB (255, 255, 255) |
| 6–7 | `20 61` | Roughness code 2, explicit color, Full height and two stud counts |

Break the last two bytes into groups of 4, 1, 1, 5 and 5 bits.

```text
0x2061 = 0010        0            0        00011   00001
         roughness   color flag   height   Z − 1   X − 1
```

The two zero flags mean explicit color and Full height. Add one to each stored count, then report X first. That gives **2 × 4**. Setting bit 10 changes the last two bytes to `24 61` and makes the brick Quad. Changing the first digit of `2061` from `2` to `5` increases roughness from 0.02 to 0.12 while preserving every other property.

## Bit layout

Bit 63 is the most significant bit. Bit 0 is the least significant bit. Both ends of every range are included. To extract a field, compute `(id & mask) >> shift` using an unsigned integer.

| Bits | Width | Field | Mask | Shift | Allowed stored value |
| --- | ---: | --- | --- | ---: | --- |
| 63–60 | 4 | Format tag | `0xF000000000000000` | 60 | `0x6` |
| 59–56 | 4 | Opacity | `0x0F00000000000000` | 56 | 0–15 |
| 55–52 | 4 | Refractive index code | `0x00F0000000000000` | 52 | `0x0`–`0xA` |
| 51–48 | 4 | Emission | `0x000F000000000000` | 48 | 0–15 |
| 47–44 | 4 | Metalness | `0x0000F00000000000` | 44 | 0–15 |
| 43–40 | 4 | Transmission | `0x00000F0000000000` | 40 | 0–15 |
| 39–32 | 8 | Red | `0x000000FF00000000` | 32 | 0–255 |
| 31–24 | 8 | Green | `0x00000000FF000000` | 24 | 0–255 |
| 23–16 | 8 | Blue | `0x0000000000FF0000` | 16 | 0–255 |
| 15–12 | 4 | Roughness | `0x000000000000F000` | 12 | 0–15 |
| 11 | 1 | Unspecified color | `0x0000000000000800` | 11 | 0 = explicit, 1 = omitted |
| 10 | 1 | Body height | `0x0000000000000400` | 10 | 0 = Full, 1 = Quad |
| 9–5 | 5 | Studs along Z minus one | `0x00000000000003E0` | 5 | 0–31 |
| 4–0 | 5 | Studs along X minus one | `0x000000000000001F` | 0 | 0–31 |

All 64 bits are assigned. The IOR field reserves codes `0xB` through `0xF`.

## Shape

Each axis accepts **1 through 32 whole studs**. Subtracting one lets five bits encode all 32 counts. A stored 0 means one stud and a stored 31 means 32 studs. Both heights support every footprint, including 1 × 1 and 32 × 32, for **2,048 ordered shapes**.

| Height | Bit 10 | Body height | Overall height with studs | Fully seated layers per Full |
| --- | ---: | ---: | ---: | ---: |
| Full | 0 | 40/3 mm | ≈ 15.53 mm | 1 |
| Quad | 1 | 10/3 mm | ≈ 5.53 mm | 4 |

The [brick specification](../SPEC.md#grid-and-placement) supplies the fixed geometry. On the 10 mm grid, the width is `10 × studsX − 0.20` mm and the length is `10 × studsZ − 0.20` mm. The Full body has a 4:3 height-to-pitch ratio. Four fully seated Quads match one Full, with only the exposed studs adding 2.20 mm. Custom pitch, taper, pocket dimensions and tolerances have no fields in the ID.

X and Z are **local axes**. A 2 × 4 and a 4 × 2 have different IDs. Rotating a mesh in a scene leaves its local axes and ID unchanged. Identical copies share the same ID. Store quantity, position, rotation and individual copy identity separately.

## Color

The three color bytes store 24-bit sRGB in `RRGGBB` order. Bit 11 distinguishes an omitted color from black.

| Bit 11 | RGB bytes | Interpretation |
| ---: | --- | --- |
| 0 | `00 00 00` through `FF FF FF` | Explicit color. Zero means black. |
| 1 | Exactly `00 00 00` | Unspecified color. The renderer chooses a fallback. |
| 1 | Any nonzero byte | Invalid ID. |

The [Three.js mesh helper](../src/brick-mesh.mjs) uses `#D92323` as its default fallback. Changing the fallback leaves the ID unchanged. Either color mode works with every valid combination of material codes.

## Material properties

Each property has its own four-bit field. Pass the integer codes below to `encodeBrickId`. The renderer converts them to decimal values for `MeshPhysicalMaterial`. A material sample such as gold or glass sets several fields at once. The ID stores only the resulting codes and color alongside the shape and tag.

| Option | Codes | Default code | Three.js property | Rendering value |
| --- | --- | ---: | --- | --- |
| `roughness` | 0–15 | 8 | `roughness` | [Lookup](#roughness), default 0.25 |
| `metalness` | 0–15 | 0 | `metalness` | Code divided by 15 |
| `transmission` | 0–15 | 0 | `transmission` | Code divided by 15 |
| `iorCode` | 0–10 | 4 | `ior` | [Lookup](#refractive-index), default 1.50 |
| `opacity` | 0–15 | 15 | `opacity` | Code divided by 15 |
| `emission` | 0–15 | 0 | `emissiveIntensity` | Twice the code divided by 15 |

The [ID module](../src/brick-id.mjs) exports the default codes as `MATERIAL_DEFAULTS`.

### Roughness

Lower roughness gives sharper reflections and clearer transmitted images. Higher roughness softens reflections and can make glass look frosted. The frozen array `ROUGHNESS_VALUES` uses smaller steps near the mirror end.

| Code | Roughness | Code | Roughness |
| --- | ---: | --- | ---: |
| `0x0` | 0.00 | `0x8` | 0.25 |
| `0x1` | 0.01 | `0x9` | 0.30 |
| `0x2` | 0.02 | `0xA` | 0.35 |
| `0x3` | 0.05 | `0xB` | 0.40 |
| `0x4` | 0.08 | `0xC` | 0.50 |
| `0x5` | 0.12 | `0xD` | 0.65 |
| `0x6` | 0.15 | `0xE` | 0.80 |
| `0x7` | 0.20 | `0xF` | 1.00 |

### Metalness and emission

Use metalness 0 for plastic and glass, or 15 for metals such as gold and aluminium. Intermediate codes blend the two responses. Emission 0 adds no light to the surface. Code 15 gives an emissive intensity of 2 in the brick’s color.

### Opacity and transmission

Opacity sets surface alpha. Code 0 hides the brick, 10 gives two-thirds opacity and 15 gives full opacity. Transmission controls how much light can pass through the material. For clear glass, use **opacity 15, transmission 15 and metalness 0**. Lower opacity to fade the surface, including its reflections.

### Refractive index

The index of refraction (IOR) influences reflections and how light bends at a surface. The third hexadecimal digit after `0x` holds `iorCode`. The frozen array `IOR_VALUES` maps codes to these rendering values.

| Code | Array value | Interpretation |
| --- | ---: | --- |
| `0x0` | `null` | Unspecified, renders at 1.50 |
| `0x1` | 1.00 | Air |
| `0x2` | 1.33 | Water |
| `0x3` | 1.49 | Acrylic |
| `0x4` | 1.50 | Glass, encoder default |
| `0x5` | 1.52 | Crown glass |
| `0x6` | 1.59 | Polycarbonate |
| `0x7` | 1.65 | Crystal glass |
| `0x8` | 1.77 | Sapphire |
| `0x9` | 2.00 | High-index glass |
| `0xA` | 2.33 | Highest encoded IOR |
| `0xB`–`0xF` | — | Reserved, reject on read and write |

Codes 0 and 4 render at the same index. Preserve the exact code when decoding and re-encoding. For example, `0x6F000FFFFFFF2061` leaves IOR unspecified, while `0x6F400FFFFFFF2061` explicitly requests 1.50. Changing just the IOR code to 7 gives the crystal example.

Brick Studio stores all six codes in the ID for standard geometry. Use **Export → Settings** to save custom geometry or rendering overrides as JSON.

## Encoding

Use unsigned 64-bit operands before shifting. Validate the original values before packing so an out-of-range value cannot overwrite another field.

1. Require integer `studsX` and `studsZ` in 1–32. Set `isQuad` to 0 for `'full'` (the default) or 1 for `'quad'`. Reject other heights.
2. Fill omitted options from the [material table](#material-properties). Reject unknown keys, noninteger codes and codes outside their ranges.
3. For an explicit color, set `unspecified = 0` and `rgb = (red << 16) | (green << 8) | blue` using three bytes. For an omitted color, set `unspecified = 1` and `rgb = 0`.
4. Combine the fields with bitwise OR.

```text
shape = (isQuad << 10) | ((studsZ - 1) << 5) | (studsX - 1)
id    = (6 << 60) | (opacity << 56) | (iorCode << 52) | (emission << 48)
        | (metalness << 44) | (transmission << 40) | (rgb << 16)
        | (roughness << 12) | (unspecified << 11) | shape
```

For the crystal brick, `shape = 0x0060 | 0x0001 = 0x0061`. Roughness code 2 adds `0x2000`. Combining the material fields, white color and shape gives `0x6F700FFFFFFF2061`.

## Decoding and validation

Reject an invalid ID before using any part of it. Use logical right shifts and preserve each stored material code, including zero.

```text
require an integer id with 0 <= id <= 0xFFFFFFFFFFFFFFFF
require (id >> 60) == 6

opacity      = (id >> 56) & 0xF
iorCode      = (id >> 52) & 0xF
emission     = (id >> 48) & 0xF
metalness    = (id >> 44) & 0xF
transmission = (id >> 40) & 0xF
rgb          = (id >> 16) & 0xFFFFFF
roughness    = (id >> 12) & 0xF
unspecified  = (id >> 11) & 1
isQuad       = (id >> 10) & 1
studsZ       = ((id >> 5) & 31) + 1
studsX       = (id & 31) + 1

require iorCode <= 10
require unspecified == 0 or rgb == 0
height = "quad" if isQuad == 1 else "full"
```

Return `studsX`, `studsZ`, `height` and all six material codes. Include the numeric `color = rgb` only when `unspecified == 0`. Both count fields always decode to valid counts. Reject every format tag other than `0x6`. Replacing the leading digit of an older ID would change the meaning of its fields.

## Storage and interchange

- **Binary** uses exactly eight bytes, most significant byte first (big-endian). The example bytes are `6F 70 0F FF FF FF 20 61`.
- **Text** uses `0x` followed by exactly 16 hexadecimal digits. Write uppercase digits and keep leading zeros in each field. The JavaScript parser accepts either case for the prefix and digits. Spaces, separators and signs are invalid.
- **JSON** uses a string, for example `{"brickId":"0x6F700FFFFFFF2061"}`. JavaScript `Number` can lose the low bits. Use `BigInt` for arithmetic.

### JavaScript example

Run this ES module from the repository root. The [ID module](../src/brick-id.mjs) has no Three.js dependency.

```js
import {
  IOR_VALUES, ROUGHNESS_VALUES, encodeBrickId, decodeBrickId, formatBrickId, parseBrickId,
} from './src/brick-id.mjs';

const id = encodeBrickId(2, 4, 'full', '#FFFFFF', {
  roughness: 2, metalness: 0, transmission: 15,
  iorCode: 7, opacity: 15, emission: 0,
});
const json = JSON.stringify({ brickId: formatBrickId(id) });
const restored = parseBrickId(JSON.parse(json).brickId);

const wire = new DataView(new ArrayBuffer(8));
wire.setBigUint64(0, restored, false);
const part = decodeBrickId(wire.getBigUint64(0, false));
// { studsX: 2, studsZ: 4, height: 'full', color: 0xffffff,
//   roughness: 2, metalness: 0, transmission: 15, iorCode: 7, opacity: 15, emission: 0 }

const roughness = ROUGHNESS_VALUES[part.roughness]; // 0.02
const ior = IOR_VALUES[part.iorCode] ?? 1.50;       // 1.65
const color = part.color ?? 0xd92323;               // preserves explicit black
```

The encoder accepts a color as an integer from `0` through `0xFFFFFF`, a six-digit `'#RRGGBB'` string, or `undefined` for an omitted color. The fifth argument accepts only the six option keys shown above.

## Test vectors

The six material columns contain decimal codes. Each row gives the same part in both heights. The two IDs differ only in bit 10 (`0x0400`).

| X × Z | sRGB | Roughness | Metalness | Transmission | IOR code | Opacity | Emission | Full | Quad |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| 1 × 1 | Omitted | 8 | 0 | 0 | 4 | 15 | 0 | `0x6F40000000008800` | `0x6F40000000008C00` |
| 1 × 1 | `#000000` | 8 | 0 | 0 | 4 | 15 | 0 | `0x6F40000000008000` | `0x6F40000000008400` |
| 2 × 4 | `#D92323` | 8 | 0 | 0 | 4 | 15 | 0 | `0x6F4000D923238061` | `0x6F4000D923238461` |
| 2 × 4 | `#FFD700` | 7 | 15 | 0 | 4 | 15 | 0 | `0x6F40F0FFD7007061` | `0x6F40F0FFD7007461` |
| 2 × 4 | `#C0C0C0` | 10 | 15 | 0 | 4 | 15 | 0 | `0x6F40F0C0C0C0A061` | `0x6F40F0C0C0C0A461` |
| 2 × 4 | `#FFFFFF` | 5 | 0 | 15 | 4 | 15 | 0 | `0x6F400FFFFFFF5061` | `0x6F400FFFFFFF5461` |
| 2 × 4 | `#FFFFFF` | 2 | 0 | 15 | 7 | 15 | 0 | `0x6F700FFFFFFF2061` | `0x6F700FFFFFFF2461` |
| 2 × 4 | `#FFFFFF` | 2 | 0 | 15 | 0 | 15 | 0 | `0x6F000FFFFFFF2061` | `0x6F000FFFFFFF2461` |
| 2 × 4 | `#FFFFFF` | 2 | 0 | 15 | 4 | 15 | 0 | `0x6F400FFFFFFF2061` | `0x6F400FFFFFFF2461` |
| 4 × 2 | `#00AB4D` | 11 | 3 | 7 | 9 | 10 | 5 | `0x6A953700AB4DB023` | `0x6A953700AB4DB423` |
| 32 × 32 | `#FFFFFF` | 15 | 15 | 15 | 10 | 15 | 15 | `0x6FAFFFFFFFFFF3FF` | `0x6FAFFFFFFFFFF7FF` |
| 1 × 1 | `#000000` | 0 | 0 | 0 | 0 | 0 | 0 | `0x6000000000000000` | `0x6000000000000400` |
| 32 × 32 | Omitted | 15 | 0 | 0 | 10 | 15 | 0 | `0x6FA000000000FBFF` | `0x6FA000000000FFFF` |

### Invalid inputs

| Input | Reason to reject |
| --- | --- |
| `0x0000000000000000` | Format tag is zero. |
| `0x5F701FFFFFFF0061` | Older format tag. |
| `0x6FB00FFFFFFF2061` | IOR code `0xB` is reserved. |
| `0x6FF00FFFFFFF2061` | IOR code `0xF` is reserved. |
| `0x6F40000000018800` | Color is omitted but the blue byte is nonzero. |
| `0x6F40` | Text contains fewer than 16 hexadecimal digits. |

Run `node --test` from the repository root after installing dependencies to check the [ID codec](../test/brick-id.test.mjs), [material behavior](../test/brick-mesh.test.mjs) and [brick heights](../test/heights.test.mjs).
