"""Run with the helper's Python and two absolute installed effect/instrument paths."""
import json
import runpy
from pathlib import Path
import subprocess
import sys
import tempfile

import numpy as np
from pedalboard.io import AudioFile

WORKER = Path(__file__).resolve().parents[1] / "src/projects/processing/pedalboard_worker.py"


def test_automation():
    blocks = runpy.run_path(str(WORKER))["automation_blocks"]
    points = [
        dict(beat=1, parameter="feedback", value=1),
        dict(beat=0, parameter="feedback", value=0, interpolation="smooth"),
        dict(beat=0, parameter="delay", value=0.25),
        dict(beat=0.5, parameter="delay", value=0.75),
        dict(beat=0, parameter="mix", value=1, interpolation="linear"),
        dict(beat=1, parameter="mix", value=0),
    ]
    events = list(blocks(points, 256 / 48000, 512))
    assert [(a,b) for a,b,_ in events] == [(0,64),(64,128),(128,192),(192,256),(256,512)]
    assert dict(events[1][2]) == {"feedback": 0.15625, "mix": 0.75}
    assert dict(events[2][2]) == {"feedback": 0.5, "mix": 0.5, "delay": 0.75}
    assert dict(events[-1][2]) == {"feedback": 1, "mix": 0}
    assert list(blocks([], 0.5, 512)) == [(0, 512, [])]


def test(effect, synth, folder):
    test_automation()
    def invoke(path, recipe=None, **extra):
        req = {"version": 1, "path": str(path), "operation": "inspect" if recipe is None else "render", "recipe": recipe}
        req.update(extra)
        (folder/"request.json").write_text(json.dumps(req))
        subprocess.run([sys.executable, "-I", str(WORKER)], cwd=folder, check=True, timeout=60)
        result = json.loads((folder/"response.json").read_bytes())
        if recipe is None:
            return result
        with AudioFile(str(folder/"render.wav")) as f:
            assert f.num_channels == 2 and f.samplerate == 48000 and f.frames == result["frames"]
            return f.read(f.frames)

    t = np.arange(48000) / 48000
    src = (0.1 * np.sin(2*np.pi*92*t) + 0.08*np.sin(2*np.pi*7000*t)).astype("float32")
    with AudioFile(str(folder/"input.wav"), "w", 48000, 2, bit_depth=32) as f:
        f.write(np.stack([src, src]))
    desc = invoke(effect)
    assert not desc["instrument"] and desc["parameters"]
    param = "high" if "high" in desc["parameters"] else next(iter(desc["parameters"]))
    q = dict(kind="effect", parameters={param: 0.92}, tail_seconds=0.25, tempo=120)
    wet = invoke(effect, q)
    assert np.abs(wet[:, :48000] - src).max() > 1e-4 and wet.shape[1] == 60000
    if param == "high":  # AngleEQ has deterministic EQ gain; other effects can have modulation.
        automated = invoke(effect, dict(q, automation=[dict(parameter=param, value=0.1, beat=1)]))
        assert np.max(np.abs(automated[:, 30000:40000] - wet[:, 30000:40000])) > 1e-4
    desc = invoke(synth)
    assert desc["instrument"]
    notes = [dict(id=str(i), start=i, duration=.7, pitch=n, velocity=88, channel=1) for i, n in enumerate([50,57,60])]
    q = dict(kind="instrument", notes=notes, tempo=120, tail_seconds=1)
    if "envelope4_sust_lev" in desc["parameters"]:  # Classic Massive AU
        from pedalboard import load_plugin
        key = "envelope4_sust_lev"
        for automation in ([], [dict(parameter=key, value=0.9, beat=0),
                                 dict(parameter=key, value=0.6, beat=1)]):
            invoke(synth, dict(q, parameters={key: 0.2}, automation=automation))
            fresh = load_plugin(str(synth))
            fresh.raw_state = (folder/"patch.bin").read_bytes()
            fresh([], duration=.02, sample_rate=48000, num_channels=2, reset=False)
            assert abs(fresh.parameters[key].raw_value - 0.2) < 1e-5
            del fresh
    original = invoke(synth,q)
    (folder/"initial.bin").write_bytes((folder/"patch.bin").read_bytes())
    notes[-1]["pitch"] = 72
    revised = invoke(synth,q)
    assert original.shape == revised.shape == (2,112800)
    assert np.max(np.abs(original)) > 1e-4 and np.max(np.abs(revised[:,48000:64800]-original[:,48000:64800])) > 1e-4
    # A dry/wet change on an identical note and patch must change the actual waveform.
    # Also fetch the original source patch from the saved chain when deleting all effects.
    (folder/"initial.bin").unlink()
    stages = [dict(id="tone", plugin="test-eq", parameters={param:0.65}),
              dict(id="space", plugin="builtin/Reverb", parameters={"wet_level":0.0,"dry_level":0.75})]
    paths = [str(effect),"builtin/Reverb"]
    req = dict(q, effects=stages)
    dry = invoke(synth, req, effect_paths=paths)
    prev = json.loads((folder/"response.json").read_text())["effects"]
    (folder/"initial.bin").write_bytes((folder/"patch.bin").read_bytes())
    stages[1]["parameters"]["wet_level"] = 0.7
    wet = invoke(synth, req, effect_paths=paths, previous_effects=prev)
    assert dry.shape == wet.shape and np.isfinite(wet).all()
    assert np.max(np.abs(dry-wet)) > 1e-4
    restored = invoke(synth, dict(q,effects=[]), previous_effects=prev)
    assert restored.shape == dry.shape and np.max(np.abs(restored)) > 1e-4
    print("Verified stereo render lengths, signal changes and patch restoration in fresh helper processes.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        test(Path(sys.argv[1]).resolve(),Path(sys.argv[2]).resolve(),Path(directory))
