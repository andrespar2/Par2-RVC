"""Pruebas unitarias de las funciones puras del worker de herramientas de audio."""
from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

WORKER_DIR = Path(__file__).resolve().parents[1]
if str(WORKER_DIR) not in sys.path:
    sys.path.insert(0, str(WORKER_DIR))

import audio_tools_worker as atw  # noqa: E402


class AudioToolsUnitTests(unittest.TestCase):
    def test_intensity_clamp_and_weights(self):
        self.assertEqual(atw.clamp_intensity(150), 100)
        self.assertEqual(atw.clamp_intensity(-5), 0)
        self.assertEqual(atw.clamp_intensity("40"), 40)
        self.assertEqual(atw.clamp_intensity(None), 100)
        self.assertEqual(atw.cli_intensity_weights(0), ("1.000", "0.000"))
        self.assertEqual(atw.cli_intensity_weights(100), ("0.000", "1.000"))
        self.assertEqual(atw.cli_intensity_weights(35), ("0.650", "0.350"))

    def test_separation_spec_by_model_and_mode(self):
        two = atw.separation_spec("htdemucs", "two_stems")
        self.assertEqual([k for k, _ in two], ["vocals", "instrumental"])
        four = atw.separation_spec("htdemucs", "four_stems")
        self.assertEqual([k for k, _ in four], ["vocals", "drums", "bass", "other"])
        six = atw.separation_spec("htdemucs_6s", "six_stems")
        self.assertEqual(len(six), 6)
        self.assertIn(("guitar", "Guitarra"), six)
        self.assertIn(("piano", "Piano"), six)
        with self.assertRaises(ValueError):
            atw.separation_spec("htdemucs", "six_stems")
        with self.assertRaises(ValueError):
            atw.separation_spec("otro", "two_stems")

    def test_unique_output_path_does_not_overwrite(self):
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / "voz.wav"
            self.assertEqual(atw.unique_output_path(p), p)
            p.write_bytes(b"x")
            p2 = atw.unique_output_path(p)
            self.assertEqual(p2.name, "voz_2.wav")
            p2.write_bytes(b"x")
            self.assertEqual(atw.unique_output_path(p).name, "voz_3.wav")

    def test_denoise_graph_mono_and_stereo_include_rnnoise_and_trim(self):
        mono = atw.denoise_filter_graph(1, 44100, 44100, "bd.rnnn", 100)
        self.assertIn("arnndn=m=bd.rnnn", mono)
        self.assertIn("aresample=48000", mono)
        self.assertIn("end_sample=44100", mono)
        self.assertIn("weights='0.000 1.000'", mono)
        stereo = atw.denoise_filter_graph(2, 48000, 479539, "bd.rnnn", 40)
        self.assertIn("channelsplit=channel_layout=stereo", stereo)
        self.assertIn("join=inputs=2:channel_layout=stereo", stereo)
        self.assertIn("weights='0.600 0.400'", stereo)
        self.assertIn("start_sample=479:end_sample=480018", stereo)
        self.assertIn("end_sample=479539", stereo)
        with self.assertRaises(ValueError):
            atw.denoise_filter_graph(3, 48000, 1000, "bd.rnnn", 50)
        with self.assertRaises(ValueError):
            atw.denoise_filter_graph(1, 0, 1000, "bd.rnnn", 50)

    def test_codec_args_supported_and_rejected(self):
        self.assertEqual(atw.codec_args("wav")[0], "-c:a")
        self.assertEqual(atw.codec_args("flac")[1], "flac")
        self.assertEqual(atw.codec_args("mp3")[1], "libmp3lame")
        with self.assertRaises(ValueError):
            atw.codec_args("ogg")

    def test_stem_combination_two_and_six(self):
        class FakeTensor:
            def __init__(self, value):
                self._value = value

            def detach(self):
                return self

            def cpu(self):
                return self

            def float(self):
                return self

            def numpy(self):
                return self._value

        import numpy as np

        one = np.ones((2, 10), dtype="float32")
        stems = {k: FakeTensor(one * i) for i, k in enumerate(["drums", "bass", "other", "vocals", "guitar", "piano"], start=1)}
        two = atw.build_stem_tensors(stems, ["drums", "bass", "other", "vocals", "guitar", "piano"], "two_stems")
        self.assertEqual(set(two.keys()), {"vocals", "instrumental"})
        # instrumental = drums(1)+bass(2)+other(3)+guitar(5)+piano(6) = 17
        self.assertTrue(np.allclose(two["instrumental"], 17.0))
        self.assertTrue(np.allclose(two["vocals"], 4.0))
        four = atw.build_stem_tensors(stems, ["drums", "bass", "other", "vocals", "guitar", "piano"], "four_stems")
        self.assertTrue(np.allclose(four["other"], 3.0 + 5.0 + 6.0))
        six = atw.build_stem_tensors(stems, ["drums", "bass", "other", "vocals", "guitar", "piano"], "six_stems")
        self.assertEqual(len(six), 6)


if __name__ == "__main__":
    unittest.main()
