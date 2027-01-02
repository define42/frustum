"""Exercise automatic multiplayer updates with Chromium and a temporary server."""

import re
import shutil
import subprocess
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]


@contextmanager
def serve(directory, address="127.0.0.1:0"):
    server = subprocess.Popen(
        [
            ROOT / "target/debug/frustum-server", "--bind", address, "--assets", directory,
            "--db", directory / "game.sqlite3", "--token-file", directory / "live.token",
        ],
        cwd=ROOT, stdout=subprocess.PIPE, text=True,
    )
    try:
        line = server.stdout.readline()
        assert line.startswith("Frustum listening on http://"), line
        yield line.split("http://")[1].strip()
    finally:
        server.terminate()
        server.wait(timeout=10)


def check(page, directory):
    assets = ROOT / "target/world"
    shutil.copyfile(assets / "world.frcp", directory / "world.frcp")
    html = (assets / "index.html").read_text()
    match = re.search(r'<meta name="frustum-version" content="(\d{13}-[a-f0-9]{16})">', html)
    assert match, "Run npm run world to build the versioned client"
    version = match[1]
    # Keep both versions identical except for their build IDs.
    older = "1000000000000-0000000000000000"
    index = directory / "index.html"
    old_html = html.replace(version, older, 1)
    index.write_text(old_html)
    # Count document requests. History state changes also emit navigation events.
    documents = []
    page.on("request", lambda r: documents.append(r.url) if r.resource_type == "document" else None)
    connected = page.locator("#online.connected")
    with serve(directory) as address:
        url = f"http://{address}/?test=updates#play"
        page.goto(url)
        connected.wait_for()
        token = page.evaluate("sessionStorage.getItem('frustum.player')")
        assert token

    def restart(served, expected, loads):
        connected.wait_for(state="detached")
        index.write_text(served)
        with serve(directory, address):
            connected.wait_for()
            assert page.locator('meta[name="frustum-version"]').get_attribute("content") == expected
            assert page.url == url and len(documents) == loads, documents
            assert page.evaluate("sessionStorage.getItem('frustum.player')") == token

    restart(old_html, older, 1)
    restart(html, version, 2)
    restart(old_html, version, 2)
    # Simulate a proxy returning the previous version on the next reload.
    page.add_init_script(f"""document.addEventListener('readystatechange', () => {{
      document.querySelector('meta[name="frustum-version"]').content = '{version}';
    }}, {{once:true}})""")
    restart(html.replace(version, "9999999999999-0000000000000000", 1), version, 3)
    print("Upgrade reloaded once. Restart, rollback and stale page checks passed.")


if __name__ == "__main__":
    with TemporaryDirectory() as temp, sync_playwright() as pw:
        browser = pw.chromium.launch(
            executable_path=shutil.which("chromium"),
            args=["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
        )
        try:
            check(browser.new_page(viewport={"width": 640, "height": 400}), Path(temp))
        finally:
            browser.close()
