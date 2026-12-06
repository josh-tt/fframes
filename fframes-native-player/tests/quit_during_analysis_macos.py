"""Quit with Command-Q while a disposable library is being analyzed, then reopen."""
import json
import math
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import wave


def run(exe, source, tmp):
    root = Path(tmp)
    song = root / "Song"
    subprocess.run(["cp", "-cR", str(source), str(song)], check=True)
    baseline = (song / "Project.json").read_bytes()
    pack = root / "Pack"
    pack.mkdir()
    with wave.open(str(pack / "000.wav"), "wb") as out:
        out.setparams((1, 2, 44100, 0, "NONE", ""))
        second = b"".join(struct.pack("<h", int(8000 * math.sin(i / 10))) for i in range(44100))
        out.writeframes(second * 6)
    for i in range(1, 100):
        os.link(pack / "000.wav", pack / f"{i:03d}.wav")
    env = dict(os.environ, FFRAMES_PROJECT_HOME=str(root / "Prefs"))
    for attempt in range(3):
        with subprocess.Popen([exe, song], env=env) as player:
            try:
                base = [exe, "session", "--pid", str(player.pid)]
                def call(*args):
                    return json.loads(subprocess.check_output(base + list(args), env=env, stderr=subprocess.PIPE))
                for _ in range(100):
                    try:
                        base.extend(["--session-id", call("get-project")["session_id"]])
                        break
                    except subprocess.CalledProcessError:
                        time.sleep(.1)
                if attempt == 0:
                    call("register-library", str(pack))
                deadline = time.monotonic() + 60
                while time.monotonic() < deadline:
                    libs = call("list-libraries")["libraries"]
                    if libs:
                        progress = libs[0]["audio_file_analysis_progress"]
                        if 0 < progress["ready"] < 100 and progress["pending"] > 0:
                            break
                    time.sleep(.05)
                else:
                    raise AssertionError("Did not observe partial analysis")
                if attempt == 2:
                    # The system termination path used by Dock Quit bypasses the menu accelerator.
                    subprocess.run(["osascript", "-l", "JavaScript", "-e", f'ObjC.import("AppKit"); $.NSRunningApplication.runningApplicationWithProcessIdentifier({player.pid}).terminate'], check=True)
                else:
                    subprocess.run(["osascript", "-e", f'tell application "System Events" to tell (first process whose unix id is {player.pid}) to set frontmost to true', "-e", 'tell application "System Events" to keystroke "q" using command down'], check=True)
                assert player.wait(timeout=30) == 0
                assert (song / "Project.json").read_bytes() == baseline
                print(f"Quit {attempt + 1} at {progress['ready']}/100 analyzed. Clean exit, project unchanged.", flush=True)
            finally:
                if player.poll() is None:
                    player.terminate()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(str(Path(sys.argv[1]).resolve()), Path(sys.argv[2]), tmp)
