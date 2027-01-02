import math

from base import b, q, slope
from plan import F, Y, gold, iv, mid, pale, rock
from rings import points, route


def spine():
    # The prow has six great rock piers. Each upper street passes under the span above it.
    stone = [
        "#50606D",
        "#697C89",
        "#667886",
        "#465968",
        "#546473",
        "#75858D",
        "#63737E",
        "#405566",
        "#526473",
        "#566B74",
    ]
    ps = []

    def ledge(z):
        return 8 if z < 54 else 7 if z < 94 else 6 if z < 130 else 5 if z < 154 else 4

    for j, z in enumerate(range(26, 158, 4)):
        i = (169 - z) // 24
        assert i >= 0
        gap = F[i] - 12 <= z < F[i]
        lo = Y[i] + 28 if gap else Y[i]
        w = ledge(z)

        def half(k, w=w, j=j):
            if k >= 61:
                return w
            return max(
                3,
                min(
                    8,
                    w
                    - (j % 3 == 2)
                    + round(
                        0.83 * math.cos(0.23 * k + 1.6 * j)
                        + 0.57 * math.sin(0.5 * k - 0.3 * j)
                    ),
                ),
            )

        for y in range(lo, 252, 4):
            k = y // 4
            l, u = half(k), half(k + 1)
            if gap and y == lo:
                l = w - 1
            if y == lo:
                l = max(l, u)
            if z == F[i] - 16 and i and y == Y[i] + 20:
                l = u = w
            a = z
            d = 4
            if not gap:
                if z == F[i] - 16 and i and y == Y[i] + 24:
                    d = 2
                if z == F[i + 1] and i < 5 and y == Y[i + 1] + 24:
                    a += 2
                    d = 2
            col = stone[(j * 7 + k // 6 + int(2 * math.sin(0.38 * k + j))) % len(stone)]
            if l == u:
                ps.append(b(-l, y, a, 2 * l, d, col))
            else:
                m = min(l, u)
                n = max(l, u)
                ps.append(b(1 - m, y, a, 2 * m - 2, d, col))
                shape = "slope" if l > u else "invertedSlope"
                ps.extend(
                    [
                        slope(-n, y, a, n - m + 1, d, col, 3, shape),
                        slope(m - 1, y, a, n - m + 1, d, col, 1, shape),
                    ]
                )
    for i in range(1, 6):
        y = Y[i] + 24
        a = F[i] - 14
        w = ledge(a)
        ps.append(b(1 - w, y, a, 2 * w - 2, 16, rock))
        for s in [-w, w - 1]:
            ps.append(b(s, y, a, 1, 16, mid, "full", "archBrick", 1))
    return ps


def promenade():
    ps = []
    for z, e, w in [
        (26, 42, 8),
        (42, 54, 8),
        (54, 74, 7),
        (74, 94, 7),
        (94, 112, 6),
        (112, 130, 6),
        (130, 146, 5),
        (146, 154, 5),
        (154, 158, 4),
    ]:
        ps.append(b(-w, 252, z, 2 * w, e - z, iv))
        for x in [-w, w - 1]:
            ps.append(b(x, 256, z, 1, e - z, pale))
            ps.append(q(x, 260, z, 1, e - z, iv, "tile"))
            for a in range(z + 3, e - 1, 10):
                u = -w + 1 if x < 0 else w - 2
                ps.extend([b(u, 256, a, 1, 2, mid), q(u, 260, a, 1, 2, iv, "tile")])
    ps.extend([b(-3, 256, 157, 6, 1, pale), q(-3, 260, 157, 6, 1, gold, "tile")])
    return ps


def shaft():
    return route("Walk to the point", "court", 6, points((0, 256, 20), (0, 256, 153)))
