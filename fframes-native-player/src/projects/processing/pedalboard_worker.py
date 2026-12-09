"""Private protocol v1. The parent owns this working directory and resolves plug-in paths."""
from contextlib import nullcontext
from heapq import merge
from itertools import groupby, pairwise
import json
import math
import zipfile
from pathlib import Path

import numpy as np
from pedalboard import Reverb, load_plugin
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


REVERB = "builtin/Reverb"
REVERB_KEYS = ("room_size", "damping", "wet_level", "dry_level", "width", "freeze_mode")


class SmithPitch:
    def __init__(self):
        import subprocess, os, struct
        self.child = subprocess.Popen([os.environ["FFRAMES_HOST_BINARY"], "--internal-pitch-worker"],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.latency = struct.unpack("<I", self.child.stdout.read(4))[0]
        self.skip = self.latency
        self.transpose = .5

    def __call__(self, audio, rate, reset=False):
        import struct
        pieces = []
        for i in range(0, audio.shape[1], 8192):
            block = np.ascontiguousarray(audio[:, i:i+8192].T, dtype="<f4")
            n = len(block)
            self.child.stdin.write(struct.pack("<If", n, 48*self.transpose-24) + block.tobytes())
            self.child.stdin.flush()
            out = np.frombuffer(self.child.stdout.read(n*8), dtype="<f4").reshape(n, 2)
            drop = min(n, self.skip)
            self.skip -= drop
            pieces.append(out[drop:].T)
        return np.concatenate(pieces, axis=1)
    def close(self):
        if self.child.poll() is None:
            self.child.stdin.close()
            self.child.wait()
        self.child.stdout.close()
    def __del__(self):
        if hasattr(self, "child"):
            self.close()

def open_plugin(path):
    if path == "builtin/Time Stretch":
        return None, dict(identifier=path, name="Time Stretch", vendor="Signalsmith Audio", version="0.1.3",
                          instrument=False, latency_samples=0), {"duration": 1/3}
    if path == "builtin/Pitch":
        p = SmithPitch()
        return p, dict(identifier=path, name="Pitch", vendor="Signalsmith Audio", version="0.1.3",
                       instrument=False, latency_samples=p.latency), dict(transpose=.5)
    if path == REVERB:
        p = Reverb()
        info = dict(identifier=REVERB, name="Reverb", vendor="Pedalboard", version="builtin",
                    instrument=False, latency_samples=0)
        return p, info, {k: getattr(p, k) for k in REVERB_KEYS}
    p = load_plugin(path)
    info = dict(identifier=p.identifier, name=p.name, vendor=p.manufacturer_name,
                version=p.version, instrument=p.is_instrument, latency_samples=p.reported_latency_samples)
    return p, info, {k: v.raw_value for k, v in p.parameters.items()}


# A point controls the interval to the next point on its own parameter.
# Align intermediate updates across lanes, keeping exact authored boundaries.
RAMP_FRAMES = 64


def curve_weight(t, mode, bend=0):
    if mode == "step": return 0
    t = t ** (2 ** (3*bend))
    return t*t*(3-2*t) if mode=="smooth" else t

def lane_events(key, points):
    ordered = sorted(points.items())
    for (start, (value, mode,bend)), (end, (target, _,_)) in pairwise(ordered):
        yield start, key, value
        if mode == "step" or value == target:
            continue
        first = (start // RAMP_FRAMES + 1) * RAMP_FRAMES
        for frame in range(first, end, RAMP_FRAMES):
            t = (frame - start) / (end - start)
            t = curve_weight(t,mode,bend)
            yield frame, key, value + (target - value) * t
    last, (value, _,_) = ordered[-1]
    yield last, key, value


def automation_blocks(points, beat, frames):
    lanes = {}
    boundaries = set()
    for point in points:
        mode = point.get("interpolation", "step")
        if mode not in ("step", "linear", "smooth"):
            raise ValueError("Expected step, linear or smooth interpolation")
        at = round(number(point["beat"], 0, 2048) * beat * RATE)
        if at >= frames:
            raise ValueError("Automation point outside render")
        boundaries.add(at)
        if len(boundaries) > 4096:
            raise ValueError("Too many automation points")
        lanes.setdefault(point["parameter"], {})[at] = (number(point["value"], 0, 1), mode, number(point.get("bend",0),-1,1))

    # Stream intermediate points so long sweeps don't inflate the saved recipe or memory.
    events = merge(*(lane_events(k, lane) for k, lane in lanes.items()), key=lambda e: e[0])
    start, changes = 0, []
    for frame, group in groupby(events, key=lambda e: e[0]):
        if frame > start:
            yield start, frame, changes
        start, changes = frame, [(key, value) for _, key, value in group]
    yield start, frames, changes


def render_stage(path, q, expected, state, source, output):
    p, info, params = open_plugin(path)
    builtin = path in (REVERB, "builtin/Pitch")
    if expected not in (None, info["identifier"]):
        raise ValueError("Installed plug-in identity changed")
    if path == "builtin/Time Stretch":
        import os, struct, subprocess
        if q["kind"] != "effect" or q.get("notes") or q.get("automation"):
            raise ValueError("Time Stretch sets one duration for the whole sample. Use a fixed duration without automation.")
        if set(q.get("parameters", {})) - {"duration"}:
            raise ValueError("Unknown Time Stretch parameter")
        ratio = .5 + 1.5 * number(q.get("parameters", {}).get("duration", 1/3), 0, 1)
        if isinstance(source, np.ndarray):
            src = source
        else:
            with AudioFile(str(source)) as f:
                src = f.read(f.frames)
        if src.shape[0] == 1:
            src = np.repeat(src, 2, axis=0)
        n = src.shape[1]
        target = max(1, round(n * ratio))
        tail = round(number(q.get("tail_seconds", 0), 0, 30) * RATE)
        if not 0 < n <= 90*RATE or target + tail > 90*RATE:
            raise ValueError("Stretched take including tail must fit within 90 seconds")
        if target == n:
            result = src
        else:
            data = struct.pack("<II", n, target) + np.ascontiguousarray(src.T, dtype="<f4").tobytes()
            pcm = subprocess.run([os.environ["FFRAMES_HOST_BINARY"], "--internal-time-stretch-worker"],
                                 input=data, stdout=subprocess.PIPE, check=True).stdout
            result = np.frombuffer(pcm, dtype="<f4").reshape(target, 2).T
        if tail:
            result = np.pad(result, ((0, 0), (0, tail)))
        if output is not None:
            with AudioFile(str(output), "w", RATE, 2, bit_depth=32) as dest:
                dest.write(np.ascontiguousarray(result))
        return dict(plugin=info, frames=target+tail, sample_rate=RATE, channels=2), b"", result if output is None else None

    def set_param(k, value):
        if k not in params:
            raise ValueError(f"Unknown parameter {k}")
        value = number(value, 0, 1)
        if builtin:
            setattr(p, k, value)
        else:
            p.parameters[k].raw_value = value

    def configure():
        if state is not None and not builtin:
            p.raw_state = state
        for k, value in q.get("parameters", {}).items():
            set_param(k, value)

    configure()
    if not builtin and q.get("parameters"):
        # Some AUs commit parameter writes on their next processing block.
        # Capture the base sound before automation, including points at beat zero.
        if info["instrument"]:
            p([], duration=512 / RATE, sample_rate=RATE, num_channels=2, reset=False)
        else:
            p(np.zeros((2, 512), dtype=np.float32), RATE, reset=False)
        patch = p.raw_state
        # Keep the silent block out of the actual render and its DSP history.
        del p
        p = load_plugin(path)
        configure()
    else:
        patch = b"" if builtin else (state if state is not None else p.raw_state)
    tempo = number(q.get("tempo", 120), 1, 999)
    beat = 60 / tempo
    tail = number(q.get("tail_seconds", 1), 0, 30)
    notes = q.get("notes", [])
    midi, ids = [], set()
    if info["instrument"] != (q["kind"] == "instrument"):
        raise ValueError("Plug-in kind does not match this request")
    if info["instrument"]:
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
        if isinstance(source, np.ndarray):
            src = source
        else:
            with AudioFile(str(source)) as f:
                src = f.read(f.frames)
        if src.shape[0] == 1:
            src = np.repeat(src, 2, axis=0)
        length = src.shape[1]
    frames = length + round(tail * RATE)
    if not 0 < frames <= 90 * RATE:
        raise ValueError("Render duration must be within 90 seconds")
    blocks = automation_blocks(q.get("automation", []), beat, frames)
    if not info["instrument"] and frames > length:
        src = np.pad(src, ((0, 0), (0, frames - length)))
    intermediate = np.empty((2, frames), dtype=np.float32) if output is None else None
    with (nullcontext() if output is None else AudioFile(str(output), "w", RATE, 2, bit_depth=32)) as dest:
        def emit(buf, pos):
            if dest is None:
                intermediate[:, pos:pos + buf.shape[1]] = buf
            else:
                dest.write(buf)

        written = 0
        j = 0
        for a, b, changes in blocks:
            for k, value in changes:
                set_param(k, value)
            if info["instrument"]:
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
                emit(out, written)
                written += out.shape[1]
        # Some effects buffer the first samples internally. Flush with silence
        # without resetting the patch or truncating the end of the source.
        if not info["instrument"] and written < frames:
            missing = frames - written
            out = p(np.zeros((2, max(missing, info["latency_samples"]) + 8192), dtype=np.float32), RATE, reset=False)
            if out.shape[0] == 2 and out.shape[1] >= missing and np.isfinite(out[:, :missing]).all():
                emit(out[:, :missing], written)
                written += missing
        if written != frames:
            raise ValueError("Plug-in did not return the requested number of samples")
    return dict(plugin=info, frames=frames, sample_rate=RATE, channels=2), patch, intermediate


def run(req):
    if req["version"] != 1:
        raise ValueError("Unsupported helper protocol")
    if req["operation"] in ("inspect", "inspect_ui"):
        plugin, info, params = open_plugin(req["path"])
        if req["operation"] == "inspect_ui":
            descriptors = {}
            for key, param in getattr(plugin, "parameters", {}).items():
                d = {"name": param.name}
                try:
                    if param.type in (bool, str) and len(param.ranges) <= 128:
                        d["choices"] = [{"name": str(label), "raw": (lo + hi) / 2}
                                        for (lo, hi), label in param.ranges.items()]
                        d["toggle"] = param.type is bool
                    elif param.type is float:
                        # Only offer engineering units when the reported scale is linear.
                        vals = [float(param.get_text_for_raw_value(i / 8)) for i in range(9)]
                        lo, hi = vals[0], vals[-1]
                        if hi > lo and all(math.isclose(v, lo+(hi-lo)*i/8, abs_tol=(hi-lo)*0.0001)
                                           for i,v in enumerate(vals)):
                            d.update(min=lo, max=hi, unit=param.label or "")
                except (ValueError, TypeError, RuntimeError, AttributeError):
                    pass
                descriptors[key] = d
            if req["path"] == "builtin/Time Stretch":
                descriptors["duration"] = dict(name="Duration", min=50, max=200, unit="%")
            if req["path"] == "builtin/Pitch":
                descriptors["transpose"] = dict(name="Transpose", min=-24, max=24, unit="st")
            info["descriptors"] = descriptors
        return dict(info, parameters=params)
    q = req["recipe"]
    stages = q.get("effects", [])
    paths = req.get("effect_paths", [])
    if len(stages) != len(paths):
        raise ValueError("Unresolved effect chain")
    previous = req.get("previous_effects") or []
    old = {s["id"]: s for s in previous}
    states = {}
    initial = Path("initial.bin")
    if initial.exists():
        if previous:
            with zipfile.ZipFile(initial) as f:
                if any(i.compress_type != zipfile.ZIP_STORED or i.file_size != i.compress_size for i in f.infolist()):
                    raise ValueError("Unsupported chain patch archive")
                states["source"] = f.read("source")
                for s in stages:
                    prior = old.get(s["id"])
                    if prior and prior["plugin"] == s["plugin"]:
                        states["fx/" + s["id"]] = f.read("fx/" + s["id"])
        else:
            states["source"] = initial.read_bytes()
    out = Path("render.wav")
    result, source_patch, audio = render_stage(req["path"], q, req.get("expected_identifier"),
                                         states.get("source"), "input.wav", None if stages else out)
    effects = []
    if stages:
        with zipfile.ZipFile("patch.bin", "w") as f:
            f.writestr("source", source_patch)
            for i, (s, path) in enumerate(zip(stages, paths)):
                # The source already includes the shared release tail. Preserve its extent.
                prior = old.get(s["id"], {})
                expected = prior.get("identifier") if prior.get("plugin") == s["plugin"] else None
                info, patch, audio = render_stage(path, dict(s, kind="effect", tempo=q["tempo"], tail_seconds=0),
                                           expected, states.get("fx/" + s["id"]), audio, out if i == len(stages)-1 else None)
                result["frames"] = info["frames"]
                effects.append(dict(id=s["id"], plugin=s["plugin"], identifier=info["plugin"]["identifier"]))
                f.writestr("fx/" + s["id"], patch)
    else:
        Path("patch.bin").write_bytes(source_patch)
    result["effects"] = effects
    return result


if __name__ == "__main__":
    Path("response.json").write_text(json.dumps(run(json.loads(Path("request.json").read_text()))))
