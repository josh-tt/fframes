"""Run with the Pedalboard environment and FFRAMES_HOST_BINARY set to the built player."""
import os
import runpy
import unittest
from pathlib import Path

import numpy as np

worker = runpy.run_path(str(Path(__file__).resolve().parents[1] /
                            "src/projects/processing/pedalboard_worker.py"))


class SampleEffects(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("FFRAMES_HOST_BINARY"), "set FFRAMES_HOST_BINARY")
    def test_octave_preserves_stereo_and_duration(self):
        tone = np.sin(2*np.pi*440*np.arange(48000)/48000).astype("float32")
        source = np.stack([tone, tone*.5])
        _, _, result = worker["render_stage"](
            "builtin/Pitch", dict(kind="effect", tempo=120, tail_seconds=0,
                                  parameters={"transpose": .75}), None, None, source, None)
        self.assertEqual(result.shape, source.shape)
        for channel in result:
            middle = channel[12000:36000]
            freq = 2 * np.argmax(np.abs(np.fft.rfft(middle*np.hanning(len(middle)))))
            self.assertAlmostEqual(freq, 880, delta=2)

    @unittest.skipUnless(os.environ.get("FFRAMES_HOST_BINARY"), "set FFRAMES_HOST_BINARY")
    def test_time_stretch_preserves_pitch_at_both_limits(self):
        t = np.arange(48000)/48000
        source = np.stack([np.sin(2*np.pi*f*t) for f in (440,660)]).astype("float32")
        for value, frames in ((0,24000),(1,96000)):
            meta, _, audio = worker["render_stage"]("builtin/Time Stretch",
                dict(kind="effect", parameters={"duration":value},tail_seconds=0), None, None, source, None)
            self.assertEqual(meta["frames"], frames)
            self.assertEqual(audio.shape,(2,frames))
            for channel, hz in zip(audio,(440,660)):
                x=channel[frames//4:3*frames//4]
                peak=np.argmax(np.abs(np.fft.rfft(x*np.hanning(len(x)))))*48000/len(x)
                self.assertAlmostEqual(peak,hz,delta=5)

    def test_bend_changes_only_the_outgoing_segment(self):
        events = dict((frame, val) for frame, _, val in worker["lane_events"]("mix", {
            0: (0, "linear", 1), 128: (1, "step", 0), 256: (.5, "smooth", 0)}))
        self.assertAlmostEqual(events[64], .5**8)
        self.assertEqual(events[128], 1)
        self.assertNotIn(192, events)
        self.assertEqual(events[256], .5)


if __name__ == "__main__":
    unittest.main()
