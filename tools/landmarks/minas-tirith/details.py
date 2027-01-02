from base import b, q
from plan import F, Y, charcoal, dark, gold, grey, iv, mid, move, pale, rock, si, slate
from rings import landing, stair

forest = "#204C43"
olive = "#748846"
leaf = "#3C684B"
sage = "#57845D"


def cypress(x, y, z, n, s):
    ps = [
        q(x, y, z, 2, 2, olive if s else sage),
        b(x + s, y + 1, z, 1, 1, "#61513B", "full", "roundBrick"),
    ]
    for j in range(n):
        ps.append(
            b(
                x,
                y + 5 + 4 * j,
                z,
                2,
                2,
                forest if j == 0 else leaf if j % 2 else "#305944",
            )
        )
    ps.extend(
        [
            b(
                x,
                y + 5 + 4 * n,
                z,
                2,
                2,
                sage if s else leaf,
                "full",
                "convexCorner",
                s,
            ),
            b(
                x + 1 - s,
                y + 9 + 4 * n,
                z + 1,
                1,
                1,
                sage if not s else leaf,
                "full",
                "convexCorner",
            ),
        ]
    )
    return ps


def belfry(x, y, z, n, style):
    # A hollow lancet chamber and a four-sided spire.
    ps = []
    c = slate if style != 1 else "#879BAA"
    for j in range(n):
        ps.append(b(0, j * 4, 0, 4, 4, mid if j == 0 else pale if j % 3 == 1 else iv))
    base = n * 4
    ps.extend(
        [q(0, base, 0, 4, 4, si), q(0, base + 1, 0, 4, 4, gold if style == 2 else mid)]
    )
    k = base + 2
    for j in (0, 4):
        for u in (0, 3):
            for t in (0, 3):
                ps.append(b(u, k + j, t, 1, 1, iv))
        ps.append(b(1, k + j, 1, 2, 2, dark))
        if j == 0:
            for u in (0, 3):
                ps.append(b(1, k, u, 2, 1, dark))
                ps.append(b(u, k, 1, 1, 2, dark))
    ps.append(b(0, k + 8, 0, 4, 4, iv))
    ps.append(q(0, k + 12, 0, 4, 4, mid))
    k += 13
    for a, t, d in [(0, 0, 0), (2, 0, 1), (2, 2, 2), (0, 2, 3)]:
        ps.append(b(a, k, t, 2, 2, c, "full", "convexCorner", d))
    if style in (1, 2):
        ps.append(b(1, k + 4, 1, 2, 2, c))
        k += 4
    ps.append(b(1, k + 4, 1, 2, 2, dark, "full", "convexCorner", 0))
    ps.append(
        b(2, k + 8, 2, 1, 1, gold if style == 2 else si, "full", "convexCorner", 0)
    )
    return move(ps, x, y, z)


def rear():
    ps = []
    # Great paired lancets and pinnacles on the rear elevation of the citadel.
    for x in range(-36, 36, 4):
        height = 44 if -23 < x < 20 else 48
        for k in range(0, height - 4, 4):
            col = mid if k == 0 else pale if k < 12 else dark if k < height - 8 else si
            ps.append(b(x, k, -34, 4, 1, col))
            for t in (x, x + 3):
                ps.append(b(t, k, -36, 1, 2, iv if k else si))
        ps.append(b(x, height - 4, -35, 4, 2, iv, "full", "archBrick"))
        ps.append(q(x, height, -35, 4, 2, si, "tile"))
    for i, x in enumerate([-39, -24, -10, 6, 20, 35]):
        ps += belfry(x, 0, -40, 14 if i in (0, 5) else 12, 1 if i in (1, 4) else 2)
    for x in (-5, 1):
        ps += belfry(x, 0, -40, 9, 0)
    # The two sentry pinnacles at the mouth of the high walk.
    for s in [-1, 1]:
        ps += belfry(s * 15 - 2, 0, 12, 8, 2)
        for z in range(-29, 6, 8):
            ps += cypress(s * 39 - 1, 0, z, 5 + (z % 3), int(s > 0))
    return move(ps, 0, 256, 0)


def outline_tower(x, y, z, offset):
    p = []
    for k in range(offset):
        p.append(b(x, y + 4 * k, z, 2, 2, mid if k == 0 else pale if k % 4 else si))
    y += 4 * offset
    p += [
        b(x, y, z, 2, 2, dark),
        q(x, y + 4, z, 2, 2, gold),
        b(x, y + 5, z, 2, 2, iv),
        b(x, y + 9, z, 2, 2, slate, "full", "convexCorner", 0),
        b(x + 1, y + 13, z + 1, 1, 1, gold),
    ]
    return p


def portals():
    ps = []
    for i in range(7):
        y = Y[i]
        z = F[i]
        a, u = landing(i)
        for k in [a, a + 6]:
            for j in range(6):
                ps.append(b(k, y + 4 * j, z, 1, 1, mid if not j else iv))
        ps.append(b(a, y + 24, z, 7, 1, iv, "full", "archBrick"))
        ps.extend(
            [
                q(a, y + 28, z, 7, 2, si),
                q(a, y + 29, z, 7, 2, gold),
                b(a + 1, y + 30, z, 5, 2, slate, "full", "ridgeTile"),
            ]
        )
        for k in (a, a + 6):
            ps.extend(
                [
                    b(k, y + 30, z, 1, 2, iv),
                    b(k, y + 34, z, 1, 2, slate, "full", "ridgeTile", 1),
                ]
            )
        # outside edge of each flight, raised handrail and carved landing
        x, s = stair(i)
        for j in range(18):
            u = x + s * j
            t = y - 34 + 2 * j
            ps.extend([b(u, t, z + 6, 1, 1, si), q(u, t + 4, z + 6, 1, 1, iv, "tile")])
        ps.extend([b(a, y, z + 6, 7, 1, si), q(a, y + 4, z + 6, 7, 1, iv, "tile")])
        ps += outline_tower(a + (5 if s > 0 else 0), y - 36, z + 7, 10)
    return ps


def approach():
    # An outer bailey surrounding the first stair, open on the gate axis.
    ps = []
    for x, z, w, d in [
        (-44, 170, 2, 17),
        (-42, 185, 4, 2),
        (-14, 185, 24, 2),
        (10, 170, 2, 17),
    ]:
        for j in range(7):
            ps.append(
                b(x, 4 + 4 * j, z, w, d, [charcoal, rock, grey, grey, mid, pale, iv][j])
            )
        ps.append(q(x, 32, z, w, d, mid))
        for j in range(0, max(w, d), 4):
            ps.append(b(x + (j if w > d else 0), 33, z + (j if w < d else 0), 2, 2, iv))
    for x in [-42, 6]:
        ps += belfry(x, 4, 181, 9, 2)
    for x, d in [(-41, 9), (-19, 25)]:
        ps.extend([q(x, 4, 191, d, 8, iv), q(x + 1, 5, 192, d - 2, 6, "#78985F")])
        for a in range(x + 2, x + d - 3, 5):
            ps += cypress(a, 6, 194, 3 if a % 2 else 4, a % 2)
    return ps
