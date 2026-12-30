# Frustum 64-bit brick ID

A Frustum ID is an **unsigned 64-bit integer** describing a brick. It stores the shape type, footprint, body height, direction, 18-bit sRGB color and six independent material properties. The [Door](#door-ids) uses the X field for its design and the Z field for its handle color. The [Minifigure](#minifigure-ids) uses the footprint and height bits for hair and posture. Readers accept only format **`0x1`**.

**`0x17600703FFFF2061`** describes a **2 × 4 Full** brick in **crystal glass**. Its roughness is 0.02 and its refractive index is 1.65. Both transmission and opacity are 1. The surface keeps its reflections while letting light through.

[Bit layout](#bit-layout) · [Shape](#shape) · [Door IDs](#door-ids) · [Minifigure IDs](#minifigure-ids) · [Direction](#direction) · [Color](#color) · [Material properties](#material-properties) · [Encoding](#encoding) · [Decoding](#decoding-and-validation) · [Storage](#storage-and-interchange) · [Test vectors](#test-vectors)

![Four 16-bit rows showing the fields of the 2 × 4 Full crystal glass brick](brick-id-layout.svg)

## Reading an ID by hand

Read the eight bytes from left to right, most significant first. Each hexadecimal digit holds four bits.

| Bytes | Example | Meaning |
| --- | --- | --- |
| 0 | `17` | Format 1 and opacity 7 |
| 1 | `60` | Refractive index code 6 and emission 0 |
| 2 | `07` | Direction 0, metalness 0 and transmission 7 |
| 3–5 | `03 FF FF` | Rectangular shape type 0 and white, RGB666 (63, 63, 63) |
| 6–7 | `20 61` | Roughness code 2, bit 11 clear, Full height and two stud counts |

Opacity, refractive index, emission and transmission each use the lower three bits of one hexadecimal digit. Their high bits must be zero. The first digit of byte 2 equals `2 × direction + metalness`. For example, the 2 × 4 Full gold brick (`0x17301003FD407061`) has byte `10`. Turning it 90° clockwise changes that byte to `30` and leaves metalness and transmission unchanged.

Read bytes 3–5 as four six-bit fields. The shape type occupies the first six bits. The remaining 18 bits store the three color channels.

```text
0x03FFFF = 000000   111111   111111   111111
           type     red      green    blue
```

Break the last two bytes into groups of 4, 1, 1, 5 and 5 bits.

```text
0x2061 = 0010        0            0        00011   00001
         roughness   reserved     height   Z − 1   X − 1
```

Bit 11 is reserved and must be zero. Bit 10 is zero for Full height. Add one to each stored count, then report X first. That gives **2 × 4**. Setting bit 10 changes the last two bytes to `24 61` and makes the brick Quad. Changing the first digit of `2061` from `2` to `5` increases roughness from 0.02 to 0.12 while preserving every other property.

## Bit layout

Bit 63 is the most significant bit. Bit 0 is the least significant bit. Both ends of every range are included. To extract a field, compute `(id & mask) >> shift` using an unsigned integer.

| Bits | Width | Field | Mask | Shift | Allowed stored value |
| --- | ---: | --- | --- | ---: | --- |
| 63–60 | 4 | Format tag | `0xF000000000000000` | 60 | `0x1` |
| 59 | 1 | Reserved for future use | `0x0800000000000000` | 59 | 0 |
| 58–56 | 3 | Opacity | `0x0700000000000000` | 56 | 0–7 |
| 55 | 1 | Reserved for future use | `0x0080000000000000` | 55 | 0 |
| 54–52 | 3 | Refractive index code | `0x0070000000000000` | 52 | 0–7 |
| 51 | 1 | Reserved for future use | `0x0008000000000000` | 51 | 0 |
| 50–48 | 3 | Emission | `0x0007000000000000` | 48 | 0–7 |
| 47 | 1 | Reserved for future use | `0x0000800000000000` | 47 | 0 |
| 46–45 | 2 | Direction | `0x0000600000000000` | 45 | 0–3 |
| 44 | 1 | Metalness | `0x0000100000000000` | 44 | 0 = non-metal, 1 = metal |
| 43 | 1 | Reserved for future use | `0x0000080000000000` | 43 | 0 |
| 42–40 | 3 | Transmission | `0x0000070000000000` | 40 | 0–7 |
| 39–34 | 6 | Shape type | `0x000000FC00000000` | 34 | 0–63 |
| 33–28 | 6 | Red | `0x00000003F0000000` | 28 | 0–63 |
| 27–22 | 6 | Green | `0x000000000FC00000` | 22 | 0–63 |
| 21–16 | 6 | Blue | `0x00000000003F0000` | 16 | 0–63 |
| 15–12 | 4 | Roughness | `0x000000000000F000` | 12 | 0–15 |
| 11 | 1 | Reserved for future use | `0x0000000000000800` | 11 | 0 |
| 10 | 1 | Body height or [posture](#minifigure-ids) | `0x0000000000000400` | 10 | 0 = Full, 1 = Quad |
| 9–5 | 5 | Grid cells along Z minus one, door handle color or hair shade | `0x00000000000003E0` | 5 | 0–31 |
| 4–0 | 5 | Grid cells along X minus one, door design or hairstyle | `0x000000000000001F` | 0 | 0–31 |

Six bits are reserved for future use (59, 55, 51, 47, 43 and 11). Writers must clear them all. Readers must reject any ID where `(id & 0x0888880000000800) != 0`.

## Shape

Read the six-bit `shapeType` field before interpreting bits 10–0. The encoder defaults to 0. The decoder returns every code from 0 to 63 unchanged.

| Type | Geometry | Three.js behavior |
| --- | --- | --- |
| 0 (`RECTANGULAR`) | Brick, flat top with studs in every cell | `createBrickMesh` builds a rectangular brick. |
| 1 (`SLOPE`) | [Slope](../SPEC.md#slope), smooth slope toward local −Z | `createBrickMesh` builds the sloped part. |
| 2 (`INNER_CORNER`) | [Inner Corner](../SPEC.md#inner-corner), two faces meeting in a concave valley | `createBrickMesh` builds the corner. |
| 3 (`TILE`) | [Tile](../SPEC.md#tile), flat top without studs | `createBrickMesh` builds the tile. |
| 4 (`CONVEX_CORNER`) | [Convex Corner](../SPEC.md#convex-corner), two faces meeting along a diagonal ridge | `createBrickMesh` builds the corner. |
| 5 (`INVERTED_SLOPE`) | [Inverted Slope](../SPEC.md#inverted-slope), sloping underside and solid studs on a flat top | `createBrickMesh` builds the inverted slope. |
| 6 (`CONVEX_INVERTED_SLOPE`) | [Convex Inverted Slope](../SPEC.md#convex-inverted-slope), two sloping underside faces and a fully studded top | `createBrickMesh` builds the convex inverted slope. |
| 7 (`INVERTED_INNER_CORNER`) | [Inverted Inner Corner](../SPEC.md#inverted-inner-corner), a fully studded top and an L-shaped base | `createBrickMesh` builds the inverted inner corner. |
| 8 (`RIDGE_TILE`) | [Ridge Tile](../SPEC.md#ridge-tile), two studless faces meeting at a centred crest | `createBrickMesh` builds the ridge tile. |
| 9 (`ROUND_BRICK`) | [Round Brick](../SPEC.md#round-brick), circular or elliptical with square connectors | `createBrickMesh` builds the round brick. |
| 10 (`ARCH_BRICK`) | [Arch Brick](../SPEC.md#arch-brick), studded top above an opening along local Z | `createBrickMesh` builds the arch brick. |
| 11 (`DOOR`) | [Door](../SPEC.md#door), local 4 × 1 Full mounting grid | `createBrickMesh` builds one closed leaf for [designs 0–4](#door-ids). |
| 42 (`MINIFIGURE`) | [Minifigure](../SPEC.md#minifigure), local 2 × 1 Full foot grid | `createBrickMesh(id, figure)` accepts optional pose and colour settings. |
| 12–41, 43–63 | Unassigned for future shapes | `createBrickMesh` throws `RangeError`. |

Brick Studio renders and exports all thirteen shapes in all four directions. For unassigned types, Studio shows a rectangular placeholder and disables GLB, STL and PNG export. You can still copy the ID and save or reload settings as JSON. `createBrickMaterial` works for every type.

The fields `studsX` and `studsZ` count **grid cells** across the footprint, including cells without studs. Each axis accepts 1–32 whole cells. Subtracting one lets five bits encode all 32 counts. A stored 0 means one cell and a stored 31 means 32. Shapes 0–10 support both heights at every footprint from 1 × 1 through 32 × 32, for **2,048 size and height combinations per shape**.

| Height | Bit 10 | Body at high end | Overall with studs | Overall without studs |
| --- | ---: | ---: | ---: | ---: |
| Full | 0 | 40/3 mm | ≈ 15.53 mm | 40/3 mm |
| Quad | 1 | 10/3 mm | ≈ 5.53 mm | 10/3 mm |

For shapes 0–10 on the [10 mm grid](../SPEC.md#grid-and-placement), the width is `10 × studsX − 0.20` mm and the length is `10 × studsZ − 0.20` mm. Standard shapes 0–4 have a pocket beneath each cell. A Slope with at least two rows has `studsX` studs on the level rear row at +Z. With `studsZ = 1` the slope occupies the whole top, so the Slope has no studs.

The red **4 × 3 Full Slope** (`0x1730000762498043`) has a 25° slope, four rear studs and twelve pockets. Its Quad counterpart (`0x1730000762498443`) has a shallower slope to clear the pockets. The [Slope profile](../SPEC.md#slope) follows from the size and height.

The blue **2 × 2 Full Inner Corner** (`0x17300008056F8021`) has three studs in an L and four underside pockets. The Quad ID is `0x17300008056F8421`. On the [Inner Corner](../SPEC.md#inner-corner), studs occupy the +X column when `studsX > 1` and the +Z row when `studsZ > 1`. Count the shared stud once. A one-cell-wide or one-cell-long part has just one stud at the high end, except for 1 × 1, which has none.

The grey **2 × 4 Quad Tile** (`0x1730000E8A6A8461`) has a flat top at 3⅓ mm and eight pockets underneath. Its Full counterpart (`0x1730000E8A6A8061`) reaches 13⅓ mm. A [Tile](../SPEC.md#tile) has no top studs at any size.

The dark grey **2 × 2 Full Convex Corner** (`0x17300011861A8021`) has a diagonal ridge, one stud and four underside pockets. The Quad ID is `0x17300011861A8421`. A [Convex Corner](../SPEC.md#convex-corner) carries a single stud at (+X, +Z) when both axes exceed one cell. A one-cell-wide or one-cell-long part has no studs.

The red **2 × 2 Full Inverted Slope** (`0x1730001762498021`) has four solid studs and two rear pockets. Its Quad ID is `0x1730001762498421`. Every [Inverted Slope](../SPEC.md#inverted-slope) has the same flat top and `studsX × studsZ` solid studs as a Brick. Only the flat rear row has pockets. With `studsZ = 1` the incline spans the entire underside and there are no pockets.

The white **2 × 2 Full Convex Inverted Slope** (`0x1730001BFFFF8021`) has four solid studs and one pocket at (+X, +Z). Its Quad ID is `0x1730001BFFFF8421`. The [Convex Inverted Slope](../SPEC.md#convex-inverted-slope) has a solid stud in every cell. If either axis spans one cell, there is no pocket.

The green **2 × 2 Full Inverted Inner Corner** (`0x1730001C08D38021`) has four solid studs and three pockets in an L. Its Quad ID is `0x1730001C08D38421`. The [Inverted Inner Corner](../SPEC.md#inverted-inner-corner) places its pockets where the Inner Corner has studs.

The terracotta **3 × 3 Full Ridge Tile** (`0x17300023058A8042`) has two smooth roof faces, no studs and nine underside pockets. The Quad ID is `0x17300023058A8442`. Both versions of the [Ridge Tile](../SPEC.md#ridge-tile) place the crest halfway between the two eaves.

The blue **3 × 3 Full Round Brick** (`0x1730002497708042`) has five studs and five full pockets in a cross. Its Quad ID is `0x1730002497708442`. Both counts describe the bounding grid. The [Round Brick](../SPEC.md#round-brick) also has four partial pockets at the rim for clearance over plate studs. The footprint determines these cuts automatically.

The amber **4 × 1 Full Arch Brick** (`0x1730002B9AD48003`) has four studs and two pockets. Its Quad ID is `0x1730002B9AD48403`. Both versions of the [Arch Brick](../SPEC.md#arch-brick) have a 20 mm wide opening. The feet have pockets only when `studsX ≥ 3`.

Custom pitch, taper, pocket dimensions and tolerances have no fields in the ID. X and Z are **local axes**. A 2 × 4 and a 4 × 2 have different IDs. Store quantity, position, additional scene transforms and individual copy identity separately.

## Door IDs

[Shape 11](../SPEC.md#door) has a fixed 4 × 1 mounting grid and a 20-Quad opening. Pass `4, 1, 'full'` to the encoder. Bits 4–0 (X) store `doorDesign`. Bits 9–5 (Z, the second size field) store `handleColor`. Both are raw indices with no size offset. Bit 10 must be zero. The decoder returns both indices and the fixed dimensions. Direction, leaf color and material use the standard fields. The IDs below use the original brass handles.

| Design code | Name | Blue plastic ID at direction 0 |
| ---: | --- | --- |
| 0 | Classic | `0x1730002CA7E88000` |
| 1 | Panelled | `0x1730002CA7E88001` |
| 2 | French | `0x1730002CA7E88002` |
| 3 | Porthole | `0x1730002CA7E88003` |
| 4 | Cottage | `0x1730002CA7E88004` |

The codec preserves unassigned design codes 5–31. They have no mesh. A double entrance uses two placements with directions two quarter-turns apart. The [building plan](../crates/frustum-architecture/README.md#doors) records the swing of each leaf and any separate threshold tiles.

### Door handle colors

The 32 entries in `HANDLE_COLORS` are 24-bit sRGB values. The selected color applies to both pulls and the following details on both faces of the leaf. Code 0 gives the hardware a brass finish with a lighter gold pull face.

| Design | Additional details that match the handle |
| --- | --- |
| Classic (0) | None |
| Panelled (1) | All four raised panel borders and the mail slot |
| French (2) | All six window frames |
| Porthole (3) | The porthole ring and bottom stripe (kick plate) |
| Cottage (4) | Both arches, both lower window frames and the raised X-brace |

Window frames keep their color at every detail level. Panel centers, recessed shading, handle backplates and separate threshold tiles keep their own colors.

| Code | Color | sRGB | Code | Color | sRGB |
| ---: | --- | --- | ---: | --- | --- |
| 0 | Brass | `#FFB32E` | 16 | Red | `#CC3032` |
| 1 | Silver | `#C4CBD3` | 17 | Orange | `#ED7025` |
| 2 | Black | `#272D35` | 18 | Yellow | `#FADC28` |
| 3 | White | `#FAFAF6` | 19 | Lime | `#A2C948` |
| 4 | Steel | `#7E8C99` | 20 | Green | `#3D9457` |
| 5 | Graphite | `#515B66` | 21 | Forest | `#215F49` |
| 6 | Copper | `#B56A3D` | 22 | Teal | `#207E7D` |
| 7 | Bronze | `#815337` | 23 | Turquoise | `#4DC7C4` |
| 8 | Champagne | `#E5C49B` | 24 | Sky | `#62C3EC` |
| 9 | Rose gold | `#DA9183` | 25 | Blue | `#2475C8` |
| 10 | Pale gold | `#F6D875` | 26 | Navy | `#24455D` |
| 11 | Ivory | `#FFF1CF` | 27 | Indigo | `#51418F` |
| 12 | Oak | `#A57C55` | 28 | Purple | `#9658AD` |
| 13 | Walnut | `#633D2D` | 29 | Magenta | `#CB4F88` |
| 14 | Mahogany | `#412723` | 30 | Pink | `#F9A4BA` |
| 15 | Burgundy | `#812B3A` | 31 | Lavender | `#C4A5E6` |

For a blue French door, switching from brass to silver changes `0x1730002CA7E88002` to `0x1730002CA7E88022`. The two doors share the same dimensions, design, direction and body color.

## Minifigure IDs

[Shape 42](../SPEC.md#minifigure) has a fixed local 2 × 1 Full mounting grid. Always pass these dimensions to the encoder. Readers infer them regardless of the lowest eleven bits. The shirt uses the normal RGB666 field. Direction, finish, format and reserved bits are unchanged.

| Bits | Field | Interpretation |
| --- | --- | --- |
| 10 | Posture | 0 standing, 1 sitting. Set when both legs are at 90°. |
| 9–5 | Hair colour | Index 0–31 into `HAIR_COLORS`, default 0 (`#211C1A`). |
| 4–0 | Hairstyle | 0 short, 1 none (default), 2 swept, 3 bob, 4 bun. Codes 5–31 are unassigned. |

ID decoders preserve unknown style codes. Generating geometry requires a supported style. The palette uses the nearest colour by squared distance in 8-bit sRGB, with ties going to the lower index. The shade survives removing and restoring hair. The [JavaScript](../src/figure-settings.mjs) and [Rust](../rust/id.rs) tables use the same order.

| Red plastic shirt, direction 0, roughness 8 | Standing | Sitting |
| --- | --- | --- |
| No hair, shade 0 | `0x173000AB62498001` | `0x173000AB62498401` |
| Swept hair, shade 3 (`#663D2A`) | `0x173000AB62498062` | `0x173000AB62498462` |

An ID alone restores the standing or sitting preset. Keep `figure` in the settings or blueprint JSON for the exact joint angles and the colours of the head, sleeves, hands and trousers. For example, a waving figure and a standing one with the same shirt and hair share an ID.

## Direction

Bits 46–45 store `direction`, an integer from 0 to 3. Each step turns the brick 90° clockwise about its vertical centre axis. Look down from +Y with −Z up and +X right. The default is 0, which preserves the ID of an unturned brick.

These examples use the same local 2 × 4 Full brick in each direction. The X and Z spans are measured along the grid after the turn.

| Direction | Clockwise angle | Local −Z points toward | X × Z spans (mm) | Crystal glass ID | Gold ID |
| ---: | ---: | --- | --- | --- | --- |
| 0 | 0° | −Z | 19.80 × 39.80 | `0x17600703FFFF2061` | `0x17301003FD407061` |
| 1 | 90° | +X | 39.80 × 19.80 | `0x17602703FFFF2061` | `0x17303003FD407061` |
| 2 | 180° | +Z | 19.80 × 39.80 | `0x17604703FFFF2061` | `0x17305003FD407061` |
| 3 | 270° | −X | 39.80 × 19.80 | `0x17606703FFFF2061` | `0x17307003FD407061` |

Local −Z points toward the low edge of a Slope and the thin edge of an Inverted Slope. For the Inner Corner and Convex Corner, directions 0 through 3 put the low end of the diagonal at (−X, −Z), (+X, −Z), (+X, +Z) and (−X, +Z), respectively. The raised underside corner of the Inverted Inner Corner follows the same sequence. The high end of the Convex Corner lies diagonally opposite. For the Convex Inverted Slope, the base pocket rotates through (+X, +Z), (−X, +Z), (−X, −Z) and (+X, −Z).

The Ridge Tile crest runs along X at directions 0 and 2, and along Z at directions 1 and 3. The Arch Brick tunnel runs along Z at directions 0 and 2, and along X at directions 1 and 3. A 180° turn reverses a Slope and can look identical on a Brick, Tile, Ridge Tile, Round Brick or Arch Brick. Keep the two directions distinct when saving or loading the ID. The [mesh helper](../src/brick-mesh.mjs) `createBrickMesh(id)` applies `mesh.rotation.y = -direction * Math.PI / 2` in radians. The geometry stays in local coordinates. For the examples above, the stored counts stay 2 × 4.

Brick Studio’s **Direction** control changes the ID. The displayed size gives the X span, Z span and height after the turn. Orbiting the camera leaves the ID and size unchanged. GLB stores the turn as a node rotation with +Y up. STL applies it to the vertex positions before converting to +Z up. PNG captures the current preview.

## Color

Every brick requires a color. The ID stores **RGB666** in bits 33–16. Zero means black. Each sRGB channel has 64 levels, giving 262,144 explicit colors. The public API accepts the familiar 24-bit sRGB integer or `'#RRGGBB'` string. To convert between formats, round each channel independently in sRGB space.

```text
code6 = round(byte8 × 63 / 255)
byte8 = round(code6 × 255 / 63)
```

The first conversion can change a channel by up to two units when expanded back to eight bits. The expanded color is canonical. Encoding it again gives exactly the same ID. The [ID module](../src/brick-id.mjs) exports `packRGB666(color)`, which returns an integer from `0` to `0x3FFFF`, and `unpackRGB666(packed)`, which returns the expanded 24-bit integer.

| Input sRGB | Six-bit red, green, blue | Packed RGB666 | Decoded sRGB |
| --- | --- | --- | --- |
| `#000000` | 0, 0, 0 | `0x00000` | `#000000` |
| `#0055BF` | 0, 21, 47 | `0x0056F` | `#0055BE` |
| `#60636A` | 24, 24, 26 | `0x1861A` | `#616169` |
| `#A0A5A9` | 40, 41, 42 | `0x28A6A` | `#A2A6AA` |
| `#D92323` | 54, 9, 9 | `0x36249` | `#DB2424` |
| `#FFD700` | 63, 53, 0 | `0x3FD40` | `#FFD700` |
| `#C0C0C0` | 47, 47, 47 | `0x2FBEF` | `#BEBEBE` |
| `#F5F7FF` | 61, 61, 63 | `0x3DF7F` | `#F7F7FF` |
| `#FFFFFF` | 63, 63, 63 | `0x3FFFF` | `#FFFFFF` |

The [Three.js helpers](../src/brick-mesh.mjs) `createBrickMesh(id)` and `createBrickMaterial(id)` both use the color decoded from the ID.

## Material properties

Opacity, transmission, emission and refractive index each use three bits. Roughness uses four bits and metalness uses one. Pass the integer codes below to `encodeBrickId`. The renderer converts them to decimal values for `MeshPhysicalMaterial`. A material sample such as gold or glass sets several fields at once. The ID stores only the resulting codes and color alongside the shape, direction and tag.

| Option | Codes | Default code | Three.js property | Rendering value |
| --- | --- | ---: | --- | --- |
| `roughness` | 0–15 | 8 | `roughness` | [Lookup](#roughness), default 0.25 |
| `metalness` | 0 or 1 | 0 | `metalness` | Code used directly |
| `transmission` | 0–7 | 0 | `transmission` | Code divided by 7 |
| `iorCode` | 0–7 | 3 | `ior` | [Lookup](#refractive-index), default 1.50 |
| `opacity` | 0–7 | 7 | `opacity` | Code divided by 7 |
| `emission` | 0–7 | 0 | `emissiveIntensity` | Twice the code divided by 7 |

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

In Brick Studio, choose **Non-metal** (0) for plastic or glass and **Metal** (1) for gold, aluminium or chrome. Metalness accepts only these two values. Fractional settings are invalid, including in JSON overrides.

Emission 0 adds no light to the surface. Code 7 gives an emissive intensity of 2 in the brick’s color. On a door or minifigure, each painted surface emits its own color. For example, red trim still glows on a black door.

### Opacity and transmission

Opacity sets surface alpha. Code 0 hides the brick, 4 gives about 57% opacity and 7 gives full opacity. Transmission controls how much light can pass through the material. For clear glass, use **opacity 7, transmission 7 and metalness 0**. Lower opacity to fade the surface, including its reflections.

### Refractive index

The index of refraction (IOR) influences reflections and how light bends at a surface. The third hexadecimal digit after `0x` holds `iorCode`. The frozen array `IOR_VALUES` maps codes to these rendering values.

| Code | Array value | Interpretation |
| --- | ---: | --- |
| `0x0` | 1.00 | Air |
| `0x1` | 1.33 | Water |
| `0x2` | 1.49 | Acrylic |
| `0x3` | 1.50 | Glass, encoder default |
| `0x4` | 1.52 | Crown glass |
| `0x5` | 1.59 | Polycarbonate |
| `0x6` | 1.65 | Crystal glass |
| `0x7` | 2.33 | Highest encoded IOR |

All eight codes select distinct indices. For example, `0x17300703FFFF2061` uses 1.50. Changing just the third digit to 6 gives `0x17600703FFFF2061` and selects 1.65.

Brick Studio stores all six codes in the ID for standard geometry. Custom indices within the slider range, such as 1.77, require JSON. Use **Export → Settings** to save those values, other rendering overrides or custom geometry.

## Encoding

Use unsigned 64-bit operands before shifting. Validate the original values before packing so an out-of-range value cannot overwrite another field.

1. Require integer `studsX` and `studsZ` in 1–32. Set `isQuad` to 0 for `'full'` (the default) or 1 for `'quad'`. Reject other heights.
2. Require integer `shapeType` in 0–63 and `direction` in 0–3. Each defaults to 0. Fill omitted material options from the [material table](#material-properties). Reject unknown keys, noninteger codes and codes outside their ranges. In particular, `metalness` must be 0 or 1.
3. Require a color and compute `rgb666 = (red6 << 12) | (green6 << 6) | blue6` using the [six-bit channels](#color).
4. Combine the fields with bitwise OR, leaving all six reserved bits clear.

```text
if shapeType == 11
    require (studsX, studsZ, isQuad) == (4, 1, 0) and 0 <= doorDesign <= 31
    require 0 <= handleColor <= 31
    size = (handleColor << 5) | doorDesign
else if shapeType == 42
    size = (sitting << 10) | (hairColorIndex << 5) | hairStyleCode
else
    size = (isQuad << 10) | ((studsZ - 1) << 5) | (studsX - 1)
id   = (1 << 60) | (opacity << 56) | (iorCode << 52) | (emission << 48)
       | (direction << 45) | (metalness << 44) | (transmission << 40)
       | (shapeType << 34) | (rgb666 << 16) | (roughness << 12) | size
```

For the crystal brick, `size = 0x0060 | 0x0001 = 0x0061`. Roughness code 2 adds `0x2000`. Combining the material fields, type 0, white (`0x3FFFF`) and size gives `0x17600703FFFF2061`.

## Decoding and validation

Reject an invalid ID before using any part of it. Use logical right shifts and preserve each stored material code, including zero.

```text
require an integer id with 0 <= id <= 0xFFFFFFFFFFFFFFFF
require (id >> 60) == 1
require (id & 0x0888880000000800) == 0

opacity      = (id >> 56) & 0x7
iorCode      = (id >> 52) & 0x7
emission     = (id >> 48) & 0x7
direction    = (id >> 45) & 3
metalness    = (id >> 44) & 1
transmission = (id >> 40) & 0x7
shapeType    = (id >> 34) & 0x3F
rgb666       = (id >> 16) & 0x3FFFF
roughness    = (id >> 12) & 0xF
color        = unpackRGB666(rgb666)

if shapeType == 11
    require (id & 0x400) == 0
    studsX, studsZ, height = 4, 1, "full"
    handleColor = (id >> 5) & 31
    doorDesign = id & 31
else if shapeType == 42
    studsX, studsZ, height = 2, 1, "full"
    sitting        = (id >> 10) & 1
    hairColorIndex = (id >> 5) & 31
    hairStyleCode  = id & 31
else
    height = "quad" if (id >> 10) & 1 else "full"
    studsZ = ((id >> 5) & 31) + 1
    studsX = (id & 31) + 1
```

Return `studsX`, `studsZ`, `height`, `shapeType`, `direction`, the numeric `color` and all six material codes. Both count fields always decode to valid counts. Reject every format tag other than `0x1`.

**Historical IDs.** Earlier designs also used `0x1`. The tag alone cannot distinguish those IDs from current ones. A historical ID may pass validation and describe a different brick. The codec supports only this layout and offers no conversion from older formats.

## Storage and interchange

Format `0x1` leaves the high bit clear. Use an unsigned 64-bit integer or JavaScript `BigInt`.

- **Binary** uses exactly eight bytes, most significant byte first (big-endian). The example bytes are `17 60 07 03 FF FF 20 61`.
- **Text** uses `0x` followed by exactly 16 hexadecimal digits. Write uppercase digits and keep leading zeros in each field. The JavaScript parser accepts either case for the prefix and digits. Spaces, separators and signs are invalid.
- **JSON** uses a string, for example `{"brickId":"0x17600703FFFF2061"}`. JavaScript `Number` can lose the low bits. Use `BigInt` for arithmetic.

Brick Studio settings JSON requires top-level integers `shapeType` and `direction` and a six-digit hex string `color`. Store the quarter-turn count from 0 to 3 explicitly, including 0 for an unturned brick. Studio saves the expanded `#RRGGBB` value. For example, the unturned aluminium preset saves `"shapeType": 0`, `"direction": 0` and `"color": "#BEBEBE"`.

### JavaScript example

Run this ES module from the repository root. The [ID module](../src/brick-id.mjs) has no Three.js dependency.

```js
import {
  IOR_VALUES, ROUGHNESS_VALUES, SLOPE, INNER_CORNER, TILE,
  CONVEX_CORNER, INVERTED_SLOPE, CONVEX_INVERTED_SLOPE,
  INVERTED_INNER_CORNER, RIDGE_TILE, ROUND_BRICK, ARCH_BRICK, DOOR, MINIFIGURE,
  encodeBrickId, decodeBrickId, formatBrickId, parseBrickId, packRGB666, unpackRGB666,
} from './src/brick-id.mjs';

const id = encodeBrickId(2, 4, 'full', '#FFFFFF', {
  shapeType: 0, direction: 0,
  roughness: 2, metalness: 0, transmission: 7,
  iorCode: 6, opacity: 7, emission: 0,
});
const json = JSON.stringify({ brickId: formatBrickId(id) });
const restored = parseBrickId(JSON.parse(json).brickId);

const wire = new DataView(new ArrayBuffer(8));
wire.setBigUint64(0, restored, false);
const part = decodeBrickId(wire.getBigUint64(0, false));
// { studsX: 2, studsZ: 4, height: 'full', shapeType: 0, direction: 0, color: 0xffffff,
//   roughness: 2, metalness: 0, transmission: 7, iorCode: 6, opacity: 7, emission: 0 }

const roughness = ROUGHNESS_VALUES[part.roughness]; // 0.02
const ior = IOR_VALUES[part.iorCode];               // 1.65
const color = part.color;                           // 0xffffff

const redSlope = encodeBrickId(4, 3, 'full', '#D92323', { shapeType: SLOPE });
formatBrickId(redSlope); // '0x1730000762498043'

const blueCorner = encodeBrickId(2, 2, 'full', '#0055BF', { shapeType: INNER_CORNER });
formatBrickId(blueCorner); // '0x17300008056F8021'

const greyTile = encodeBrickId(2, 4, 'quad', '#A0A5A9', { shapeType: TILE });
formatBrickId(greyTile); // '0x1730000E8A6A8461'

const darkGreyCorner = encodeBrickId(2, 2, 'full', '#60636A', { shapeType: CONVEX_CORNER });
formatBrickId(darkGreyCorner); // '0x17300011861A8021'

const redInverted = encodeBrickId(2, 2, 'full', '#D92323', { shapeType: INVERTED_SLOPE });
formatBrickId(redInverted); // '0x1730001762498021'

const whiteConvexInverted = encodeBrickId(2, 2, 'full', '#FFFFFF', { shapeType: CONVEX_INVERTED_SLOPE });
formatBrickId(whiteConvexInverted); // '0x1730001BFFFF8021'

const greenInvertedInner = encodeBrickId(2, 2, 'full', '#008F4C', { shapeType: INVERTED_INNER_CORNER });
formatBrickId(greenInvertedInner); // '0x1730001C08D38021'

const terracottaRidge = encodeBrickId(3, 3, 'full', '#C45A2A', { shapeType: RIDGE_TILE });
formatBrickId(terracottaRidge); // '0x17300023058A8042'

const blueRound = encodeBrickId(3, 3, 'full', '#2576C2', { shapeType: ROUND_BRICK });
formatBrickId(blueRound); // '0x1730002497708042'

const amberArch = encodeBrickId(4, 1, 'full', '#E5AD52', { shapeType: ARCH_BRICK });
formatBrickId(amberArch); // '0x1730002B9AD48003'

const frenchDoor = encodeBrickId(4, 1, 'full', '#287DA1', {
  shapeType: DOOR, doorDesign: 2, handleColor: 1,
});
formatBrickId(frenchDoor); // '0x1730002CA7E88022'

const seated = encodeBrickId(2, 1, 'full', '#D92323', {
  shapeType: MINIFIGURE, figure: { hairStyle: 'swept', hairColor: '#663D2A', pose: 'sitting' },
});
formatBrickId(seated); // '0x173000AB62498462'

const packed = packRGB666('#C0C0C0'); // 0x2FBEF
const expanded = unpackRGB666(packed); // 0xBEBEBE
```

The fourth argument is required. Pass an integer from `0` through `0xFFFFFF` or a six-digit `'#RRGGBB'` string. The encoder rejects missing, `undefined` and `null` colors. The fifth argument accepts `shapeType`, `direction` and the six material keys shown above. Shape 11 also accepts `doorDesign` and `handleColor`, and shape 42 accepts `figure`.

## Test vectors

All rows use direction 0. See the [direction examples](#direction) for turns of 90°, 180° and 270°. The type and six material columns contain decimal codes. The color column shows the input to the encoder. Check the [color table](#color) for expanded values. Each pair of IDs differs only in the height bit (`0x0400`).

| Type | X × Z | Input sRGB | Roughness | Metalness | Transmission | IOR code | Opacity | Emission | Full | Quad |
| ---: | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| 0 | 1 × 1 | `#FFFFFF` | 8 | 0 | 0 | 3 | 7 | 0 | `0x17300003FFFF8000` | `0x17300003FFFF8400` |
| 0 | 1 × 1 | `#000000` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730000000008000` | `0x1730000000008400` |
| 0 | 2 × 4 | `#D92323` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730000362498061` | `0x1730000362498461` |
| 0 | 2 × 4 | `#FFD700` | 7 | 1 | 0 | 3 | 7 | 0 | `0x17301003FD407061` | `0x17301003FD407461` |
| 0 | 2 × 4 | `#C0C0C0` | 10 | 1 | 0 | 3 | 7 | 0 | `0x17301002FBEFA061` | `0x17301002FBEFA461` |
| 0 | 2 × 4 | `#F5F7FF` | 3 | 1 | 0 | 3 | 7 | 0 | `0x17301003DF7F3061` | `0x17301003DF7F3461` |
| 0 | 2 × 4 | `#FFFFFF` | 5 | 0 | 7 | 3 | 7 | 0 | `0x17300703FFFF5061` | `0x17300703FFFF5461` |
| 0 | 2 × 4 | `#FFFFFF` | 2 | 0 | 7 | 6 | 7 | 0 | `0x17600703FFFF2061` | `0x17600703FFFF2461` |
| 0 | 2 × 4 | `#FFFFFF` | 2 | 0 | 7 | 0 | 7 | 0 | `0x17000703FFFF2061` | `0x17000703FFFF2461` |
| 0 | 2 × 4 | `#FFFFFF` | 2 | 0 | 7 | 3 | 7 | 0 | `0x17300703FFFF2061` | `0x17300703FFFF2461` |
| 0 | 1 × 1 | `#000000` | 0 | 0 | 0 | 0 | 0 | 0 | `0x1000000000000000` | `0x1000000000000400` |
| 0 | 32 × 32 | `#FFFFFF` | 15 | 1 | 7 | 7 | 7 | 7 | `0x17771703FFFFF3FF` | `0x17771703FFFFF7FF` |
| 1 | 2 × 4 | `#000000` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730000400008061` | `0x1730000400008461` |
| 1 | 4 × 3 | `#D92323` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730000762498043` | `0x1730000762498443` |
| 1 | 4 × 1 | `#D92323` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730000762498003` | `0x1730000762498403` |
| 2 | 2 × 4 | `#000000` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730000800008061` | `0x1730000800008461` |
| 2 | 2 × 2 | `#0055BF` | 8 | 0 | 0 | 3 | 7 | 0 | `0x17300008056F8021` | `0x17300008056F8421` |
| 2 | 1 × 3 | `#0055BF` | 8 | 0 | 0 | 3 | 7 | 0 | `0x17300008056F8040` | `0x17300008056F8440` |
| 2 | 1 × 1 | `#0055BF` | 8 | 0 | 0 | 3 | 7 | 0 | `0x17300008056F8000` | `0x17300008056F8400` |
| 3 | 2 × 4 | `#000000` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730000C00008061` | `0x1730000C00008461` |
| 3 | 2 × 4 | `#A0A5A9` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730000E8A6A8061` | `0x1730000E8A6A8461` |
| 4 | 2 × 4 | `#000000` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001000008061` | `0x1730001000008461` |
| 4 | 2 × 2 | `#60636A` | 8 | 0 | 0 | 3 | 7 | 0 | `0x17300011861A8021` | `0x17300011861A8421` |
| 4 | 1 × 3 | `#60636A` | 8 | 0 | 0 | 3 | 7 | 0 | `0x17300011861A8040` | `0x17300011861A8440` |
| 5 | 2 × 4 | `#000000` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001400008061` | `0x1730001400008461` |
| 5 | 2 × 2 | `#D92323` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001762498021` | `0x1730001762498421` |
| 5 | 2 × 1 | `#D92323` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001762498001` | `0x1730001762498401` |
| 6 | 2 × 4 | `#000000` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001800008061` | `0x1730001800008461` |
| 6 | 2 × 2 | `#FFFFFF` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001BFFFF8021` | `0x1730001BFFFF8421` |
| 6 | 1 × 2 | `#FFFFFF` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001BFFFF8020` | `0x1730001BFFFF8420` |
| 7 | 2 × 4 | `#000000` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001C00008061` | `0x1730001C00008461` |
| 7 | 2 × 2 | `#008F4C` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730001C08D38021` | `0x1730001C08D38421` |
| 8 | 3 × 3 | `#C45A2A` | 8 | 0 | 0 | 3 | 7 | 0 | `0x17300023058A8042` | `0x17300023058A8442` |
| 9 | 3 × 3 | `#2576C2` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730002497708042` | `0x1730002497708442` |
| 10 | 4 × 1 | `#E5AD52` | 8 | 0 | 0 | 3 | 7 | 0 | `0x1730002B9AD48003` | `0x1730002B9AD48403` |
| 37 | 4 × 2 | `#00AB4D` | 11 | 1 | 2 | 4 | 3 | 5 | `0x134512940A93B023` | `0x134512940A93B423` |
| 63 | 32 × 32 | `#FFFFFF` | 15 | 1 | 7 | 7 | 7 | 7 | `0x177717FFFFFFF3FF` | `0x177717FFFFFFF7FF` |
| 63 | 32 × 32 | `#000000` | 15 | 0 | 0 | 7 | 7 | 0 | `0x177000FC0000F3FF` | `0x177000FC0000F7FF` |

The type 37 example decodes to `#00AA4D`. The last row demonstrates black with all six shape type bits set. Both are valid IDs for unassigned types.

### Invalid inputs

| Input | Reason to reject |
| --- | --- |
| `0x0000000000000000` | Format tag is zero. |
| `0x87600703FFFF2061` | Unsupported format tag. |
| `0x1F301003FD407061` | Reserved bit 59 is set. |
| `0x17B01003FD407061` | Reserved bit 55 is set. |
| `0x17381003FD407061` | Reserved bit 51 is set. |
| `0x17309003FD407061` | Reserved bit 47 is set. |
| `0x17301803FD407061` | Reserved bit 43 is set. |
| `0x17301003FD407861` | Reserved bit 11 is set. |
| `encodeBrickId(2, 4)` | A color is required. |
| `encodeBrickId(2, 4, 'full', null)` | A null color is invalid. |
| `0x1730` | Text contains fewer than 16 hexadecimal digits. |
| `opacity: 8`, `iorCode: 8`, `emission: 8` or `transmission: 8` | Each three-bit field accepts only integers from 0 to 7. |
| `metalness: 15` | The encoder requires 0 or 1. |
| `metalness: 0.5` | Fractional metalness is invalid. |
| `direction: 4` or `direction: 1.5` | The encoder requires an integer from 0 to 3. |
| `shapeType: 64` | The encoder requires an integer from 0 to 63. |

Run `node --test` from the repository root after installing dependencies to check the [ID codec](../test/brick-id.test.mjs), [material behavior](../test/brick-mesh.test.mjs) and [brick heights](../test/heights.test.mjs).
