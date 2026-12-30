"""The White City's Great Gate. X = 0 is the centre of the north–south tunnel."""

IVORY = "#F5F2E5"
CHALK = "#E1E3DE"
TRIM = "#AFBAC0"
SILVER = "#D6DCE0"
GOLD = "#C69C4B"
DARK = "#263B51"
BLUE = "#1C4E77"
SLATE = "#536A7D"
NIGHT = "#162C42"


def gate():
    parts = []

    def put(x, y, z, w, d, col, shape="brick", direction=0, quad=False, pair=True):
        assert -12 <= x < x + w <= 12 and -3 <= z < z + d <= 4
        assert y >= 22 or x >= 3
        assert y + (1 if quad else 4) <= 45
        assert not pair or x >= 0
        for mirror in (False, True) if pair else (False,):
            turn = direction
            if mirror and shape in ("slope", "invertedSlope"):
                turn = -turn % 4
            if mirror and shape in ("convexCorner", "convexInvertedSlope"):
                turn = (1 - turn) % 4
                assert w == d
            parts.append(
                {
                    "at": [-x - w if mirror else x, y, z],
                    "size": [w, d],
                    "color": col,
                    "shape": shape,
                    "height": "quad" if quad else "full",
                    "direction": turn,
                }
            )

    def thin(x, y, z, w, d, col, shape="brick", pair=True):
        put(x, y, z, w, d, col, shape, quad=True, pair=pair)

    # Stepped octagonal drum. Alternate the direction of the masonry where
    # the projecting string courses bind each tower together.
    def ring(y, col, join=False):
        if join:
            thin(-12, y, -1, 24, 3, col, pair=False)
            thin(-4, y, -3, 8, 2, col, pair=False)
            thin(-11, y, 2, 22, 1, col, pair=False)
            thin(6, y, -3, 4, 1, col)
            thin(5, y, -2, 6, 1, col)
            thin(6, y, 3, 4, 1, GOLD)
        else:
            thin(4, y, -1, 1, 3, col)
            thin(5, y, -2, 1, 5, col)
            thin(6, y, -3, 4, 7, col)
            thin(10, y, -2, 1, 5, col)
            thin(11, y, -1, 1, 3, col)

    # Battered foundations and ashlar reveals. The outer arch sits one
    # course higher than the arch in the shadow of the gate.
    put(5, 0, -3, 6, 1, TRIM)
    put(4, 0, -2, 8, 4, TRIM)
    put(5, 0, 2, 7, 1, TRIM)
    put(5, 0, 3, 6, 1, TRIM)
    for x, z, d in [
        (5, -3, 0),
        (10, -3, 1),
        (4, -2, 0),
        (11, -2, 1),
        (11, 2, 2),
        (5, 3, 3),
        (10, 3, 2),
    ]:
        put(x, 4, z, 1, 1, SILVER, "convexCorner", d)
    put(6, 4, -3, 4, 1, CHALK)
    put(5, 4, -2, 6, 1, CHALK)
    put(4, 4, -1, 8, 3, CHALK)
    put(5, 4, 2, 6, 1, CHALK)
    put(6, 4, 3, 4, 1, CHALK)
    ring(8, SILVER)

    # Narrow arrow loops, inset dark arched windows and projecting quoins.
    for y in (9, 13, 18, 22, 26, 31):
        slit = y in (9, 22, 31)
        if slit:
            put(6, y, -3, 1, 1, IVORY)
            put(7, y, -3, 2, 1, DARK)
            put(9, y, -3, 1, 1, IVORY)
        else:
            put(6, y, -3, 4, 1, CHALK)
        put(5, y, -2, 6, 1, CHALK)
        put(4, y, -1, 7, 3, CHALK)
        if slit:
            put(11, y, -1, 1, 1, IVORY)
            put(11, y, 0, 1, 1, DARK)
            put(11, y, 1, 1, 1, IVORY)
        else:
            put(11, y, -1, 1, 3, CHALK)
        if y == 13:
            put(5, y, 2, 1, 1, IVORY)
            put(6, y, 2, 4, 1, NIGHT)
            put(10, y, 2, 1, 1, IVORY)
            put(6, y, 3, 4, 1, IVORY, "archBrick")
        else:
            put(5, y, 2, 6, 1, IVORY)
            if y in (9, 31):
                put(6, y, 3, 1, 1, IVORY)
                put(7, y, 3, 2, 1, NIGHT)
                put(9, y, 3, 1, 1, IVORY)
    ring(17, SILVER)
    ring(30, SILVER, join=True)
    ring(35, TRIM)

    # Blue swallowtail standards with the white tree picked out in silver.
    put(6, 18, 3, 2, 1, BLUE, "invertedSlope", 1)
    put(8, 18, 3, 2, 1, BLUE, "invertedSlope", 3)
    for y, width in (
        (22, 2),
        (23, 4),
        (24, 2),
        (25, 4),
        (26, 2),
        (27, 0),
        (28, 2),
        (29, 0),
    ):
        if width < 4:
            for x in (6, 8 + width // 2):
                thin(x, y, 3, 2 - width // 2, 1, BLUE)
        if width:
            thin(8 - width // 2, y, 3, width, 1, GOLD if y == 28 else IVORY)

    # Main passage. The through arch has its spring line 22 Quads up and
    # the outer moulding steps forward one stud and outward on each side.
    for y, col in ((0, SLATE), (4, CHALK), (8, IVORY), (12, IVORY), (16, CHALK)):
        put(3, y, -3, 1, 4, col)
        put(3, y, 1, 1, 1, TRIM if y in (0, 16) else SILVER)
        put(4, y, 2, 1, 1, TRIM if y == 0 else IVORY)
    for y, col in ((20, GOLD), (21, SILVER)):
        thin(3, y, -3, 1, 5, col)
        thin(4, y, 2, 1, 1, col)
    put(4, 22, 2, 1, 1, IVORY)
    put(-4, 22, -3, 8, 4, CHALK, "archBrick", pair=False)
    put(-4, 22, 1, 8, 1, TRIM, "archBrick", pair=False)
    put(-4, 26, -3, 8, 5, IVORY, pair=False)
    put(-5, 26, 2, 10, 1, IVORY, "archBrick", pair=False)

    # Walkway over the arch with stepped crenels and a gilded centre.
    thin(-4, 31, -2, 8, 4, TRIM, "tile", pair=False)
    for z in (-3, 2):
        put(2, 31, z, 2, 1, IVORY)
        thin(2, 35, z, 2, 1, SILVER, "tile")
        thin(1, 31, z, 1, 1, CHALK, "tile")
        put(-1, 31, z, 2, 1, IVORY, pair=False)
        thin(-1, 35, z, 2, 1, GOLD, "tile", pair=False)

    # Projecting upper gallery and battlements. A studless patrol deck
    # behind the parapet keeps the tops distinct in high views.
    for z in (-3, 3):
        put(5, 36, z, 2, 1, CHALK, "invertedSlope", 3)
        put(7, 36, z, 2, 1, IVORY)
        put(9, 36, z, 2, 1, CHALK, "invertedSlope", 1)
    for z in (-2, 2):
        put(4, 36, z, 2, 1, CHALK, "invertedSlope", 3)
        put(6, 36, z, 4, 1, IVORY)
        put(10, 36, z, 2, 1, CHALK, "invertedSlope", 1)
    put(4, 36, -1, 8, 3, CHALK)
    thin(5, 40, -2, 6, 5, SLATE, "tile")
    for z in (-3, 3):
        for x, w in ((5, 1), (7, 2), (10, 1)):
            put(x, 40, z, w, 1, IVORY)
            thin(x, 44, z, w, 1, SILVER, "tile")
        for x in (6, 9):
            thin(x, 40, z, 1, 1, CHALK, "tile")
    for x in (4, 11):
        for z in (-2, 1):
            put(x, 40, z, 1, 2, IVORY)
            thin(x, 44, z, 1, 2, SILVER, "tile")
        thin(x, 40, 0, 1, 1, CHALK, "tile")
    return sorted(parts, key=lambda p: p["at"][1])
