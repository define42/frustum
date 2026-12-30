import crown
from base import b, q, slope
from plan import blue, dark, gold, grey, iv, mid, move, pale, si, slate
from rings import points, route


def council():
    hall = crown.hall()
    support = [p for p in hall if p["at"][1] == 0]
    return move(
        [p for a in range(0, 20, 4) for p in move(support, 0, a, 0)]
        + move(hall, 0, 20, 0),
        0,
        256,
        -24,
    )


def stairwings():
    ps = []
    # vaulted gallery on either side of the nave
    for x in [-23, 6]:
        for j in range(10):
            y = 4 * j
            ps.append(b(x, y, -33, 17, 1, si if not j else pale))
            for u in (x, x + 8, x + 16):
                ps.append(b(u, y, -32, 1, 10, iv))
            for u in [x, x + 8]:
                if j < 6:
                    for m in (1, 7):
                        ps.append(b(u + m, y, -24, 1, 3, pale))
                if j in (6, 7, 8):
                    ps.append(b(u + 1, y, -24, 7, 1, dark))
                if j == 6:
                    ps.append(b(u + 1, y, -23, 7, 1, iv))
                if j in (7, 8):
                    for t in (1, 3, 5, 7):
                        ps.append(b(u + t, y, -23, 1, 1, iv))
                if j == 9:
                    ps.append(b(u + 1, y, -24, 7, 2, iv))
            for u in (x, x + 8, x + 16):
                ps.append(b(u, y, -22, 1, 2, si if j == 0 else iv))
        for u in [x, x + 8]:
            ps.append(b(u + 1, 24, -22, 7, 1, pale, "full", "archBrick"))
        ps.append(q(x, 40, -33, 17, 12, mid))
        ps.append(q(x, 41, -33, 17, 12, iv))
        for k in range(5):
            y = 42 + 4 * k
            ps.extend(
                [
                    slope(x, y, -33 + k, 17, 2, dark, 0),
                    slope(x, y, -23 - k, 17, 2, "#3A4B5A", 2),
                ]
            )
            if k < 4:
                ps.append(b(x, y, -31 + k, 17, 8 - k * 2, slate))
        ps.append(q(x, 62, -28, 17, 2, grey, "ridgeTile"))
    return ps


def sidehall(cx):
    ps = []
    # A processional aisle with tall, narrow glazed lancets, recessed behind piers.
    for j in range(11):
        y = 4 * j
        ps.append(b(cx - 7, y, -33, 14, 2, mid if j == 0 else pale))
        for s in (-1, 1):
            x = cx - 7 if s < 0 else cx + 5
            for z in range(-31, 5, 4):
                ps.append(b(x, y, z, 2, 2, si if not j else iv))
                if j in (0, 1, 6, 10):
                    ps.append(b(x, y, z + 2, 2, 2, pale if j else mid))
                else:
                    ps.append(
                        b(
                            x + (s < 0),
                            y,
                            z + 2,
                            1,
                            2,
                            "#203349" if j in (3, 4, 5, 7, 8, 9) else grey,
                        )
                    )
            u = cx - 7 if s < 0 else cx + 3
            ps.append(
                b(
                    u + int(j == 6 and s == 1),
                    y,
                    5,
                    4 - int(j == 6),
                    2,
                    pale if j else mid,
                )
            )
            ps.append(
                b(
                    u + int(j == 6 and s == 1),
                    y,
                    7,
                    4 - int(j == 6),
                    1,
                    iv if j < 3 or j in (6, 10) else dark,
                )
            )
            for a in (u, u + 3):
                ps.append(b(a, y, 8, 1, 1, iv))
        if j == 6:
            ps.append(b(cx - 4, y, 5, 8, 3, iv, "full", "archBrick"))
        if j >= 7:
            ps.append(
                b(cx - 3, y, 5, 6, 4 if j == 7 else 3, iv if j in (7, 10) else si)
            )
        if j in (8, 9):
            ps.append(b(cx - 3, y, 8, 6, 1, pale if j != 8 else blue))
    for z, d in [(-33, 20), (-13, 22)]:
        ps.extend([q(cx - 7, 44, z, 14, d, mid), q(cx - 7, 45, z, 14, d, iv)])
        for k in range(6):
            y = 46 + k * 4
            ps.extend(
                [
                    slope(cx - 7 + k, y, z, 2, d, "#354759", 3),
                    slope(cx + 5 - k, y, z, 2, d, "#354759", 1),
                ]
            )
            if k < 5:
                ps.append(b(cx - 5 + k, y, z, 10 - 2 * k, d, slate))
        ps.append(q(cx - 1, 70, z, 2, d, grey, "ridgeTile", 1))
    for u in (cx - 7, cx + 5):
        for z in (-33, 7):
            for j in range(5):
                ps.append(b(u, 46 + 4 * j, z, 2, 2, iv if j != 2 else grey))
            ps.append(b(u, 66, z, 2, 2, slate, "full", "convexCorner", 0))
            ps.append(b(u + 1, 70, z + 1, 1, 1, gold))
    # cut the four pinnacles out of the pitched roof strips
    fixed = []
    for p in ps:
        if p["shape"] == "slope" and p["at"][1] in (46, 50):
            if p["at"][2] == -33:
                p["at"][2] += 2
            p["size"][1] -= 2
        fixed.append(p)
    return fixed


def galleries():
    return move(stairwings() + sidehall(30) + sidehall(-30), 0, 256, 0)


def tours():
    return (
        [
            route(
                "King’s Hall and White Tree",
                "court",
                6,
                points((0, 256, 20), (0, 256, -28)),
            )
        ]
        + [
            route(name, "court", 6, points((x, 256, 20), (x, 256, -27)))
            for x, name in [(-30, "West archive"), (30, "East archive")]
        ]
        + [
            route(
                "Court of the Fountain",
                "court",
                6,
                points((-18, 256, -1), (18, 256, -1)),
            )
        ]
    )
