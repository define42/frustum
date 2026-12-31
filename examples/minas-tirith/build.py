"""Rebuild Minas Tirith using an installed frustum-mcp server over stdio."""

import argparse
import asyncio
import base64
import gzip
import json
from pathlib import Path

import crown
import highspire
from base import b, q
from blade import promenade, shaft, spine
from details import approach, portals, rear
from gate import gate
from mcp.client.stdio import stdio_client
from palace import council, galleries, tours
from plan import foundation, move
from quarters import lot
from rings import ascending, floor, parapet, rampart, walk
from scenery import extras, terraces
from verify import directions, traverse

from mcp import ClientSession, StdioServerParameters


def write_viewers(folder, history, data):
    """Embed the same instanced model in both offline pages."""
    packed = gzip.compress((folder / "city.glb").read_bytes(), compresslevel=6, mtime=0)
    model = base64.b64encode(packed).decode("ascii")
    stages = [
        {"n": s["brickCount"], "t": s["triangles"], "name": s["stage"]} for s in history
    ]
    for filename, tag, content in (
        ("replay.html", "__STAGES__", stages),
        ("walk.html", "__ROUTES__", data),
    ):
        template = Path(__file__).with_name(filename).read_text(encoding="utf-8")
        payload = json.dumps(content, separators=(",", ":")).replace("<", "\\u003c")
        html = template.replace("__MODEL__", model).replace(tag, payload)
        (folder / filename).write_text(html, encoding="utf-8")
        print(folder / filename, flush=True)


async def build(session, folder, verify):
    async def call(tool, **kw):
        reply = await session.call_tool(tool, kw)
        if reply.isError:
            raise RuntimeError(tool, reply.content[0].text)
        return reply.structuredContent

    async def add(parts):
        await call("add_bricks", bricks=parts)

    async def step(title):
        stats = await call("get_statistics")
        print(title, stats["brickCount"], "pieces", flush=True)
        history.append(
            {
                "stage": title,
                "brickCount": stats["brickCount"],
                "triangles": stats["triangleCount"],
            }
        )

    def write(filename, content):
        (folder / filename).write_text(
            json.dumps(content, ensure_ascii=False), encoding="utf-8"
        )

    history = []
    await call("create_model", name="Minas Tirith")
    await add(
        [
            b(-44, 0, 170, 28, 30, "#C9BCA7"),
            b(-16, 0, 170, 28, 30, "#DACFBA"),
            q(-22, -1, 182, 12, 4, "#546679"),
        ]
    )
    await add(move(gate(), -26, 4, 186))
    visitor = await call(
        "add_minifigure",
        at=[-26, 4, 195],
        color="#234670",
        legColor="#31394C",
        armColor="#B8B8AD",
        headColor="#EEB376",
        hairStyle="bun",
        pose="standing",
        direction=1,
    )
    await step("Great Gate and minifigure")
    await add(foundation())
    await step("Interlocked foundation")
    for i in range(7):
        await add(rampart(i))
        await add(floor(i))
        await add(parapet(i))
        await call(
            "generate_assembly", requireConnected=True, components=[ascending(i)]
        )
        await step(f"Circle {i + 1}")
    await add(spine())
    await add(promenade())
    await step("Prow and tunnels")
    routes = walk(6) + [shaft()]
    towers = []
    trees = []
    for i in range(6):
        parts, homes, _, free = lot(i)
        routes.extend(homes)
        await add(parts)
        await step(f"Houses on circle {i + 1}")
        more_towers, more_trees = extras(i, free)
        towers.extend(more_towers)
        trees.extend(more_trees)
    await add(council() + galleries() + move(crown.court(), 0, 256, 0))
    routes += tours()
    await step("Court, hall and archives")
    await add(move(highspire.tower(), 0, 276, -24))
    await step("White Tower")
    await add(rear())
    await step("Citadel façade")
    await add(approach() + portals())
    await step("Seven gates and bailey")
    await add(towers + terraces())
    await add(trees)
    await step("Beacons and gardens")
    validation = await call("validate_model")
    if not validation["valid"]:
        raise ValueError(validation)
    for fmt in ["json", "glb"]:
        saved = await call("export_model", format=fmt, name="city")
        target = folder / ("city." + fmt)
        file = Path(saved["path"])
        if file != target:
            file.replace(target)
    data = {"visitorId": visitor["instanceId"], "routes": routes}
    # Multiplayer supplies its own players. Preserve the editable blueprint
    # format, including the original IDs of every remaining part.
    city = json.loads((folder / "city.json").read_bytes())
    city["parts"] = [p for p in city["parts"] if p["instanceId"] != data["visitorId"]]
    scenery = json.dumps(city, separators=(",", ":"), ensure_ascii=False) + "\n"
    (folder / "minas-tirith.json.gz").write_bytes(
        gzip.compress(scenery.encode(), compresslevel=9, mtime=0)
    )
    write("routes.json", data)
    write("stages.json", history)
    path = traverse(data)
    write_viewers(folder, history, data)
    print(len(set(path)), "connected locations")
    if not verify:
        return
    tests = []

    async def inspect(stops, lift):
        report = await call(
            "validate_route",
            instanceId=data["visitorId"],
            stops=stops,
            figure={"hairStyle": "bun"},
            liftLayers=lift,
        )
        tests.append(report)
        if not report["valid"]:
            raise ValueError(report["failures"])

    # Test each directed edge with a lifted figure. Adjacent batches share an endpoint.
    for start in range(0, len(path) - 1, 511):
        await inspect([{"at": list(p)} for p in path[start : start + 512]], 2)
    facing = [{"at": list(p[:3]), "direction": p[3]} for p in directions(routes)]
    for start in range(0, len(facing), 512):
        await inspect(facing[start : start + 512], 0)
    write("checks.json", tests)
    print("All routes and headings clear.")


async def run():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path, help="Path to the frustum-mcp executable")
    parser.add_argument(
        "output", type=Path, help="New directory for the generated files"
    )
    parser.add_argument(
        "--verify", action="store_true", help="Also perform all minifigure walk tests"
    )
    args = parser.parse_args()
    folder = args.output.resolve()
    folder.mkdir(parents=True, exist_ok=False)
    params = StdioServerParameters(
        command=str(args.server.resolve()),
        args=["--no-preview", "--output-dir", str(folder)],
    )
    async with stdio_client(params) as (r, w), ClientSession(r, w) as c:
        await c.initialize()
        await build(c, folder, args.verify)


if __name__ == "__main__":
    asyncio.run(run())
