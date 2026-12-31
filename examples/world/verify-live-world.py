"""Verify browser diagnostics and live world changes against a temporary server."""

import json
import math
import os
import secrets
import shutil
import sqlite3
import subprocess
from contextlib import contextmanager
from http.client import HTTPConnection
from itertools import count
from pathlib import Path
from tempfile import TemporaryDirectory
from time import monotonic

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2]


@contextmanager
def serve(directory):
    token = secrets.token_hex(32)
    server = subprocess.Popen(
        [
            ROOT / "target/debug/frustum-server", "--bind", "127.0.0.1:0",
            "--db", directory / "world.sqlite3", "--token-file", directory / "live.token",
        ],
        cwd=ROOT, stdout=subprocess.PIPE, text=True,
        env={**os.environ, "FRUSTUM_MCP_TOKEN": token, "FRUSTUM_OAUTH_SIGNING_KEY": ""},
    )
    try:
        line = server.stdout.readline()
        assert line.startswith("Frustum listening on http://127.0.0.1:"), line
        address = line.split("http://")[1].strip()
        yield f"http://{address}/", live_tools(address, token)
    finally:
        server.terminate()
        server.wait(timeout=10)


def live_tools(address, token):
    # Keep admin credentials outside the browser playing the game.
    headers = {
        "Authorization": f"Bearer {token}",
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
        "MCP-Protocol-Version": "2025-11-25",
    }
    ids = count(1)

    def call(name, **args):
        body = json.dumps({
            "jsonrpc": "2.0", "id": next(ids), "method": "tools/call",
            "params": {"name": name, "arguments": args},
        })
        client = HTTPConnection(address, timeout=10)
        try:
            client.request("POST", "/mcp", body, headers)
            response = client.getresponse()
            assert response.status == 200, (name, response.status)
            reply = json.load(response)
        finally:
            client.close()
        assert "error" not in reply, (name, reply.get("error"))
        result = reply["result"]
        assert not result.get("isError"), (name, result["content"][0]["text"])
        return result["structuredContent"]

    return call


def check_performance(page, call, world):
    # H only hides the local HUD. It must not interrupt remote diagnostics.
    page.keyboard.press("h")
    expect(page.locator("#telemetry")).to_be_hidden()
    player_id = world["players"][0]["id"]
    backend = page.locator("#scene").get_attribute("data-backend")
    version = page.locator('meta[name="frustum-version"]').get_attribute("content")
    # A world change clears history. Allow time for two reports and an ACK
    # after the browser has finished rebuilding and returned to chase view.
    hidden_at = call("inspect_live_performance", playerId=player_id, samples=1)["tick"]
    deadline = monotonic() + 60
    while True:
        report = call("inspect_live_performance", playerId=player_id, samples=2)
        assert [p["playerId"] for p in report["players"]] == [player_id]
        samples = report["players"][0]["samples"]
        assert report["revision"] == world["revision"]
        assert all(s["revision"] == world["revision"] for s in samples)
        if len(samples) == 2 and samples[1]["tick"] > hidden_at:
            stats = samples[0]["stats"]
            if (stats["rttMs"] is not None and stats["camera"] == "chase"
                    and stats["frames"] and stats["diagnostics"]["frames"]):
                break
        assert monotonic() < deadline, report
        page.wait_for_timeout(250)
    latest, older = samples
    assert 0 < report["serverTickHz"]
    assert report["tick"] >= latest["tick"] > older["tick"]
    assert 0 <= latest["ageMs"] < older["ageMs"] < 30_000
    assert len(latest["position"]) == 3
    assert stats["backend"] == backend and stats["clientVersion"] == version
    assert stats["chunks"] == 25 and stats["bricks"] > 0 and stats["instances"] > 0
    assert stats["windowMs"] >= 2000 and stats["snapshots"] > 0 and stats["rttMs"] >= 0
    assert stats["resolution"] == page.locator("#scene").evaluate("c => [c.width,c.height]")
    assert stats["frames"] and stats["peakTriangles"] and stats["trianglesPerSecond"]
    assert stats["callbackHz"] >= stats["fps"] and stats["peakCallbackGapMs"] > 0
    details = stats["diagnostics"]
    assert details["frames"] == stats["frames"]
    assert 0 <= details["over33"] <= details["over16"] <= details["frames"] + details["slowUpdates"]
    assert set(details["meanMs"]) == {
        "movementMs", "chunksMs", "uploadsMs", "landscapeMs", "shadowsMs", "renderMs", "otherMs",
    }
    assert all(value >= 0 for value in details["meanMs"].values())
    assert len(details["slowFrames"]) == min(details["over16"], 3)
    for frame in details["slowFrames"]:
        assert 16.7 < frame["frameMs"] <= details["worstMs"]
        if frame["submitted"]:
            assert frame["cpuMs"] <= stats["peakCpuMs"]
            assert frame["shadowTriangles"] <= stats["shadowTriangles"]
        assert frame["resolution"] == stats["resolution"]
        assert "timeMs" not in frame
    page.keyboard.press("h")
    expect(page.locator("#telemetry")).to_be_visible()
    print(f"Received {backend} frame diagnostics for revision {report['revision']} with the HUD hidden.")


