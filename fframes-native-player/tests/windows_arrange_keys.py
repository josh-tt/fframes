"""Exercise real Windows keyboard input against a disposable Arrange window."""
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import wave


def run(exe, root):
    song = root / "Song"
    samples = song / "Samples"
    samples.mkdir(parents=True)
    with wave.open(str(samples / "kick.wav"), "wb") as wav:
        wav.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
        wav.writeframes(bytes(16000))
    original = {"id": "hit", "sample": "asset", "start": 1, "duration": 1}
    project = song / "Project.json"
    project.write_text(json.dumps({
        "id": "arrange-keys", "version": 1, "title": "Arrange shortcut test",
        "duration_seconds": 32, "master_gain_db": 0,
        "assets": [{"id": "asset", "name": "kick.wav", "path": "Samples/kick.wav"}],
        "arrangement": {"tracks": [{"id": "track", "name": "Kick", "regions": [original]}]},
    }))
    env = dict(os.environ, FFRAMES_PROJECT_HOME=str(root / "Prefs"))
    player = subprocess.Popen([exe, str(song)], env=env)
    sid = None

    def call(*args):
        token = ["--session-id", sid] if sid else []
        return json.loads(subprocess.check_output(
            [exe, "session", "--pid", str(player.pid), *token, *args],
            env=env, stderr=subprocess.PIPE, timeout=10,
            creationflags=subprocess.CREATE_NO_WINDOW,
        ))

    def until(fn):
        end = time.monotonic() + 45
        while player.poll() is None and time.monotonic() < end:
            try:
                if value := fn():
                    return value
            except subprocess.CalledProcessError:
                pass  # The session endpoint can be between playback generations.
            time.sleep(.1)
        raise AssertionError(f"Timed out in {fn.__name__}, player exit = {player.poll()}")

    user = ctypes.windll.user32
    user.GetForegroundWindow.restype = wintypes.HWND
    user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]

    def focused():
        pid = wintypes.DWORD()
        user.GetWindowThreadProcessId(user.GetForegroundWindow(), ctypes.byref(pid))
        return pid.value == player.pid

    def press(letter, ctrl=False):
        assert focused(), "Test player must have keyboard focus"
        keys = ([0x11] if ctrl else []) + [ord(letter)]
        for key in keys:
            user.keybd_event(key, 0, 0, 0)
        for key in reversed(keys):
            user.keybd_event(key, 0, 2, 0)

    def placements():
        return json.loads(project.read_text())["arrangement"]["tracks"][0]["regions"]

    try:
        sid = until(lambda: call("get-project")["session_id"])
        startup = call("get-session-state")
        assert startup["arrange_overview_visible"] and startup["arrange_overview_style"] == "strings"
        assert startup["mix_visualizer"]["enabled"] and startup["mix_visualizer"]["style"] == "strings"
        call("set-agent-pane", "false")
        call("set-viewport", "0", "0.25", "31")
        call("select-regions", "hit")
        before = call("get-session-state")["viewport"]
        assert before["span"] < 1 and before["start"] == 0
        # Activate by PID. Never inject input if another process is in front.
        if not focused():
            subprocess.run(["powershell", "-NoProfile", "-Command",
                            f"(New-Object -ComObject WScript.Shell).AppActivate({player.pid})"],
                           check=True, creationflags=subprocess.CREATE_NO_WINDOW)
        until(focused)
        press("D", ctrl=True)
        until(lambda: len(placements()) >= 2)
        copies = placements()
        assert [(r["start"], r["sample"]) for r in copies] == [(1, "asset"), (2, "asset")], copies
        state = until(lambda: call("get-session-state"))
        assert state["selected_region_ids"] == [copies[1]["id"]] and state["viewport"] == before, state
        print("Ctrl-D created exactly one selected copy and did not pan.", flush=True)
        press("A", ctrl=True)
        until(lambda: set(call("get-session-state")["selected_region_ids"]) == {r["id"] for r in copies})
        assert call("get-session-state")["viewport"] == before
        print("Ctrl-A selected both regions without panning.", flush=True)
        press("D")
        until(lambda: call("get-session-state")["viewport"]["start"] > before["start"])
        assert placements() == copies
        print("Plain D panned right and left both regions unchanged.", flush=True)
        press("Z", ctrl=True)
        until(lambda: len(placements()) == 1)
        assert placements()[0] == copies[0]
        assert not call("get-session-state")["can_undo"]
        print("Ctrl-Z restored the original region in one undo.", flush=True)
    finally:
        if player.poll() is None:
            subprocess.run(["taskkill", "/PID", str(player.pid), "/T", "/F"], check=True)
        player.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        run(str(Path(sys.argv[1]).resolve()), Path(tmp))
