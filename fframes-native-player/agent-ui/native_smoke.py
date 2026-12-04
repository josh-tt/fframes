"""Start a disposable native project and verify the embedded chat announces readiness."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

exe = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    song = root / "Song"
    song.mkdir()
    (song / "Project.json").write_text(json.dumps({
        "id": "sidebar-smoke", "version": 1, "title": "Agent sidebar test",
        "duration_seconds": 4, "master_gain_db": 0, "assets": [],
        "arrangement": {"tracks": []},
    }))
    env = dict(os.environ, FFRAMES_PROJECT_HOME=str(root / "Prefs"))
    player = subprocess.Popen([exe, str(song)], env=env)
    try:
        def session(*args):
            return json.loads(subprocess.check_output([exe, "session", *args], env=env, stderr=subprocess.PIPE, timeout=8))
        def until(check):
            end = time.monotonic() + 40
            while time.monotonic() < end and player.poll() is None:
                try:
                    result = check()
                    if result:
                        return result
                except subprocess.CalledProcessError:
                    pass
                time.sleep(.2)
            raise RuntimeError(f"Native sidebar did not become ready (process status {player.poll()})")
        token = until(lambda: session("get-project")["session_id"])
        session("--session-id", token, "set-agent-pane", "true")
        def webview_ready():
            state = session("get-agent-chat")
            if state["error"]:
                raise RuntimeError(state["error"])
            return state["webview_ready"]
        until(webview_ready)
        assert session("get-agent-chat")["history"]["turns"] == []
        session("--session-id", token, "set-agent-pane", "false")
        assert not session("get-session-state")["agent_pane_open"]
    finally:
        if os.name == "nt" and player.poll() is None:
            # Shut down this disposable player's WebView2 children before removing its profile.
            subprocess.run(["taskkill", "/PID", str(player.pid), "/T", "/F"], check=True)
        else:
            player.terminate()
        player.wait(timeout=10)
        if os.name == "nt":
            import shutil
            profile = root / "Prefs" / "AgentWebView"
            until_cleanup = time.monotonic() + 20
            while profile.exists():
                try:
                    shutil.rmtree(profile)
                except PermissionError:
                    if time.monotonic() >= until_cleanup:
                        raise
                    time.sleep(.25)
