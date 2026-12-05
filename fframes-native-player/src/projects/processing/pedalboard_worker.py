"""Private protocol v1. The parent owns this working directory and resolves plug-in paths."""
import json
import math
from pathlib import Path

import numpy as np
from pedalboard import load_plugin
from pedalboard.io import AudioFile

RATE = 48000


def number(x, lo, hi):
    if type(x) not in (int, float) or not math.isfinite(x) or not lo <= x <= hi:
        raise ValueError(f"Expected a number in [{lo}, {hi}]")
    return x


def integer(x, lo, hi):
    if type(x) is not int:
        raise ValueError("Expected an integer")
    return number(x, lo, hi)


def run(req):
    if req["version"] != 1:
        raise ValueError("Unsupported helper protocol")
    p = load_plugin(req["path"])
    info = dict(identifier=p.identifier, name=p.name, vendor=p.manufacturer_name,
                version=p.version, instrument=p.is_instrument, latency_samples=p.reported_latency_samples)
    if req["operation"] == "inspect":
        return dict(info, parameters={k: v.raw_value for k, v in p.parameters.items()})
    q = req["recipe"]
    if req.get("expected_identifier") not in (None, p.identifier):
        raise ValueError("Installed plug-in identity changed")
    if Path("initial.bin").exists():
        p.raw_state = Path("initial.bin").read_bytes()
    params = p.parameters

    def set_param(k, value):
        if k not in params:
            raise ValueError(f"Unknown parameter {k}")
        params[k].raw_value = number(value, 0, 1)

    for k, value in q.get("parameters", {}).items():
        set_param(k, value)
    Path("patch.bin").write_bytes(p.raw_state)
    tempo = number(q.get("tempo", 120), 1, 999)
    beat = 60 / tempo
    tail = number(q.get("tail_seconds", 1), 0, 30)
    notes = q.get("notes", [])
    midi, ids = [], set()
    if p.is_instrument != (q["kind"] == "instrument"):
        raise ValueError("Plug-in kind does not match this request")
    if p.is_instrument:
        if not 1 <= len(notes) <= 8192:
            raise ValueError("Supply 1 to 8192 notes")
        for note in notes:
            ident = note["id"]
            if not isinstance(ident, str) or not ident or ident in ids:
                raise ValueError("Note IDs must be distinct nonempty strings")
            ids.add(ident)
            pitch = integer(note["pitch"], 0, 127)
            channel = integer(note.get("channel", 1), 1, 16) - 1
            v = integer(note["velocity"], 1, 127)
            start = round(number(note["start"], 0, 2048) * beat * RATE)
            end = start + max(1, round(number(note["duration"], 0.0001, 2048) * beat * RATE))
            midi.extend([(start, bytes([144 + channel, pitch, v])), (end, bytes([128 + channel, pitch, 0]))])
        midi.sort()
        length = midi[-1][0]
    else:
        if notes:
            raise ValueError("Effects do not accept notes")
        with AudioFile("input.wav") as f:
            src = f.read(f.frames)
        if src.shape[0] == 1:
            src = np.repeat(src, 2, axis=0)
        length = src.shape[1]
    frames = length + round(tail * RATE)
    if not 0 < frames <= 90 * RATE:
        raise ValueError("Render duration must be within 90 seconds")
    changes = {}
    for pt in q.get("automation", []):
        if pt.get("interpolation", "step") != "step":
            raise ValueError("Only step automation is supported")
        at = round(number(pt["beat"], 0, 2048) * beat * RATE)
        if at >= frames:
            raise ValueError("Automation point outside render")
        changes.setdefault(at, []).append((pt["parameter"], pt["value"]))
    if len(changes) > 4096:
        raise ValueError("Too many automation points")
    cuts = sorted({0, frames, *changes})
    if not p.is_instrument:
        src = np.pad(src, ((0, 0), (0, frames - length)))
    with AudioFile("render.wav", "w", RATE, 2, bit_depth=32) as dest:
        written = 0
        j = 0
        for a, b in zip(cuts, cuts[1:]):
            for k, value in changes.get(a, []):
                set_param(k, value)
            if p.is_instrument:
                events = []
                while j < len(midi) and midi[j][0] < b:
                    events.append((midi[j][1], (midi[j][0] - a) / RATE))
                    j += 1
                out = p(events, duration=(b-a+0.25)/RATE, sample_rate=RATE, num_channels=2, reset=False)
            else:
                out = p(src[:, a:b], RATE, reset=False)
            if out.shape[0] != 2 or out.shape[1] > b-a or not np.isfinite(out).all():
                raise ValueError(f"Unexpected plug-in output dimensions or nonfinite samples: {out.shape}")
            if out.shape[1]:
                dest.write(out)
                written += out.shape[1]
        # Some effects buffer the first samples internally. Flush with silence
        # without resetting the patch or truncating the end of the source.
        if not p.is_instrument and written < frames:
            missing = frames - written
            out = p(np.zeros((2, max(missing, p.reported_latency_samples) + 8192), dtype=np.float32), RATE, reset=False)
            if out.shape[0] == 2 and out.shape[1] >= missing and np.isfinite(out[:, :missing]).all():
                dest.write(out[:, :missing])
                written += missing
        if written != frames:
            raise ValueError("Plug-in did not return the requested number of samples")
    return dict(plugin=info, frames=frames, sample_rate=RATE, channels=2)


if __name__ == "__main__":
    Path("response.json").write_text(json.dumps(run(json.loads(Path("request.json").read_text()))))
