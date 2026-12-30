"""Verify live world and biome changes in Chromium against a temporary server."""

import json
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
        env={**os.environ, "FRUSTUM_MCP_TOKEN": token},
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


def check(page, url, call, db_path):
    sockets, errors = [], []
    page.on("websocket", lambda socket: sockets.append(socket))
    page.on("pageerror", lambda error: errors.append(error))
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
    version = asset["version"]
    asset["version"] += 1
    asset["ground"] = "snow" if asset["ground"] != "snow" else "meadow"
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