def check_view(page, socket, call, player):
    # Turn the chase camera while standing still. The screenshot should look
    # along that direction from the figure's eyes, even with no movement input.
    def turned(data):
        frame = json.loads(data)
        return frame["type"] == "look" and abs(frame["yaw"]) > 0.3

    with socket.expect_event("framesent", predicate=turned) as report:
        page.mouse.move(260, 165)
        page.mouse.down()
        page.mouse.move(390, 205)
        page.mouse.up()
    direction = json.loads(report.value)
    socket.wait_for_event("framereceived")
    frame = call("render_player_view", playerId=player["id"], width=240, height=160)
    eye = frame["cameraPosition"]
    dx, dy, dz = [a-b for a, b in zip(eye, frame["cameraTarget"])]
    assert math.isclose(math.atan2(dx, dz), direction["yaw"], abs_tol=1e-5)
    assert math.isclose(math.asin(dy), direction["pitch"], abs_tol=1e-5)
    assert call("inspect_live_world")["players"] == [player]
    print("Stationary camera turn matches the live eye-level PNG.")


def check(page, url, call, db_path):
    sockets, errors = [], []
    page.on("websocket", lambda socket: sockets.append(socket))
    page.on("pageerror", lambda error: errors.append(error))
    # A setting left behind by a previous client must not disable reporting.
    page.add_init_script("localStorage.setItem('frustum.shareStats', 'off')")
    page.goto(url)
    page.locator("#online.connected").wait_for()
    expect(page.locator("#biome")).to_have_text("Grassland")
    expect(page.locator("#height")).to_contain_text("Grounded")
    player = page.locator("#online strong").inner_text()
    token = page.evaluate("sessionStorage.getItem('frustum.player')")
    assert token

    def verify(world, walking):
        expect(page.locator("#session")).to_contain_text(
            f"Seed {world['seed']} · Revision {world['revision']} ·"
        )
        expect(page.locator("#online.connected strong")).to_have_text(player)
        expect(page.locator("#walk")).to_have_attribute("aria-pressed", str(walking).lower())
        assert player == f"Player {world['players'][0]['id']}"
        assert page.evaluate("sessionStorage.getItem('frustum.player')") == token
        assert len(sockets) == 1 and not sockets[0].is_closed()
        assert not errors, errors

    initial = call("inspect_live_world")
    verify(initial, True)
    check_performance(page, call, initial)
    page.locator("#help").click()
    expect(page.locator("#shareStats")).to_have_count(0)
    expect(page.locator("#reportDetails")).to_be_visible()
    page.keyboard.press("Escape")
    check_view(page, sockets[0], call, initial["players"][0])
    guest = call("join_live_world")
    count = page.locator("#online.connected span")
    expect(count).to_have_text("2 online")
    walked = call("walk_live_player", movement=[0, 1])
    assert walked["player"]["distance"] > 0
    assert walked["tick"] >= guest["tick"] + 60
    reset = call("reset_live_world", revision=initial["revision"], seed=17427)
    verify(reset, True)
    assert reset["players"][1]["id"] == guest["playerId"]
    assert reset["players"][1]["distance"] == 0
    with sqlite3.connect(db_path) as db:
        assert db.execute("SELECT COUNT(*) FROM players").fetchone() == (1,)
    assert call("leave_live_world")["left"]
    expect(count).to_have_text("1 online")
    expect(page.locator("#biome")).to_have_text("Forest")
    expect(page.locator("#height")).to_contain_text("Grounded")

    # Save the original terrain as a draft before changing the ground color.
    call("create_world", seed=reset["seed"])
    biome = page.locator("#biome").inner_text().lower()
    asset = call("get_content", id=biome)["asset"]
    alpine = call("get_content", id="alpine")["asset"]
    alpine_ground = alpine["ground"]
    asset["world"]["mapColor"] = alpine["world"]["mapColor"]
    assert asset["ground"] != alpine_ground
    version = asset["version"]
    asset["version"] += 1
    asset["ground"] = alpine_ground
    call("update_content", asset=asset, expectedVersion=version)
    release = call("publish_content")["release"]

    page.keyboard.press("m")
    expect(page.locator("#height")).to_contain_text("quads")
    origin = page.locator("#coords").inner_text()
    original = page.locator("#radar").evaluate("canvas => canvas.toDataURL()")
    page.locator("#help").click()
    page.locator("#x").fill("200")
    page.locator("#z").fill("200")
    page.locator("#jump button").click()
    expect(page.locator("#coords")).to_have_text("Plot 200, 200")

    changed = call("reload_live_world", revision=reset["revision"], contentRelease=release)
    assert changed["contentChecksum"] != reset["contentChecksum"]
    verify(changed, False)
    expect(page.locator("#coords")).to_have_text(origin)
    assert page.locator("#radar").evaluate("canvas => canvas.toDataURL()") != original

    restored = call("replace_live_world", revision=changed["revision"])
    assert restored["contentChecksum"] == reset["contentChecksum"]
    verify(restored, False)
    page.wait_for_function(
        "image => document.querySelector('#radar').toDataURL() === image", arg=original
    )
    page.keyboard.press("m")
    expect(page.locator("#height")).to_contain_text("Grounded")
    verify(restored, True)
    check_performance(page, call, restored)
    print("MCP guest, live reset, biome reload and draft replacement passed on one player connection.")


if __name__ == "__main__":
    # Software rendering can take several seconds to draw a new region.
    expect.set_options(timeout=30_000)
    with TemporaryDirectory() as temp, sync_playwright() as pw:
        browser = pw.chromium.launch(
            executable_path=shutil.which("chromium"),
            args=["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
        )
        try:
            with serve(Path(temp)) as (url, call):
                page = browser.new_page(viewport={"width": 640, "height": 400})
                check(page, url, call, Path(temp) / "world.sqlite3")
        finally:
            browser.close()
