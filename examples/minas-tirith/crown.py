"""The White Tower, King's Hall, Court of the Fountain and White Tree."""

I = "#F5F2E5"
W = "#FFFDF4"
C = "#E1E3DE"
T = "#AFBAC0"
S = "#D6DCE0"
G = "#C69C4B"
D = "#263B51"
B = "#1C4E77"
R = "#536A7D"
K = "#152838"
L = "#819DAC"


def b(x, y, z, w, d, color, shape="brick", direction=0, height="full"):
    return {
        "at": [x, y, z],
        "size": [w, d],
        "color": color,
        "height": height,
        "shape": shape,
        "direction": direction,
    }


def q(*args):
    return b(*args, height="quad")


def face(x, y, z, w, d, color, shape="brick", direction=0, height="full"):
    """Rotate a side of the victory tower around (0,-4)."""
    parts = []
    for i in range(4):
        parts.append(b(x, y, z - 4, w, d, color, shape, (direction + i) % 4, height))
        x, z, w, d = -z - d, x, d, w
    return parts


def wings():
    p = []
    for side in (-1, 1):
        cx = 9 * side
        # The long window runs of the two lower halls.
        for y in range(0, 16, 4):
            stone = I if y else C
            p += [b(cx - 3, y, -9, 6, 1, stone)]
            for x in (cx - 3, cx + 2):
                p += [
                    b(x, y, -8, 1, 2, stone),
                    b(x, y, -6, 1, 1, D if y in (4, 8) else stone),
                    b(x, y, -5, 1, 2, stone),
                    b(x, y, -3, 1, 1, D if y in (4, 8) else stone),
                    b(x, y, -2, 1, 3, stone),
                ]
            for x, c in [(cx - 2, K), (cx - 1, I), (cx, I), (cx + 1, K)]:
                p.append(b(x, y, 0, 1, 1, c if y in (4, 8) else stone))
            for x in (cx - 3, cx + 2):
                p.append(b(x, y, 1, 1, 1, W if y else T))
        p += [q(cx - 3, 16, -9, 6, 11, T), q(cx - 3, 17, -9, 6, 11, I)]
        # Steep, articulated slate roof above a stone cornice.
        for j in range(2):
            x = cx - 3 + j
            y = 18 + j * 4
            p += [
                b(x, y, -9, 2, 10, R, "slope", 3),
                b(cx + 1 - j, y, -9, 2, 10, R, "slope", 1),
            ]
            if j == 0:
                p.append(b(cx - 1, y, -9, 2, 10, L))
        p += [q(cx - 1, 26, -7, 2, 8, L, "ridgeTile", 1)]
        # A pair of slender silver pinnacles at the ends of the transepts.
        p += [
            b(cx - 1, 26, -9, 2, 2, I),
            q(cx - 1, 30, -9, 2, 2, T),
            b(cx - 1, 31, -9, 2, 2, W),
            q(cx - 1, 35, -9, 2, 2, L),
        ]
        for dx, dz, direction in [(-1, -1, 0), (0, -1, 1), (0, 0, 2), (-1, 0, 3)]:
            p += [b(cx + dx, 36, -8 + dz, 1, 1, L, "convexCorner", direction)]
        # Twin flanking pinnacles.
        for x in (cx - 3, cx + 2):
            p += [
                b(x, 18, 1, 1, 1, I),
                b(x, 22, 1, 1, 1, W),
                b(x, 26, 1, 1, 1, L, "convexCorner", 1),
            ]
            for y in range(0, 20, 4):
                p.append(b(x, y, 2, 1, 1, C if y < 4 else I if y > 4 else T))
            p += [q(x, 20, 2, 1, 1, G), b(x, 21, 2, 1, 1, W, "slope", 0)]
        p += [q(cx - 2, 18, 1, 4, 1, R, "tile")]
    for x in (-5, 4):
        for y in [0, 4, 8, 12, 16, 20, 24]:
            p.append(
                b(x, y, 4, 1, 1, I if y == 0 else G if y == 4 else B if y <= 20 else W)
            )
        p += [b(x, 28, 4, 1, 1, L, "convexCorner", 1)]

    return p


