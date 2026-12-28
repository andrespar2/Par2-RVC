"""Pruebas unitarias de los workers Python de Par2 RVC (sin cargar modelos)."""
import importlib.util
import py_compile
import sys
import unittest
from pathlib import Path

WORKERS = Path(__file__).resolve().parents[1]


def load_module(name: str, file: str):
    spec = importlib.util.spec_from_file_location(name, WORKERS / file)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


class TrainingWorkerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tw = load_module("par2_training_worker_test", "training_worker.py")

    def test_parse_progress_fraction(self):
        self.assertAlmostEqual(self.tw._parse_numbers("[F0] Progress: 4/10"), 0.4)
        self.assertEqual(self.tw._parse_numbers("Preprocess: 1/12 | 3/12"), 1 / 12)
        self.assertEqual(self.tw._parse_numbers("100% completado"), None)
        self.assertEqual(self.tw._parse_numbers("nada"), None)
        self.assertEqual(self.tw._parse_numbers("5/0"), None)
        self.assertEqual(self.tw._parse_numbers("8/3"), None)

    def test_emit_protocol_line(self):
        import contextlib
        import io
        import json

        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            self.tw.emit({"type": "stage", "stage": "train", "progress": 0.5})
        line = buf.getvalue().strip()
        self.assertTrue(line.startswith("PAR2_EVENT "))
        payload = json.loads(line[len("PAR2_EVENT "):])
        self.assertEqual(payload["stage"], "train")
        self.assertEqual(payload["progress"], 0.5)

    def test_stage_error_message(self):
        err = self.tw.StageError("train", 1, "fallo de prueba")
        self.assertIn("train", str(err))
        self.assertEqual(err.code, 1)


class WorkerCompilationTests(unittest.TestCase):
    def test_all_workers_compile(self):
        files = sorted(WORKERS.glob("*.py"))
        self.assertGreaterEqual(len(files), 5)
        for path in files:
            with self.subTest(file=path.name):
                py_compile.compile(str(path), doraise=True)

    def test_probe_parser_contract(self):
        """La sonda debe documentar el prefijo que Rust busca en stdout."""
        text = (WORKERS / "probe.py").read_text(encoding="utf-8")
        self.assertIn('RESULT_PREFIX = "PAR2_JSON "', text)
        self.assertIn("def _probe", text)
        text = (WORKERS / "inspect_model.py").read_text(encoding="utf-8")
        self.assertIn('PREFIX = "PAR2_JSON "', text)
        self.assertIn("emb_g.weight", text)
        text = (WORKERS / "realtime_worker.py").read_text(encoding="utf-8")
        self.assertIn("PAR2_TCP_PORT", text)

    def test_offline_wrapper_forces_cpu_by_blocking_directml(self):
        text = (WORKERS / "offline_convert.py").read_text(encoding="utf-8")
        self.assertIn('sys.modules["torch_directml"] = None', text)
        self.assertIn("from infer import cli", text)

    def test_training_worker_creates_rvc_output_dirs(self):
        text = (WORKERS / "training_worker.py").read_text(encoding="utf-8")
        self.assertIn("assets/weights", text)
        self.assertIn("assets/indices", text)
        self.assertIn("export_inference_from_checkpoint", text)


if __name__ == "__main__":
    unittest.main(verbosity=2)
