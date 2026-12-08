"""Run real native semantic search and cache lifecycle checks on a disposable project.

Usage: python3 semantic_library.py RELEASE_EXECUTABLE PROJECT_DIRECTORY MODEL_PROFILE
The model must already be installed. All registrations, edits and generated audio are
confined to a temporary profile. The original song and model are never modified.
"""
import array
import json
import math
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
import wave


def until(fn, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = fn()
        if result:
            return result
        time.sleep(0.05)
    raise TimeoutError(fn)


def verify(exe, project, model_profile, root):
    song, prefs, pack = (root / name for name in ("Song", "Prefs", "Pack"))
    shutil.copytree(project, song)
    baseline = (song / "Project.json").read_bytes()
    prefs.mkdir()
    pack.mkdir()
    # A read-only source for previously installed weights. This test never manages the model.
    (prefs / "semantic-models").symlink_to(model_profile / "semantic-models", target_is_directory=True)
    for i, hz in enumerate((60, 1000, 7330)):
        with wave.open(str(pack / f"tone-{i}.wav"), "wb") as out:
            out.setparams((1, 2, 48000, 0, "NONE", ""))
            out.writeframes(array.array("h", (int(5000 * math.sin(2 * math.pi * hz * n / 48000))
                                              for n in range(12000))).tobytes())
    env = dict(os.environ, FFRAMES_PROJECT_HOME=str(prefs))
    binding=[]
    def cli(*args, required=True):
        res = subprocess.run([exe, "session", *binding, *args], env=env, capture_output=True, text=True)
        if required:
            assert res.returncode == 0, (args, res.stderr)
        return json.loads(res.stdout) if res.returncode == 0 else None

    def action(name, **fields):
        return cli("semantic-library", json.dumps(dict(action=name, **fields)))
    def status():
        s = cli("get-semantic-library")
        assert s["status"] != "failed", s
        return s if s["status"] in ("complete", "idle", "cancelled") else None
    def tag(op, **args):
        result = action("tags", op=op, **args)
        if op in ("inspect", "vocabulary"):
            return result
        def ready():
            v = cli("get-semantic-library")["tags"]
            assert v["status"] != "error", v
            return v if v["status"] == "idle" else None
        return until(ready)

    def search(**fields):
        j = cli("set-library-match-search", json.dumps(dict(all_libraries=True, **fields)))
        job = j.get("id") or cli("get-library-browser")["match_search"]["id"]
        def results():
            v = cli("get-library-matches", job)
            assert v["status"] != "failed", v
            return v if v["status"] == "complete" else None
        return until(results)
    def stamps():
        with sqlite3.connect(prefs / "audio-file-embeddings.sqlite") as db:
            return dict(db.execute("SELECT path, stamp FROM files"))
    for attempt in range(2):
        # CoreML may leave compiled models behind when the disposable process exits.
        with tempfile.TemporaryDirectory(dir=root) as tmp, subprocess.Popen(
            [exe, song], env=dict(env, TMPDIR=tmp), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
        ) as app:
            try:
                binding.clear()
                state=until(lambda: cli("get-project", required=False))
                binding[:]=["--session-id",state["session_id"]]
                assert cli("get-semantic-library")["installed"]
                if attempt == 0:
                    cli("register-library", str(pack))
                    lib = until(lambda: next((l["id"] for l in cli("list-libraries")["libraries"]
                                             if l["indexed_files"] == 3), None))
                    until(status)
                    action("index", library=lib, files=True, hits=False)
                    assert until(status)["libraries"][lib]["vectors"] == 3
                    cli("set-library-browser", "true")
                    cli("navigate-library-folder")
                    def root_progress():
                        return next((row["folder_progress"].get("semantic") for row in
                                     cli("get-library-browser")["entries"]
                                     if row["source"]["library"] == lib and row["folder_progress"]), None)
                    progress = until(lambda: p if (p := root_progress()) and p["ready"] == 3 else None)
                    assert (progress["ready"], progress["total"], progress["active_source"]) == (3, 3, None)
                    baseline_stamps = stamps()
                    cfg = dict(files=True, experimental=True)
                    assert tag("configure", library=lib, config=cfg)["libraries"][lib]["indexed"] == 3
                    source = dict(library=lib, path="tone-0.wav")
                    tag("import", terms=[dict(id="custom.beep", display="Beep", prompts=["a beep", "sine wave"], threshold=-1)])
                    assert any(r["term"] == "custom.beep" for r in tag("inspect", source=source)["labels"])
                    tag("correct", source=source, term="beep", accept=False)
                    tag("correct", source=source, term="kick", accept=True)
                    def filtered(query):
                        return cli("search-library", "--scope", lib, "--query", query)["total"]
                    assert filtered("auto:beep") == 2
                    assert filtered("auto:BD auto:beep") == 0
                    assert filtered("auto:kick") >= 1
                    assert filtered("tag:beep") == 0
                    restricted = search(semantic=dict(enabled=True, strength=100, description="electronic beep"),
                                        property_filter="auto:beep", use_analysis=False)
                    assert len(restricted["results"]) == 2
                    print("Real prompt cache, custom term, corrections and isolated search passed.")
                    v = search(semantic=dict(enabled=True, strength=100, description="an electronic beep"),
                               use_analysis=False)
                    assert len(v["results"]) == 3 and v["coverage"]["matched"] == 3
                    expected = [r["interval"] for r in v["results"]]
                    opts=dict(semantic=dict(enabled=True,strength=100,description="electronic tone"),criteria=[dict(field="duration_seconds",direction="range",required=True,min=1.,max=2.)])
                    assert not search(**opts)["results"]
                else:
                    assert stamps() == baseline_stamps
                    assert filtered("auto:beep") == 2
                    v = search(semantic=dict(enabled=True, strength=100, description="an electronic beep"),
                               use_analysis=False)
                    assert [r["interval"] for r in v["results"]] == expected
                    os.utime(pack / "tone-0.wav", None)
                    (pack / "tone-1.wav").unlink()
                    # The semantic worker detects disk changes and schedules the catalog refresh.
                    until(status)
                    action("refresh")
                    until(lambda: len(stamps()) == 2 and stamps()["tone-0.wav"] != baseline_stamps["tone-0.wav"])
                    assert stamps()["tone-2.wav"] == baseline_stamps["tone-2.wav"]
                    assert (song / "Project.json").read_bytes() == baseline
                    print("Real text ranking, cached restart, file invalidation, retirement and song isolation passed.")
            finally:
                app.terminate()
                app.wait(timeout=15)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="fframes-test-semantic-") as home:
        verify(*(Path(s).resolve() for s in sys.argv[1:]), Path(home).resolve())