def hall():
    p = []
    # Hollow, walkable nave and tall double portal.
    for y in range(0, 20, 4):
        p += [b(-6, y, -9, 12, 1, C), b(-6, y, -8, 1, 10, I), b(5, y, -8, 1, 10, I)]
        for x, u in [(-5, -6), (3, 4)]:
            if y < 16:
                p.append(b(x, y, 1, 2, 1, I))
            else:
                p.append(b(-5 if x < 0 else 4, y, 1, 1, 1, I))
            p += [
                b(u, y, 2, 2, 1, W),
                b(u, y, 3, 2, 1, C if y == 0 else W if y == 16 else I),
            ]
        if y < 12:
            p += [b(-4, y, 2, 1, 2, W), b(3, y, 2, 1, 2, W)]
        for x in (-5, 4):
            p += [b(x, y, -8, 1, 1, T)]
        for x in (-3, 2):
            p += [b(x, y, -8, 1, 1, B if 4 <= y <= 12 else G)]
    p += [
        b(-4, 16, 1, 8, 1, I, "archBrick"),
        b(-4, 12, 2, 2, 2, W, "invertedSlope", 1),
        b(2, 12, 2, 2, 2, W, "invertedSlope", 3),
        b(-4, 16, 2, 1, 2, C),
        b(3, 16, 2, 1, 2, C),
        b(-3, 16, 2, 6, 2, W, "archBrick"),
        q(-6, 20, -9, 12, 13, T),
        q(-6, 21, -9, 12, 13, I),
    ]
    # Central gable and an inset lancet over the arch.
    for i in range(5):
        y = 22 + 4 * i
        w = 6 - i
        p += [
            b(-w, y, 0, 2, 3, R, "slope", 3),
            b(w - 2, y, 0, 2, 3, R, "slope", 1),
            b(-w, y, 3, 2, 1, W, "slope", 3),
            b(w - 2, y, 3, 2, 1, W, "slope", 1),
        ]
        if w > 2:
            p += [b(2 - w, y, 0, 2 * w - 4, 2, C)]
            if w == 3:
                p += [b(-1, y, 2, 2, 2, G)]
            else:
                p += [b(-1, y, 2, 2, 1, D), b(-2, y, 2, 1, 1, C), b(1, y, 2, 1, 1, C)]
                if w == 4:
                    p += [b(-2, y, 3, 4, 1, I, "archBrick")]
                else:
                    for x in (-2, 1):
                        p += [b(x, y, 3, 1, 1, W)]
                    for x in (-3, 2):
                        p += [b(x, y, 2, 1, 2, D if i == 0 else C)]
                    if w == 6:
                        for x in (-4, 3):
                            p += [b(x, y, 2, 1, 2, I)]
    p += [q(-1, 42, 0, 2, 4, L, "ridgeTile", 1)]
    return p


def tower():
    p = []
    # Ribbed white octagon with slit windows and buttressed feet.
    for y in range(22, 38, 4):
        p += face(-1, y, 3, 2, 1, I)
        for x in (-2, 1):
            p += face(x, y, 3, 1, 1, D if y in (26, 30) else C)
        p += face(2, y, 2, 1, 1, W)
    p += face(-1, 38, 2, 2, 2, C, "slope", 2)
    p += face(1, 38, 1, 2, 2, S, "convexCorner", 2)
    # A slender octagonal shaft, with small high-set lancet windows.
    for y in range(42, 62, 4):
        p += face(-1, y, 2, 1, 1, I)
        p += face(0, y, 2, 1, 1, D if y in (50, 54) else I)
        p += face(1, y, 1, 1, 1, W)
    # Four corbels and projecting balcony.
    p += face(-1, 62, 2, 2, 2, W, "invertedSlope", 2)
    p += face(1, 62, 1, 2, 2, I, "convexInvertedSlope", 2)
    p += [q(-3, 66, -7, 6, 6, T), q(-3, 67, -7, 6, 6, I)]
    p += face(-1, 66, 3, 2, 1, T, height="quad")
    p += face(-1, 67, 3, 2, 1, I, "tile", height="quad")
    # Open belfry with an arched lookout on each face.
    for y in [68, 72]:
        for x in [-2, 1]:
            p += face(x, y, 2, 1, 1, W)
        p += face(-1, y, 1, 2, 1, D)
        p += face(2, y, 2, 1, 1, C)
    p += face(-2, 76, 2, 4, 1, W, "archBrick")
    p += face(2, 76, 2, 1, 1, L, "convexCorner", 2)
    p += [b(-2, 76, -6, 4, 4, D), q(-2, 80, -6, 4, 4, I)]
    p += face(-2, 80, 2, 4, 1, W, height="quad")
    # Silver-blue spire and four subsidiary points.
    p += face(-1, 81, 1, 2, 2, R, "slope", 2)
    p += face(1, 81, 1, 1, 2, L, "slope", 2)
    p += face(-2, 81, 2, 1, 1, L, "convexCorner", 3)
    p += [b(-1, 81, -5, 2, 2, R), b(-2, 85, -6, 4, 4, R)]
    p += face(0, 89, 0, 2, 2, L, "convexCorner", 2)
    p += [
        b(-1, 93, -5, 2, 2, L),
        q(-1, 97, -5, 2, 2, G),
        b(0, 98, -5, 1, 1, G, "roundBrick"),
        b(0, 102, -5, 1, 1, G, "convexCorner", 2),
    ]
    return p


