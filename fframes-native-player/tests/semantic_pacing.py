"""Check native indexing on a Mac with at least five available logical CPUs.
Pass the release player, a project to copy and a profile with the model installed.
"""
import array
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import wave

from semantic_library import until


def verify(exe, project, model_profile, root):
    song, prefs, pack = (root / name for name in ("Song", "Prefs", "Pack"))
    shutil.copytree(project, song)
    prefs.mkdir()
    (prefs / "semantic-models").symlink_to(model_profile / "semantic-models")
    tone = array.array("h", (int(5000 * math.sin(n * 0.1)) for n in range(48000)))
    # One file per folder lets us observe concurrency through the actual browser.
    for i in range(32):
        folder = pack / f"part-{i:02}"
        folder.mkdir(parents=True)
        with wave.open(str(folder / "tone.wav"), "wb") as out:
            out.setparams((1, 2, 48000, 0, "NONE", ""))
            out.writeframes(tone.tobytes() * (180 if i == 24 else 1))
    env = dict(os.environ, FFRAMES_PROJECT_HOME=str(prefs), TMPDIR=str(root))
    binding = []

    def cli(*args, required=True):
        res = subprocess.run([exe, "session", *binding, *args], env=env, capture_output=True, text=True)
        if required:
            assert res.returncode == 0, (args, res.stderr)
        return json.loads(res.stdout) if res.returncode == 0 else None

    def idle():
        state = cli("get-semantic-library")
        assert state["status"] != "failed", state
        return state if state["status"] in ("complete", "idle", "cancelled") else None

    def snapshot():
        rows = [r["folder_progress"].get("semantic", {}) for r in cli("get-library-browser")["entries"]
                if r.get("folder_progress")]
        active = {r["active_source"] for r in rows if r.get("active_source")}
        if "part-24/tone.wav" in active:
            assert len(active) == 1, active
        return active, sum(r.get("ready", 0) for r in rows)

    with subprocess.Popen([exe, song], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as app:
        try:
            binding[:] = ["--session-id", until(lambda: cli("get-project", required=False))["session_id"]]
            cli("register-library", str(pack))
            lib = until(lambda: next((l["id"] for l in cli("list-libraries")["libraries"]
                                      if l["indexed_files"] == 32), None))
            cli("set-library-browser", "true")
            cli("navigate-library-folder", lib)
            cli("set-playing", "false")
            until(idle)
            cli("semantic-library", json.dumps(dict(action="index", library=lib, files=True, hits=False)))
            until(lambda: len(snapshot()[0]) == 4)
            cli("set-playing", "true")
            # Allow outstanding work to drain before checking the new limit.
            def playing():
                active, ready = snapshot()
                return len(active) == 2 and ready >= 4
            until(playing)
            first = snapshot()[1]
            def throttled():
                active, ready = snapshot()
                assert len(active) <= 2, active
                return ready >= first + 3
            until(throttled)
            assert cli("get-session-state")["playing"]
            cli("set-playing", "false")
            until(lambda: len(snapshot()[0]) == 4)
            until(lambda: "part-24/tone.wav" in snapshot()[0])
            until(lambda: snapshot()[1] == 32)
            assert until(idle)["libraries"][lib]["vectors"] == 32
            print("Observed 4 → 2 → 4 active files, exclusive large-file indexing and 32 committed vectors.")
        finally:
            app.terminate()
            app.wait(timeout=15)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="fframes-test-pacing-") as home:
        verify(*(Path(s).resolve() for s in sys.argv[1:]), Path(home).resolve())
