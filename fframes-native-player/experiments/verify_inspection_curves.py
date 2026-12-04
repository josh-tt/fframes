"""Compare live inspector curve pages with official FluCoMa output on the same input.

Usage: python verify_inspection_curves.py PLAYER PID CLI_BIN_DIR LIBRARY_ID/PATH AUDIO_FILE
Use a disposable running project. Requires ffmpeg, numpy and soundfile on the development machine.
"""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time

import numpy as np
import soundfile as sf

parser = argparse.ArgumentParser(description=__doc__)
for name in ("player", "pid", "cli", "source", "audio"):
    parser.add_argument(name)
args = parser.parse_args()
base = [args.player, "session", "--pid", args.pid]


def call(*command):
    return json.loads(subprocess.check_output([*base, *command]))


base.extend(["--session-id", call("get-project")["session_id"]])
inspection = call("set-library-inspection", args.source)["inspection"]


def page(channel, start, end, index):
    request = dict(channel=channel, start=start, end=end, page=index)
    call("set-library-inspection-detail", json.dumps(request))
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        result = call("get-library-browser")["inspection"]["detail"]
        if result["status"] == "ready":
            return result
        if result["status"] != "running":
            raise RuntimeError(result)
        time.sleep(0.05)
    raise TimeoutError(request)


with tempfile.TemporaryDirectory() as temp:
    mono = Path(temp) / "mono.wav"
    # Match the app's arithmetic mean for stereo. FFmpeg's default layout conversion
    # can use a different gain, which would affect MFCC C0.
    channels = sf.info(args.audio).channels
    if channels not in (1, 2):
        raise ValueError("Verification supports mono or stereo fixtures")
    subprocess.run(["ffmpeg", "-v", "error", "-i", args.audio, "-af",
                    "pan=mono|c0=0.5*c0+0.5*c1" if channels == 2 else "anull",
                    "-ar", "44100", "-c:a", "pcm_f32le", mono], check=True)
    intervals = [(0, None)]
    if inspection["bounds"]:
        intervals.append(inspection["bounds"][min(5, len(inspection["bounds"]) - 1)])
    for start, end in intervals:
        for tool, curves in [
            ("mfcc", ["mfcc"]), ("chroma", ["chroma"]),
            ("spectralshape", "centroid spread skewness kurtosis rolloff flatness crest".split()),
        ]:
            output = Path(temp) / "features.wav"
            output.unlink(missing_ok=True)
            subprocess.run([Path(args.cli) / ("fluid-" + tool), "-source", mono,
                            "-startframe", str(round(start * 44100)),
                            *(["-numframes", str(round(end * 44100) - round(start * 44100))]
                              if end is not None else []),
                            "-features", output, "-padding", "1", "-fftsettings",
                            "1024", "256", "1024", "1024",
                            *(["-normalize", "1"] if tool == "chroma" else [])], check=True)
            expected, _ = sf.read(output, always_2d=True)
            for component, channel in enumerate(curves):
                result = page(channel, start, end, 0)
                values = list(result["values"])
                for index in range(1, result["pages"]):
                    values.extend(page(channel, start, end, index)["values"])
                target = expected if len(curves) == 1 else expected[:, component]
                np.testing.assert_allclose(values, target, atol=3e-5, rtol=3e-5)
            print(f"{tool} matched {len(expected)} frames for [{start}, {end})")
