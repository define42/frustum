import copy


def b(x, y, z, w, d, color, h="full", shape="brick", direction=0):
    return {
        "at": [x, y, z],
        "size": [w, d],
        "color": color,
        "height": h,
        "shape": shape,
        "direction": direction,
    }


def q(x, y, z, w, d, color, shape="brick", direction=0):
    return b(x, y, z, w, d, color, "quad", shape, direction)


def tile(x, y, z, w, d, color):
    return q(x, y, z, w, d, color, "tile")


def slope(x, y, z, w, d, color, direction=0, kind="slope"):
    return b(x, y, z, w, d, color, "full", kind, direction)


Iv = "#FFF7E4"
Wh = "#FFFDF5"
Sh = "#D3DCD7"
Tr = "#EED9B4"
Go = "#D89B32"
Br = "#825532"
Dark = "#314853"
Stone = "#BB8061"
Red = "#A9563D"
Base = "#294B51"


def turn(p, times):
    p = copy.deepcopy(p)
    x, y, z = p["at"]
    w, d = p["size"]
    for i in range(times):
        x, z, w, d = -z - d, x, d, w
    p["at"] = [x, y, z]
    p["size"] = [w, d]
    if p["shape"] not in ["tile", "brick"]:
        p["direction"] = (p["direction"] + times) % 4
    return p


def radial(parts):
    return [turn(p, i) for i in range(4) for p in parts]
