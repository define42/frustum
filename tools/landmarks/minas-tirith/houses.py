"""Enterable houses for the White City. The public doorway faces +Z."""

from base import b, q, slope

# Ashlar, foundation, slate, lead flashing.
STONE = [
    ("#F5F0DE", "#BAB6A6", "#37475A", "#607283"),
    ("#E4E2D9", "#B0B5B8", "#283946", "#556779"),
    ("#F6EFD9", "#C7BFA7", "#415465", "#647586"),
    ("#E9E8DA", "#B3B7AE", "#334558", "#546982"),
    ("#F2EDE3", "#C0BAB3", "#405464", "#637987"),
    ("#F9F4E6", "#D2C7AE", "#273949", "#485E73"),
]
WHITE = "#FFFDF1"
GLASS = "#182A39"
OCHRE = "#C5974D"
SOOT = "#293846"
BANNER = "#204967"


def house(index, w, d):
    """A six-stud-wide central passage is left open to Z=2, up to 22 Quads."""
    if w not in (10, 12, 14, 16) or d not in (8, 10, 12):
        raise ValueError("Use width 10, 12, 14 or 16 and depth 8, 10 or 12")
    stone, base, roof, lead = STONE[index % len(STONE)]
    v = index % 8
    n = w // 2
    pier = n - 3
    parts = []

    def side(x, l):
        return [(x, l), (w - x - l, l)]

    # Hollow lower storey. A deep stone jamb frames each side of the door,
    # leaving a straight, studded path at floor level even in the small houses.
    for y in range(0, 20, 4):
        color = base if not y else stone
        if y in (8, 12, 16) and v % 2 == 0:
            parts.extend(
                [
                    b(0, y, 0, n - 1, 1, stone),
                    b(n + 1, y, 0, n - 1, 1, stone),
                    b(n - 1, y, 0, 2, 1, BANNER if y != 16 else OCHRE),
                ]
            )
        else:
            parts.append(b(0, y, 0, w, 1, color))
        for x, _ in side(0, 1):
            if y not in (8, 12, 16):
                parts.append(b(x, y, 1, 1, d - 3, color))
            else:
                # Deep, narrow leaded lights. Occasionally a lit window.
                for z, depth, paint in [
                    (1, 1, stone),
                    (2, 1, GLASS),
                    (3, d - 7, stone),
                    (d - 4, 1, GLASS),
                    (d - 3, 1, stone),
                ]:
                    if v == 5 and paint == GLASS and z == 2:
                        paint = "#DBA358"
                    parts.append(b(x, y, z, 1, depth, paint))
        for x, _ in side(0, pier):
            if y == 0:
                parts.append(b(x, y, d - 2, pier, 2, base))
                continue
            post = n - 4 if x == 0 else n + 3
            wall = x if x == 0 else x + 1
            if y in (8, 12, 16) and pier >= 3:
                # One tall side light on each shoulder of the arch.
                glass = wall + 1 if x == 0 else wall + pier - 3
                if glass > wall:
                    parts.append(b(wall, y, d - 2, glass - wall, 2, stone))
                parts.append(b(glass, y, d - 2, 1, 2, GLASS))
                if glass < wall + pier - 2:
                    parts.append(
                        b(glass + 1, y, d - 2, wall + pier - 2 - glass, 2, stone)
                    )
            else:
                parts.append(b(wall, y, d - 2, pier - 1, 2, color))
            if v in (1, 4, 6):
                parts.extend(
                    [
                        b(post, y, d - 2, 1, 1, stone),
                        b(post, y, d - 1, 1, 1, WHITE, shape="roundBrick"),
                    ]
                )
            else:
                parts.append(b(post, y, d - 2, 1, 2, WHITE))
    # Springing stones, keystones and the high vault above the entrance.
    for y in (20, 21, 22, 26):
        make = q if y < 22 else b
        paint = base if y == 20 else WHITE if y == 21 else stone
        parts.extend(
            [
                make(0, y, 0, w, 1, paint),
                make(0, y, 1, 1, d - 3, paint),
                make(w - 1, y, 1, 1, d - 3, paint),
            ]
        )
        if y < 22:
            for x, width in side(0, pier):
                parts.append(make(x, y, d - 2, width, 2, paint))
        else:
            pointed = v not in (1, 5)
            for x, width in side(0, pier - int(not pointed or y == 22)):
                parts.append(b(x, y, d - 2, width, 2, paint))
            if y == 22 and pointed:
                parts.extend(
                    [
                        slope(n - 4, y, d - 2, 2, 2, WHITE, 1, "invertedSlope"),
                        slope(n + 2, y, d - 2, 2, 2, WHITE, 3, "invertedSlope"),
                    ]
                )
            elif y == 26 and not pointed:
                parts.extend(
                    [
                        b(n - 4, y, d - 2, 3, 2, stone),
                        b(n - 1, y, d - 2, 2, 2, base),
                        b(n + 1, y, d - 2, 3, 2, stone),
                    ]
                )
            else:
                half = 3 if pointed else 4
                parts.append(
                    b(n - half, y, d - 2, 2 * half, 2, WHITE, shape="archBrick")
                )
    parts.append(q(0, 30, 0, w, d, base))
    # Alternate the ridge orientation, high clerestory, turret and chimney.
    transverse = v in (1, 3, 5, 7)
    tower = v in (2, 7)
    high = v in (1, 5)
    y = 31
    if high:
        for h in [31, 35]:
            parts.extend(
                [
                    b(0, h, 0, w, 1, stone),
                    b(0, h, 1, 1, d - 2, stone),
                    b(w - 1, h, 1, 1, d - 2, stone),
                ]
            )
            for x in range(w):
                paint = (
                    GLASS
                    if 0 < x < w - 1 and (x if x < n else w - 1 - x) % 2
                    else WHITE
                )
                parts.append(b(x, h, d - 1, 1, 1, paint))
        parts.append(q(0, 39, 0, w, d, WHITE))
        y = 40
    cut = 4 if tower else 0
    if tower:
        # Projecting civic turret, joined by a lean-to over the rear gallery.
        parts.append(slope(0, 31, 0, 4, d - 4, lead, 3))
        for h in [31, 35, 39, 43]:
            if h < 39:
                parts.append(b(0, h, d - 4, 4, 4, stone))
            else:
                parts.extend(
                    [
                        b(0, h, d - 4, 4, 1, stone),
                        b(0, h, d - 3, 1, 2, WHITE),
                        b(3, h, d - 3, 1, 2, WHITE),
                        b(0, h, d - 1, 1, 1, WHITE),
                        b(3, h, d - 1, 1, 1, WHITE),
                        b(1, h, d - 1, 2, 1, GLASS),
                    ]
                )
        parts.extend(
            [
                q(0, 47, d - 4, 4, 4, base),
                b(0, 48, d - 1, 4, 1, WHITE, shape="archBrick"),
                b(0, 48, d - 4, 4, 3, stone),
                q(0, 52, d - 4, 4, 4, WHITE),
            ]
        )
        for dx, dz, t in [(0, 0, 0), (2, 0, 1), (2, 2, 2), (0, 2, 3)]:
            parts += [
                slope(dx, 53, d - 4 + dz, 2, 2, roof, t, "convexCorner"),
                slope(1 + dx // 2, 57, d - 3 + dz // 2, 1, 1, lead, t, "convexCorner"),
            ]
    span = d if transverse else w - cut
    run = w - cut if transverse else d

    def top(u, h, z, a, length, paint, shape="brick", turn=0, quad=False):
        if a == 0 or length == 0:
            return
        x = 0
        if transverse:
            x, z, a, length = z, u, length, a
            if shape == "slope":
                turn = 2 if turn == 1 else 0
            elif shape == "archBrick":
                turn = 1
            elif shape == "ridgeTile":
                turn = 0
        else:
            x = u
        parts.append(
            b(cut + x, h, z, a, length, paint, "quad" if quad else "full", shape, turn)
        )

    # Each roof panel sits on the rising studded seam of the previous one.
    # The hollow gables carry only their window and stone tracery.
    for i in range(span // 2 - 1):
        g = y + 4 * i
        for u, turn in [(i, 3), (span - 2 - i, 1)]:
            top(u, g, 0, 2, run - 1, roof, "slope", turn)
            top(u, g, run - 1, 2, 1, lead if transverse else WHITE, "slope", turn)
        width = span - 4 - 2 * i
        if not width:
            continue
        top(i + 2, g, 0, width, 1, stone)
        # Recessed Gothic lancet ending in a cut stone arch.
        head = min(3, (span - 8) // 2)
        if 0 <= i <= head:
            if i == head:
                top(i + 2, g, run - 1, (width - 4) // 2, 1, stone)
                top(span // 2 - 2, g, run - 1, 4, 1, WHITE, "archBrick")
                top(span // 2 - 1, g, run - 2, 2, 1, GLASS)
                top(span // 2 + 2, g, run - 1, (width - 4) // 2, 1, stone)
            else:
                top(i + 2, g, run - 1, (width - 2) // 2, 1, stone)
                top(span // 2 - 1, g, run - 2, 2, 2, GLASS)
                top(span // 2 + 1, g, run - 1, (width - 2) // 2, 1, stone)
        else:
            top(i + 2, g, run - 1, width, 1, stone if v % 3 else base)
    cap = y + 2 * span - 4
    chimney = not tower and cap <= 55 and v != 4
    start = 2 if chimney else 0
    top(span // 2 - 1, cap, start, 2, run - start, lead, "ridgeTile", 1, True)
    if chimney:
        top(span // 2 - 1, cap, 0, 2, 2, stone)
        top(span // 2 - 1, cap + 4, 0, 2, 2, base, quad=True)
        top(span // 2 - 1, cap + 5, 0, 2, 2, SOOT, "tile", quad=True)
    return sorted(parts, key=lambda p: p["at"][1])
