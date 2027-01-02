import random

from base import b, q
from details import belfry, cypress, outline_tower
from plan import F, Y, iv, mid, pale, rect, slate


def extras(i, free):
    rng = random.Random(i * 171 + 2)
    y = Y[i]
    towers = []
    grove = []
    n = 0
    t = 0
    # Landings over the lower promenade never encroach on the public street.
    free -= rect(-43, F[i] - 10, 86, 10)
    free -= rect(-38, -112, 76, 112)
    # Place civic beacons at intervals facing the wall.
    sites = sorted(free)
    rng.shuffle(sites)
    chosen = []
    for x, z in sites:
        if not rect(x, z, 4, 4) <= free:
            continue
        if any((x - a) ** 2 + (z - b) ** 2 < 40**2 for a, b in chosen):
            continue
        towers += belfry(x, y, z, rng.randint(9, 14), rng.randrange(3))
        chosen.append((x, z))
        free -= rect(x - 1, z - 1, 6, 6)
        t += 1
        if t == [13, 11, 9, 7, 5, 4][i]:
            break
    # Dark spires punctuate the stepped silhouette. Plant slender cypresses
    # in groups where the party walls leave a pocket along the street.
    for x, z in sites:
        if not rect(x, z, 2, 2) <= free or z < -68:
            continue
        if any((x - a) ** 2 + (z - b) ** 2 < 25 for a, b in chosen):
            continue
        if rng.random() < 0.14 and all(
            (x - a) ** 2 + (z - b) ** 2 > 225 for a, b in chosen
        ):
            towers += outline_tower(x, y, z, rng.randrange(9, 15))
        else:
            grove += cypress(x, y, z, rng.choice([3, 3, 4, 5, 6, 7]), rng.randrange(2))
            n += 1
        free -= rect(x - 2, z - 2, 6, 6)
        chosen.append((x, z))
        if n == [45, 38, 34, 27, 22, 18][i]:
            break
    print(i, t, "towers", n, "trees", flush=True)
    return towers, grove


def terraces():
    # Rear of the curtain walls. Short pilasters and standards set back from the walk.
    ps = []
    for i in range(1, 7):
        y = Y[i - 1]
        z = -30 - (80 - 10 * i)
        for x in range(-32, 33, 8):
            for j in range(9):
                ps.append(
                    b(
                        x - 1,
                        y + j * 4,
                        z - 2,
                        2,
                        2,
                        mid if j == 0 else pale if j in (1, 7) else iv,
                    )
                )
            ps.append(q(x - 1, y + 36, z - 2, 2, 2, mid))
            ps.append(b(x - 1, y + 37, z - 2, 2, 2, iv))
            if x % 16 == 0:
                ps.append(
                    b(x - 1, y + 41, z - 2, 2, 2, slate, "full", "convexCorner", 0)
                )
    return ps
