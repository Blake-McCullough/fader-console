import hashlib
import http.server
import json
import os
import sys
import threading
from pathlib import Path

import pytest

from fader_console import updater


def test_versions():
    assert updater.is_newer("v0.2.0", "0.1.9")
    assert updater.is_newer("1.0.0", "0.9.9-dev")
    assert not updater.is_newer("0.1.0", "0.1.0-dev")      # a dev build of the same version isn't offered it
    assert not updater.is_newer("0.1.0", "0.2.0")
    assert not updater.is_newer("garbage", "0.1.0")
    assert updater.parse_version("v12.3.45") == (12, 3, 45)


def release_json(asset_name, url, digest="", tag="v0.2.0"):
    return {"tag_name": tag, "html_url": "https://example.invalid/r",
            "assets": [{"name": "fader-console-esp32s3.bin", "browser_download_url": "x"},
                       {"name": asset_name, "browser_download_url": url, "digest": digest}]}


def test_parse_release_picks_this_systems_asset(monkeypatch):
    monkeypatch.setattr(updater, "asset_name", lambda: updater.LINUX_ASSET)
    info = updater.parse_release(release_json(updater.LINUX_ASSET, "http://x/bin", "sha256:ABCD"), "0.1.0")
    assert info.version == "0.2.0" and info.newer
    assert info.download_url == "http://x/bin" and info.sha256 == "abcd"


@pytest.fixture
def server(tmp_path):
    files = {}

    class H(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path not in files:
                self.send_response(404)
                self.end_headers()
                return
            body = files[self.path]
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *a):
            pass

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    yield files, f"http://127.0.0.1:{srv.server_port}"
    srv.shutdown()


def test_check_no_release_yet(server, monkeypatch):
    files, base = server
    monkeypatch.setattr(updater, "API_URL", base + "/latest")
    assert updater.check("0.1.0") is None


@pytest.mark.skipif(not sys.platform.startswith("linux"), reason="Linux update path")
def test_download_verify_and_swap_in_place(server, monkeypatch, tmp_path):
    files, base = server
    new_build = b"#!/bin/sh\necho 0.2.0\n"
    files["/bin"] = new_build
    files["/latest"] = json.dumps(release_json(
        updater.LINUX_ASSET, base + "/bin", "sha256:" + hashlib.sha256(new_build).hexdigest())).encode()
    monkeypatch.setattr(updater, "API_URL", base + "/latest")
    monkeypatch.setattr(updater, "asset_name", lambda: updater.LINUX_ASSET)
    monkeypatch.setenv("XDG_CACHE_HOME", str(tmp_path / "cache"))
    installed = tmp_path / "bin" / "fader-console"
    installed.parent.mkdir()
    installed.write_bytes(b"old")
    monkeypatch.setattr(sys, "executable", str(installed))

    info = updater.check("0.1.0")
    assert info.newer
    seen = []
    path = updater.download(info, seen.append)
    assert seen and seen[-1] == 1.0
    assert updater.install(path, info) == "restart"
    assert installed.read_bytes() == new_build
    assert os.access(installed, os.X_OK)
    assert not path.exists()


def test_bad_checksum_is_rejected(server, monkeypatch, tmp_path):
    files, base = server
    files["/bin"] = b"tampered"
    monkeypatch.setenv("XDG_CACHE_HOME", str(tmp_path / "cache"))
    monkeypatch.setenv("LOCALAPPDATA", str(tmp_path / "cache"))
    info = updater.UpdateInfo("0.2.0", "", base + "/bin", "00" * 32, True)
    with pytest.raises(updater.UpdateError):
        updater.download(info)
    assert not any(Path(tmp_path / "cache").rglob("*0.2.0*"))


@pytest.mark.skipif(not sys.platform.startswith("linux"), reason="Linux update path")
def test_build_that_doesnt_run_is_not_installed(monkeypatch, tmp_path):
    bad = tmp_path / "new"
    bad.write_bytes(b"#!/bin/sh\nexit 1\n")
    installed = tmp_path / "fader-console"
    installed.write_bytes(b"old")
    monkeypatch.setattr(sys, "executable", str(installed))
    with pytest.raises(updater.UpdateError):
        updater.install(bad, updater.UpdateInfo("0.2.0", newer=True))
    assert installed.read_bytes() == b"old"
