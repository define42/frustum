import math

from base import b, q

iv = "#F5F2E5"
pale = "#E1E3DE"
mid = "#AFBAC0"
si = "#D6DCE0"
gold = "#C69C4B"
dark = "#263B51"
blue = "#1C4E77"
slate = "#536A7D"
road = "#D4C9B6"
stone = "#808A93"
grey = "#73828B"
rock = "#566675"
charcoal = "#354656"
sky = "#ADC0C9"
F = [170 - 24 * i for i in range(7)]
Y = [40 + 36 * i for i in range(7)]


def rect(x, z, w, d):
    return {(u, v) for u in range(x, x + w) for v in range(z, z + d)}


def mask(i):
    if i == 7:
        return set()
    r = F[i]
    h = 80 - i * 10
    M = set()
    for x in range(-32 - r, 32 + r, 2):
        u = max(abs(x + 1) - 32, 0) / r
        m = math.sqrt(max(0, 1 - u * u))
        a = 2 * round(r * m / 2)
        l = 2 * round(h * m / 2)
        M.update(rect(x, -30 - l, 2, 30 + l + a))
    return M


M = [mask(i) for i in range(8)]


def shrink(cells, m):
    return {
        (x, z)
        for x, z in cells
        if all((x + i, z + j) in cells for i in (m, -m) for j in (m, -m))
    }


B = [c - shrink(c, 1) for c in M]


def boxes(cells, n=22):
    pool = set(cells)
    for x, z in sorted(cells, key=lambda p: (-p[1], p[0])):
        if (x, z) not in pool:
            continue
        w = d = 1
        while (x + w, z) in pool and w < n:
            w += 1
        while d < n and all((u, z - d) in pool for u in range(x, x + w)):
            d += 1
        pool.difference_update(rect(x, z + 1 - d, w, d))
        yield x, z + 1 - d, w, d


def move(parts, dx, dy, dz):
    return [
        dict(p, at=[p["at"][0] + dx, p["at"][1] + dy, p["at"][2] + dz]) for p in parts
    ]


def foundation():
    # Brace each seam beneath the plinth. The assembly can be hollow above.
    ps = []
    owner = {}
    joined = set()
    used = set()

    def record(x, z, w, d, t):
        owner.update(dict.fromkeys(rect(x, z, w, d), t))

    record(-44, 170, 56, 30, 0)
    for j, (x, z, w, d) in enumerate(boxes(M[0], 26), 1):
        ps.append(b(x, 0, z, w, d, rock))
        record(x, z, w, d, j)
    for x, z in sorted(M[0]):
        for u, v in [(x + 1, z), (x, z + 1)]:
            if (u, v) not in owner:
                continue
            a = owner[x, z]
            c = owner[u, v]
            if a == c or (a, c) in joined:
                continue
            if (u, v) in used or (x, z) in used:
                continue
            ps.append(q(x, -1, z, 1 + u - x, 1 + v - z, charcoal))
            used.update([(x, z), (u, v)])
            joined.add((a, c))
    return ps
