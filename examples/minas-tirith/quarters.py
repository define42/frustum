import random

from base import turn
from houses import house
from plan import B, F, M, Y, move, rect
from rings import ascending, ascent, landing, points, ring, route


def clearance(line, y):
    cells = set()
    for x, k, z in line:
        if y <= k < y + 36:
            cells.update(rect(x - 2, z - 2, 5, 6))
    return cells


def area(i):
    y = Y[i]
    free = M[i] - M[i + 1] - B[i] - clearance(ring(i), y)
    free -= rect(-9, 26, 18, 140)
    free -= clearance(ascent(i), y)
    if i < 6:
        free -= clearance(ascent(i + 1), y)
        a, _ = landing(i + 1)
        free -= rect(a, F[i + 1], 7, 7)
        x = ascending(i + 1)["at"][0]
        free -= rect(x, F[i + 1], 18, 7)
        free -= rect(-40, F[i + 1], 80, 9)
    return free


def lot(i):
    free = area(i)
    ps = []
    homes = []
    lots = []
    rng = random.Random(938 + i)
    for pos in ring(i)[:-1]:
        x, y, z = pos
        if z < -63:
            continue
        options = []
        if z > 0:
            options.append(0)
        if abs(x) >= 32:
            options.append(1 if x < 0 else 3)
        if abs(x) - 32 > z or z < 0:
            options.reverse()
        if not options:
            continue
        found = False
        for t in options:
            dx, dz = [(0, 1), (-1, 0), (0, -1), (1, 0)][t]
            w0 = rng.choice([10, 12, 12, 14, 14, 16])
            d0 = rng.choice([10, 12, 12])
            for gap in range(3, 14):
                cx = x - dx * gap
                cz = z + 1 - dz * gap
                if (cx, cz) not in free or (cx - dx * 7, cz - dz * 7) not in free:
                    continue
                for w in range(w0, 9, -2):
                    if found:
                        break
                    for d in range(d0, 7, -2):
                        a, bh = (w, d) if t == 0 else (d, w)
                        u = cx - a // 2 - dx * d // 2
                        v = cz - bh // 2 - dz * d // 2
                        if not all(
                            (ux, vz) in free
                            for ux in (u, u + a - 1)
                            for vz in (v, v + bh - 1)
                        ):
                            continue
                        if not rect(u, v, a, bh) <= free:
                            continue
                        # Room for a lifted figure and its hands through the approach.
                        if any(
                            (x - dx * k + j, z + 1 - dz * k + h) not in free
                            for k in range(5, gap + 1)
                            for j in range(-1, 2)
                            for h in range(-2, 2)
                        ):
                            continue
                        idx = len(homes) + 1
                        home = house(i * 31 + idx, w, d)
                        rotated = [turn(p, t) for p in home]
                        ps += move(
                            rotated,
                            u - min(p["at"][0] for p in rotated),
                            y,
                            v - min(p["at"][2] for p in rotated),
                        )
                        path = points(
                            tuple(pos), (cx - dx * (d - 3), y, cz - 1 - dz * (d - 3))
                        )
                        homes.append(
                            route(
                                [
                                    "Gate district",
                                    "Masons",
                                    "Lantern row",
                                    "Market",
                                    "Stewards",
                                    "High gardens",
                                ][i]
                                + " · "
                                + str(idx).zfill(2),
                                "house",
                                i,
                                path,
                            )
                        )
                        lots.append([u, v, a, bh, t])
                        free -= rect(u - 1, v - 1, a + 2, bh + 2)
                        free -= clearance(path, y)
                        found = True
                        break
                if found:
                    break
            if found:
                break
    return ps, homes, lots, free
