"""Measure live MCP screenshots on Linux with Python 3.10+.

Run npm run world and cargo build --locked --release -p frustum-server first.
Each phase runs a fresh loopback server and walks the same guest back and
forth. The default load sends one screenshot at a time without pauses.
Only --observers requires an extra package (websockets >= 15).
CPU includes all server threads (100% = one CPU). VmHWM is process peak RSS,
including startup and warm-up. Tick times come from the simulation itself.
"""

import argparse
import json
import math
import os
import secrets
import shutil
import subprocess
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from http.client import HTTPConnection
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]


def percentile(values, p):
    return round(sorted(values)[math.ceil(p * len(values)) - 1], 3)


def tick_stats(log, first, last):
    line = next((s for s in log.splitlines() if s.startswith("Tick trace us ")), None)
    if not line:
        raise RuntimeError("Missing tick trace. Rebuild frustum-server with benchmark support.")
    # Game::step() first returns tick 1. Include the timestamp immediately
    # before the measurement to count all intervals ending during the run.
    trace = json.loads(line.removeprefix("Tick trace us "))[first - 1:last]
    if first < 1 or last <= first or len(trace) != last - first + 1:
        raise RuntimeError("Incomplete simulation trace")
    deadlines, completed = zip(*trace)
    gaps = [(b - a) / 1000 for a, b in zip(completed, completed[1:])]
    late = [max(0, b - a) / 1000 for a, b in trace[1:]]
    # Tokio skips elapsed deadlines rather than replaying missed steps.
    missed = sum(max(0, round((b - a) * 60 / 1e6) - 1)
                 for a, b in zip(deadlines, deadlines[1:]))
    return {
        "ticks": len(gaps), "tickHz": round(1000 * len(gaps) / sum(gaps), 2),
        "intervalP95Ms": percentile(gaps, .95), "intervalP99Ms": percentile(gaps, .99),
        "intervalMaxMs": max(gaps), "intervalsOver25Ms": sum(g > 25 for g in gaps),
        "missedDeadlines": missed, "lateP99Ms": percentile(late, .99),
    }


def cpu_seconds(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def steal_seconds(pid):
    # A busy VM host can delay ticks even in the control run. Average the
    # kernel's steal-time counter across the CPUs assigned to the server.
    cpus = {f"cpu{i}" for i in os.sched_getaffinity(pid)}
    fields = (line.split() for line in Path("/proc/stat").read_text().splitlines())
    return sum(int(f[8]) for f in fields if f[0] in cpus) / (os.sysconf("SC_CLK_TCK") * len(cpus))


def peak_mib(pid):
    lines = Path(f"/proc/{pid}/status").read_text().splitlines()
    return int(next(line.split()[1] for line in lines if line.startswith("VmHWM:"))) / 1024


def mcp(address, token):
    headers = {
        "Authorization": f"Bearer {token}", "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream", "MCP-Protocol-Version": "2025-11-25",
    }

    def call(name, **args):
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                           "params": {"name": name, "arguments": args}})
        client = HTTPConnection(address, timeout=15)
        try:
            client.request("POST", "/mcp", body, headers)
            response = client.getresponse()
            if response.status != 200:
                raise RuntimeError(f"{name} returned HTTP {response.status}")
            reply = json.load(response)
        finally:
            client.close()
        if "error" in reply:
            raise RuntimeError(reply["error"])
        result = reply["result"]
        if result.get("isError"):
            raise RuntimeError(result["content"][0]["text"])
        if name.startswith("render_") and not any(
            c.get("mimeType") == "image/png" and c.get("data", "").startswith("iVBORw0KGgo")
            for c in result["content"]
        ):
            raise RuntimeError("Missing PNG")
        return result["structuredContent"]

    return call


def walk(call, stop):
    direction = 1
    while not stop.is_set():
        call("walk_live_player", movement=[0, direction], steps=30)
        direction *= -1