def court():
    p = []
    # White Tree, growing from a square silver-edged reflecting pool.
    p += [q(4, 0, 4, 7, 7, T), q(5, 1, 5, 5, 5, "#4D899A"), q(6, 2, 6, 3, 3, S)]
    for x, z, w, d in [(4, 4, 7, 1), (4, 10, 7, 1), (4, 5, 1, 5), (10, 5, 1, 5)]:
        p += [q(x, 1, z, w, d, I, "tile")]
    p += [
        b(7, 3, 7, 1, 1, T),
        b(7, 7, 7, 1, 1, S),
        b(5, 11, 7, 3, 1, S, "invertedSlope", 3),
        b(5, 15, 7, 1, 3, I, "invertedSlope", 2),
        b(7, 15, 7, 3, 1, W, "invertedSlope", 1),
        b(7, 19, 5, 1, 3, S, "invertedSlope", 0),
        b(9, 19, 7, 3, 1, I, "invertedSlope", 1),
        b(4, 19, 7, 2, 1, I, "invertedSlope", 3),
        b(5, 19, 9, 1, 1, W, "roundBrick"),
        b(7, 23, 5, 2, 1, W, "invertedSlope", 1),
        b(7, 23, 7, 1, 1, W, "roundBrick"),
        b(9, 23, 6, 1, 2, W, "invertedSlope", 0),
        b(11, 23, 7, 1, 2, W, "invertedSlope", 2),
        b(3, 23, 7, 2, 1, W, "invertedSlope", 3),
        b(8, 27, 5, 2, 1, W, "invertedSlope", 1),
        b(6, 27, 7, 2, 1, W, "invertedSlope", 3),
        b(6, 31, 7, 1, 1, W, "roundBrick"),
        b(7, 31, 7, 1, 2, W, "invertedSlope", 2),
        b(5, 23, 9, 2, 1, W, "invertedSlope", 1),
        b(10, 23, 7, 1, 1, S, "roundBrick"),
    ]
    for x, y, z, t in [
        (3, 27, 7, 3),
        (4, 27, 7, 0),
        (5, 27, 9, 3),
        (9, 27, 6, 1),
        (10, 27, 7, 1),
        (11, 27, 8, 2),
        (6, 35, 7, 3),
        (7, 35, 8, 2),
        (9, 31, 5, 0),
        (7, 27, 5, 3),
    ]:
        p.append(b(x, y, z, 1, 1, W, "convexCorner", t))
    for x, y, z in [
        (11, 27, 7),
        (6, 27, 9),
        (8, 31, 5),
        (7, 35, 7),
        (9, 27, 7),
        (5, 19, 8),
    ]:
        p.append(q(x, y, z, 1, 1, "#EFEBDD", "roundBrick"))
    for part in p:
        part["at"][2] += 1
    # Royal standard on the opposite side.
    p += [q(-11, 0, 6, 6, 3, T), q(-10, 1, 6, 4, 3, W), b(-8, 2, 7, 1, 1, T)]
    for y in range(6, 26, 4):
        p.append(b(-8, y, 7, 1, 1, S, "roundBrick"))
    p += [
        q(-11, 26, 7, 4, 1, G),
        b(-8, 27, 7, 1, 1, G, "convexCorner"),
        b(-11, 27, 7, 3, 1, B),
        q(-11, 31, 7, 3, 1, G, "tile"),
    ]
    return p


def crown():
    return sorted(hall() + wings() + tower() + court(), key=lambda i: i["at"][1])
