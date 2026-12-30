import functools

from base import b, q
from plan import (
    B,
    F,
    M,
    Y,
    boxes,
    charcoal,
    dark,
    grey,
    iv,
    mid,
    pale,
    rect,
    road,
    rock,
    shrink,
    si,
    stone,
)


def stair(i):
    if not i:
        return -19, 1
    return (13, 1) if i % 2 else (-14, -1)


def ascending(i):
    x, s = stair(i)
    return {
        "kind": "stairs",
        "width": 7,
        "steps": 18,
        "rise": 2,
        "tread": 1,
        "at": [min(x, x + s * 17), Y[i] - 36, F[i]],
        "direction": 1 if s == 1 else 3,
        "color": "#F0E7D7",
        "accentColor": "#C0B9AF",
        "name": "Ascent " + str(i + 1),
    }


def landing(i):
    x, s = stair(i)
    a = x + s * 21
    return a - 3, a


def rampart(i):
    y = Y[i]
    f = F[i]
    ps = []
    for x, z, w, d in boxes(B[i], 12):
        for j in range(8):
            if i == 0:
                col = (
                    charcoal,
                    "#435464",
                    rock,
                    rock,
                    "#63707C",
                    "#647786",
                    stone,
                    mid,
                )[j]
            else:
                col = (mid, "#CFD5D5", pale, "#EEECE4", iv, "#EEECE4", iv, si)[j]
            if j in [3, 4, 5] and max(w, d) >= 5:
                a = w >= d
                u, v = x + w // 2 if a else x, z if a else z + d // 2
                ps.extend(
                    [
                        b(
                            x,
                            y - 36 + 4 * j,
                            z,
                            w // 2 if a else w,
                            d if a else d // 2,
                            col,
                        ),
                        b(u, y - 36 + 4 * j, v, 1 if a else w, d if a else 1, dark),
                        b(
                            u + int(a),
                            y - 36 + 4 * j,
                            v + int(not a),
                            w - w // 2 - 1 if a else w,
                            d if a else d - d // 2 - 1,
                            col,
                        ),
                    ]
                )
            else:
                ps.append(b(x, y - 36 + 4 * j, z, w, d, col))
    a, _ = landing(i)
    for j in range(9):
        ps.append(
            b(a, y - 36 + 4 * j, f, 7, 7, mid if j == 0 else pale if j < 8 else road)
        )
    return ps


def floor(i):
    y = Y[i]
    d = (M[i] - M[i + 1]) | B[i + 1]
    groups = []
    if i == 6:
        lawn = {
            (x, z)
            for x, z in d
            if abs(x + 0.5) >= 4
            and abs(z + 0.5) >= 4
            and (x + 0.5) ** 2 + (z + 0.5) ** 2 <= 18**2
        }
        groups.append((lawn, "#759553"))
        d -= lawn
    groups.append((d, "#E5E0D3" if i in [2, 4, 6] else "#DAD4C8"))
    ps = []
    for cells, col in groups:
        for x, z, w, h in boxes(cells):
            if not rect(x, z, w, h) & B[i]:
                # One vertical compressive load path per slab independent of the next terrace.
                u = x + (w - 1) // 2
                v = z + (h - 1) // 2
                for k in range(4, y - 4, 4):
                    ps.append(b(u, k, v, min(2, x + w - u), min(2, z + h - v), grey))
            ps.append(b(x, y - 4, z, w, h, col))
    return ps


def parapet(i):
    y = Y[i]
    f = F[i]
    a, _ = landing(i)
    mask = B[i] - rect(a, f - 2, 7, 2)
    if i == 6:
        mask -= rect(-9, f - 2, 18, 2)
    ps = []
    for x, z, w, d in boxes(mask, 14):
        ps.append(b(x, y, z, w, d, pale if i else grey))
        ps.append(q(x, y + 4, z, w, d, iv))
    for x, z in sorted(mask):
        if (x - z) % 4 in (0, 1):
            ps.append(b(x, y + 5, z, 1, 1, iv))
    return ps


def points(*corners):
    ps = [list(corners[0])]
    for a, height, c in corners[1:]:
        x, y, z = ps[-1]
        assert x == a or c == z
        n = abs(a - x) + abs(c - z)
        ps.extend(
            [
                [x + (a - x) * k // n, y + (height - y) * k // n, z + (c - z) * k // n]
                for k in range(1, n + 1)
            ]
        )
    return ps


def route(n, k, i, p):
    return {"name": n, "kind": k, "level": i + 1, "points": p}


@functools.lru_cache(None)
def ring(i):
    p = shrink(M[i], 5)
    edges = {}
    for x, z in p:
        if (x, z - 1) not in p:
            edges[x, z] = (x + 1, z)
        if (x + 1, z) not in p:
            edges[x + 1, z] = (x + 1, z + 1)
        if (x, z + 1) not in p:
            edges[x + 1, z + 1] = (x, z + 1)
        if (x - 1, z) not in p:
            edges[x, z + 1] = (x, z)
    start = (0, F[i] - 5)
    line = [start]
    while True:
        line.append(edges.pop(line[-1]))
        if line[-1] == start:
            break
    assert not edges
    return [[x, Y[i], z - 1] for x, z in line]


def ascent(i):
    y = Y[i] - 36
    z = F[i] + 2
    x, s = stair(i)
    _, u = landing(i)
    c = (
        [(-26, 4, 195), (-26, 4, z)]
        if not i
        else [(x - 3 * s, y, F[i - 1] - 6), (x - 3 * s, y, z)]
    )
    return points(
        *c,
        (x - s, y, z),
        (x + 17 * s, y + 36, z),
        (u, y + 36, z),
        (u, y + 36, F[i] - 6),
    )


def walk(n):
    routes = []
    for i in range(n + 1):
        a = ascent(i)
        assert a[-1] in ring(i) and (not i or a[0] in ring(i - 1))
        routes.append(
            route(
                "Great Gate" if not i else "Stair to circle " + str(i + 1),
                "stairs" if i else "gate",
                i,
                a,
            )
        )
        routes.append(
            route(
                [
                    "Outer wall",
                    "Second circle",
                    "Third circle",
                    "Fourth circle",
                    "Fifth circle",
                    "Sixth circle",
                    "Citadel wall",
                ][i],
                "ring",
                i,
                ring(i),
            )
        )
    return routes