def measure(server, call, guest, tool, args):
    params = {"width": args.width, "height": args.height}
    if tool == "render_live_region":
        params.update(chunk=[0, 0], radius=args.radius)
    else:
        params.update(playerId=guest["playerId"])
    durations, triangles, backends = [], [], set()
    stop = threading.Event()
    with ThreadPoolExecutor(max_workers=1) as pool:
        movement = pool.submit(walk, call, stop)
        try:
            if tool:
                backends.add(call(tool, **params)["renderer"])
            time.sleep(1)
            first = call("inspect_live_world")
            stolen = steal_seconds(server.pid)
            cpu = cpu_seconds(server.pid)
            start = time.monotonic()
            if not tool:
                time.sleep(args.seconds)
            while tool and time.monotonic() - start < args.seconds:
                sent = time.monotonic()
                result = call(tool, **params)
                durations.append(result["renderMs"])
                triangles.append(result["triangleCount"])
                backends.add(result["renderer"])
                if args.interval_ms:
                    due = min(start + args.seconds, sent + args.interval_ms / 1000)
                    time.sleep(max(0, due - time.monotonic()))
            elapsed = time.monotonic() - start
            cpu = cpu_seconds(server.pid) - cpu
            stolen = steal_seconds(server.pid) - stolen
            last = call("inspect_live_world")
            memory = peak_mib(server.pid)
        finally:
            stop.set()
        movement.result()
    if any(len(s["players"]) != 1 + args.observers for s in (first, last)):
        raise RuntimeError("Unexpected player count")
    distance = last["players"][0]["distance"] - first["players"][0]["distance"]
    if distance <= 0 or first["revision"] != last["revision"]:
        raise RuntimeError("The guest did not walk or the world changed")
    result = {
        "phase": tool or "baseline", "seconds": round(elapsed, 2),
        "serverCpuPct": round(cpu * 100 / elapsed, 2), "peakRssMiB": round(memory, 2),
        "hostStealPct": round(stolen * 100 / elapsed, 2),
        "walkedStuds": round(distance, 1),
    }
    if tool:
        if args.expect_renderer and backends != {args.expect_renderer}:
            raise RuntimeError(f"Expected {args.expect_renderer}, observed {sorted(backends)}")
        result.update(
            renderers=sorted(backends),
            renders=len(durations), rendersPerSec=round(len(durations) / elapsed, 2),
            renderMedianMs=percentile(durations, .5), renderP95Ms=percentile(durations, .95),
            maxTriangles=max(triangles),
        )
    return result, first["tick"], last["tick"]


def observe(address, count, sessions):
    # Real WebSocket traffic. Drain snapshots off the measured server process.
    from websockets.sync.client import connect

    def drain(socket):
        for _ in socket:
            pass

    pool = sessions.enter_context(ThreadPoolExecutor(max_workers=count))
    for _ in range(count):
        socket = sessions.enter_context(connect(f"ws://{address}/ws", proxy=None))
        socket.send('{"type":"join"}')
        if json.loads(socket.recv(timeout=5))["type"] != "welcome":
            raise RuntimeError("Observer could not join")
        pool.submit(drain, socket)


def run(tool, args, affinity):
    token = secrets.token_hex(32)
    with TemporaryDirectory() as temp:
        server = subprocess.Popen(
            [*affinity, args.server, "--bind", "127.0.0.1:0",
             "--db", Path(temp) / "game.db", "--token-file", Path(temp) / "admin.token"],
            stdout=subprocess.PIPE, text=True, cwd=ROOT,
            env={**os.environ, "FRUSTUM_MCP_TOKEN": token,
                 "FRUSTUM_OAUTH_SIGNING_KEY": "", "FRUSTUM_BENCHMARK_TICKS": "1"},
        )
        try:
            prefix = "Frustum listening on http://"
            line = server.stdout.readline().strip()
            if not line.startswith(prefix + "127.0.0.1:"):
                raise RuntimeError("Failed to start local server")
            address = line.removeprefix(prefix)
            call = mcp(address, token)
            guest = call("join_live_world")
            with ExitStack() as sessions:
                if args.observers:
                    observe(address, args.observers, sessions)
                result, first, last = measure(server, call, guest, tool, args)
        finally:
            server.terminate()
            try:
                log, _ = server.communicate(timeout=10)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()
                raise
        if server.returncode:
            raise RuntimeError(f"Server exited with {server.returncode}")
        result.update(tick_stats(log, first, last))
        print(json.dumps(result), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server", type=Path, default=ROOT / "target/release/frustum-server")
    parser.add_argument("--seconds", type=int, default=5, choices=range(1, 241), metavar="N")
    parser.add_argument("--radius", type=int, default=0, choices=(0, 1))
    parser.add_argument("--width", type=int, default=640)
    parser.add_argument("--height", type=int, default=480)
    parser.add_argument("--interval-ms", type=int, default=0, choices=range(60001), metavar="N",
                        help="Minimum time between screenshot starts (0 for continuous load)")
    parser.add_argument("--observers", type=int, default=0, choices=range(32), metavar="N",
                        help="Additional WebSocket players (requires websockets >= 15)")
    parser.add_argument("--all-cpus", action="store_true", help="Disable the default one-CPU pin")
    parser.add_argument("--expect-renderer", choices=("cpu", "wgpu"),
                        help="Fail if any screenshot, including warm-up, uses another backend")
    args = parser.parse_args()
    cpus = os.sched_getaffinity(0)
    affinity = []
    if not args.all_cpus and shutil.which("taskset"):
        affinity = ["taskset", "-c", str(min(cpus))]
    print(json.dumps({"serverCpus": 1 if affinity else len(cpus),
                      "resolution": [args.width, args.height], "radius": args.radius,
                      "players": 1 + args.observers, "intervalMs": args.interval_ms,
                      "warmupSeconds": 1, "minMeasuredSecondsPerPhase": args.seconds}), flush=True)
    for tool in (None, "render_live_region", "render_player_view"):
        run(tool, args, affinity)


if __name__ == "__main__":
    main()
