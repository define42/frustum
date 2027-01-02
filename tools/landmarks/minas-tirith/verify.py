"""Walk the full graph and check each facing through the Frustum MCP."""

import itertools
from collections import defaultdict


def traverse(data):
    root = tuple(data["routes"][0]["points"][0])
    graph = defaultdict(set)
    for route in data["routes"]:
        pts = list(map(tuple, route["points"]))
        if route["kind"] == "ring":
            assert pts[0] == pts[-1] and len(pts) == len(set(pts)) + 1
        for a, b in itertools.pairwise(pts):
            assert abs(a[0] - b[0]) + abs(a[2] - b[2]) == 1 and abs(a[1] - b[1]) <= 2
            graph[a].add(b)
            graph[b].add(a)
    edges = {(a, b) for a in graph for b in graph[a]}
    stack = [root]
    path = []
    while stack:
        a = stack[-1]
        if graph[a]:
            b = min(graph[a])
            graph[a].remove(b)
            stack.append(b)
        else:
            path.append(stack.pop())
    assert path[0] == path[-1] == root
    assert len(path) == len(edges) + 1 and set(itertools.pairwise(path)) == edges
    return path


def directions(routes):
    allpts = {}
    for r in routes:
        for a, b in zip(r["points"], r["points"][1:]):
            for d in (0, 2) if a[2] != b[2] else (1, 3):
                for p in (a, b):
                    allpts[(*p, d)] = r["name"]
    return allpts
