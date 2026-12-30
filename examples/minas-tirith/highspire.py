"""White Tower of Ecthelion, centered on the roof of the King's Hall."""

from crown import B, C, D, G, I, K, L, R, S, T, W, b, face, q


def tower():
    p = []
    # Broad, buttressed drum. Keep its front behind the hall's gable.
    for y in range(22, 46, 4):
        p += face(-1, y, 3, 2, 1, I)
        for x in (-2, 1):
            p += face(x, y, 3, 1, 1, D if 26 <= y < 38 else C)
        p += face(2, y, 2, 1, 1, W)
        for x in (-3, 2):
            p += face(x, y, 3, 1, 1, W)
        for x in (-5, 4):
            for z in (-7, -2):
                p.append(
                    b(
                        x,
                        y,
                        z,
                        1,
                        1,
                        W if y != 42 else S,
                        "brick" if y != 42 else "slope",
                        3 if x < 0 else 1,
                    )
                )
    # Launch eight blind lancets flanked by pale vertical blades.
    for y in range(46, 86, 4):
        p += face(2, y, 2, 1, 1, I)
        for x in (-2, 1):
            p += face(x, y, 3, 1, 1, K if y >= 58 else C)
        for x, w in [(-3, 1), (-1, 2), (2, 1)]:
            if y == 46:
                p += face(x, y, 3, w, 2, W, "invertedSlope", 2)
            else:
                p += face(x, y, 3, w, 2 if y < 82 else 1, W)
        if y == 82:
            for x in [-3, 0]:
                p += face(x, y, 4, 3, 1, I, "archBrick")
    p += face(-3, 86, 3, 6, 2, S, "slope", 2)
    p += face(2, 86, 2, 1, 1, W)
    # Tall, unbroken walls above the arcade. Diagonal marble pinnacles
    # continue up past the shoulder where the central shaft narrows.
    for y in range(90, 106, 4):
        p += face(-2, y, 3, 4, 1, I)
        p += face(2, y, 2, 1, 1, C)
        for x in (-3, 2):
            p += face(x, y, 3, 1, 1, W)
    p += face(-1, 106, 2, 2, 2, I, "slope", 2)
    p += face(1, 106, 1, 2, 2, C, "convexCorner", 2)
    for x, t in [(-3, 3), (1, 1)]:
        p += face(x, 106, 3, 2, 1, W, "slope", t)
        p += face(-2 if x < 0 else 1, 110, 3, 1, 1, S, "convexCorner", t)
    # Slender octagonal neck with high lights beneath the corbels.
    for y in range(110, 130, 4):
        p += face(-1, y, 2, 2, 1, D if y in (114, 118, 122) else I)
        if y == 110:
            p += face(1, y, 1, 2, 2, W, "convexInvertedSlope", 2)
        else:
            p += face(1, y, 1, 2, 2, W)
    p += face(-1, 130, 2, 2, 3, I, "invertedSlope", 2)
    p += face(2, 130, 2, 2, 2, W, "convexInvertedSlope", 2)
    p += face(1, 130, 2, 1, 2, C, "invertedSlope", 2)
    p += face(-2, 130, 2, 1, 2, C, "invertedSlope", 2)
    for y, color in [(134, T), (135, W)]:
        p.append(q(-4, y, -8, 8, 8, color))
        if y == 134:
            p += face(-2, y, 4, 4, 1, color, height="quad")
        else:
            p += face(-1, y, 4, 2, 1, W, "tile", height="quad")
            for x in (-2, 1):
                p += face(x, y, 4, 1, 1, W, height="quad")
    # The upper watch gallery, open to the light and deeply recessed.
    for y in range(136, 156, 4):
        p += face(-1, y, 3, 2, 1, K)
        for x in (-2, 1):
            p += face(x, y, 3, 1, 2, W)
        p += face(2, y, 2, 2, 2, I)
    p += face(-2, 156, 4, 4, 1, W, "archBrick")
    p += face(-2, 156, 3, 4, 1, K)
    p += face(2, 156, 2, 2, 2, W)
    p += [q(-4, 160, -8, 8, 8, S)]
    p += face(-2, 160, 4, 4, 1, W, height="quad")
    # Four rising white sentinels encircle a silver and slate spire.
    for y in (161, 165):
        p += face(3, y, 3, 1, 1, W)
    p += face(3, 169, 3, 1, 1, L, "convexCorner", 2)
    p += face(-1, 161, 2, 2, 3, R, "slope", 2)
    p += face(1, 161, 1, 2, 2, L, "convexCorner", 2)
    p += face(-2, 161, 3, 1, 2, S, "slope", 2)
    p += face(1, 161, 3, 1, 2, S, "slope", 2)
    for y in (165, 169):
        p += face(-1, y, 2, 2, 1, R)
        p += face(1, y, 1, 1, 1, L)
    p += face(-1, 173, 1, 2, 2, R, "slope", 2)
    p += face(1, 173, 1, 1, 1, L, "convexCorner", 2)
    p += [q(-2, 177, -6, 4, 4, L)]
    p += face(0, 178, 0, 2, 2, L, "convexCorner", 2)
    p += [
        b(-1, 182, -5, 2, 2, S),
        q(-1, 186, -5, 2, 2, G),
        b(0, 187, -5, 1, 1, G, "roundBrick"),
        b(0, 191, -5, 1, 1, G, "roundBrick"),
    ]
    # The blue standard of Gondor with a silver tree and a gold spearhead.
    p += [q(-5, 195, -5, 6, 1, G)]
    for j, line in enumerate(
        ["..#..", "..#..", "#.#.#", ".###.", "..#..", ".#.#.", "..#.."]
    ):
        x = 0
        while x < 5:
            end = x + 1
            while end < 5 and line[end] == line[x]:
                end += 1
            p.append(q(x - 5, 196 + j, -5, end - x, 1, W if line[x] == "#" else B))
            x = end
    p += [
        b(0, 196, -5, 1, 1, G, "roundBrick"),
        b(0, 200, -5, 1, 1, G, "roundBrick"),
        q(-5, 203, -5, 5, 1, G, "tile"),
        b(0, 204, -5, 1, 1, G, "convexCorner", 1),
    ]
    return sorted(p, key=lambda part: part["at"][1])
