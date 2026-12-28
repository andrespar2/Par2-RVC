"""Pruebas unitarias de la política automática de tiempo real (sin torch ni audio)."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path

WORKER_DIR = Path(__file__).resolve().parents[1]
if str(WORKER_DIR) not in sys.path:
    sys.path.insert(0, str(WORKER_DIR))

import realtime_config as rc  # noqa: E402


class InitialConfigTests(unittest.TestCase):
    def test_initial_by_device(self):
        cpu = rc.initial_auto_config("cpu")
        cuda = rc.initial_auto_config("cuda")
        dml = rc.initial_auto_config("directml")
        self.assertEqual((cpu["block_ms"], cpu["extra_ms"]), (1200, 500))
        self.assertEqual((cuda["block_ms"], cuda["extra_ms"]), (250, 750))
        self.assertEqual((dml["block_ms"], dml["extra_ms"]), (400, 500))
        for item in (cpu, cuda, dml):
            self.assertTrue(item["reason"])
            self.assertGreaterEqual(item["crossfade_ms"], 20)
            self.assertLessEqual(item["crossfade_ms"], 200)

    def test_crossfade_is_clamped(self):
        self.assertEqual(rc.initial_auto_config("cpu", requested_cross_ms=999)["crossfade_ms"], 200)
        self.assertEqual(rc.initial_auto_config("cpu", requested_cross_ms=1)["crossfade_ms"], 20)


class AdaptiveConfigTests(unittest.TestCase):
    def _config(self, device="cuda", initial=None, enabled=True):
        init = initial or rc.initial_auto_config(device)
        return rc.AdaptiveConfig(device, enabled, init)

    def test_manual_never_changes(self):
        cfg = self._config("cuda", enabled=False)
        snap = cfg.snapshot()
        self.assertFalse(snap["enabled"])
        for i in range(20):
            self.assertIsNone(cfg.observe(5000.0, 250.0, 100.0 + i * 10))
            self.assertIsNone(cfg.observe_feedback(10, 0, 100.0 + i * 10))
        self.assertEqual(cfg.snapshot()["block_ms"], snap["block_ms"])
        self.assertEqual(cfg.snapshot()["changes"], 0)
        self.assertIn("manual", cfg.snapshot()["reason"].lower())

    def test_steady_processing_triggers_single_hysteresis_step_up(self):
        cfg = self._config("cuda")  # 250 ms
        self.assertIsNone(cfg.observe(500.0, 250.0, 0.0))
        self.assertIsNone(cfg.observe(500.0, 250.0, 1.0))
        self.assertIsNone(cfg.observe(500.0, 250.0, 2.0))
        # 4 muestras sostenidas: primer ajuste (sin cambio previo que respetar)
        change = cfg.observe(500.0, 250.0, 3.0)
        self.assertIsNotNone(change)
        self.assertTrue(change["changed"])
        self.assertEqual(change["block_ms"], 400)
        self.assertEqual(change["extra_ms"], 500)
        self.assertIn("aumenta", change["reason"])
        # Justo después del cambio no debe volver a ajustar (histéresis/cooldown)
        for i in range(6):
            self.assertIsNone(cfg.observe(800.0, 400.0, 3.1 + i))
        # El tamaño anterior (250) queda vetado esta sesión
        self.assertEqual(cfg.min_block_ms, 400)
        down = cfg._step_down()
        self.assertIsNone(down)

    def test_low_ratio_reduces_block_only_after_long_window_and_never_oscillates(self):
        cfg = self._config("cuda")  # 250
        # Tras bajar de 250 -> 160 no se puede volver a subir/bajar sin cooldown.
        for i in range(8):
            res = cfg.observe(20.0, 250.0, 100.0 + i)  # ratio 0.08
        # con 8 muestras y since_change=1e9 debe bajar en la última
        self.assertIsNotNone(res)
        self.assertTrue(res["changed"])
        self.assertEqual(res["block_ms"], 160)
        self.assertEqual(cfg.changes, 1)
        # No sube si el ratio sigue con margen; además el último cambio fue "down" y
        # cualquier nuevo cambio exige cooldown >= 6 s.
        for i in range(4):
            self.assertIsNone(cfg.observe(5.0, 160.0, 200.0 + i))

    def test_no_flapping_when_ratio_near_threshold(self):
        cfg = self._config("cuda")
        changes = 0
        for i in range(80):
            # 80 ms sobre el bloque vigente: 0.32 con 250 ms, 0.50 con 160 ms.
            ratio = 80.0 / float(cfg.block_ms)
            out = cfg.observe(ratio * cfg.block_ms, float(cfg.block_ms), 100.0 + i * 0.5)
            if out and out.get("changed"):
                changes += 1
        # Baja una vez de 250 a 160 ms y se estabiliza: nunca oscila ni vuelve atrás.
        self.assertEqual(changes, 1)
        self.assertEqual(cfg.block_ms, 160)

    def test_hardware_insufficient_at_max_block(self):
        cfg = self._config("cpu", initial={"block_ms": 2000, "extra_ms": 500, "crossfade_ms": 50, "reason": "test"})
        self.assertIsNone(cfg.observe(5000.0, 2000.0, 0.0))
        self.assertIsNone(cfg.observe(5000.0, 2000.0, 1.0))
        self.assertIsNone(cfg.observe(5000.0, 2000.0, 2.0))
        res = cfg.observe(5000.0, 2000.0, 10.0)
        self.assertIsNotNone(res)
        self.assertFalse(res["changed"])
        self.assertTrue(res["hardware_insufficient"])
        self.assertFalse(cfg.stable)
        self.assertIn("supera el tiempo real", res["reason"])
        # Una vez marcado no sigue ajustando ni avisando cada bloque.
        self.assertIsNone(cfg.observe(5000.0, 2000.0, 20.0))
        self.assertIsNone(cfg.observe_feedback(5, 0, 30.0))

    def test_skipped_silence_blocks_do_not_trigger_changes(self):
        cfg = self._config("cuda")
        for i in range(10):
            self.assertIsNone(cfg.observe(9999.0, 250.0, 50.0 + i, skipped=True))
        self.assertEqual(cfg.changes, 0)
        self.assertTrue(cfg.stable)

    def test_underrun_feedback_increases_block_after_events(self):
        cfg = self._config("cuda")
        self.assertIsNone(cfg.observe_feedback(1, 0, 0.0))
        self.assertIsNone(cfg.observe_feedback(1, 0, 1.0))
        res = cfg.observe_feedback(1, 0, 2.0)
        self.assertIsNotNone(res)
        self.assertTrue(res["changed"])
        self.assertEqual(res["block_ms"], 400)
        self.assertIn("cortes", res["reason"])

    def test_underrun_feedback_at_max_marks_unstable(self):
        cfg = self._config("cuda", initial={"block_ms": 2000, "extra_ms": 500, "crossfade_ms": 50, "reason": "test"})
        res = cfg.observe_feedback(3, 0, 100.0)
        self.assertIsNotNone(res)
        self.assertFalse(res["stable"])
        self.assertIn("cortes", res["reason"])


class PitchTests(unittest.TestCase):
    def test_propose_pitch_reference_and_limit(self):
        semis, reason = rc.propose_pitch_semitones(155.0)
        self.assertEqual(semis, 0)
        self.assertIn("155", reason)
        # Voz más aguda que la referencia -> recomendación negativa, limitada a -12
        low, _ = rc.propose_pitch_semitones(800.0)
        self.assertEqual(low, -12)
        high, _ = rc.propose_pitch_semitones(40.0)
        self.assertEqual(high, 12)
        semis_110, _ = rc.propose_pitch_semitones(110.0)
        self.assertEqual(semis_110, 6)  # 12*log2(155/110) = 5.94 -> +6
        none, reason = rc.propose_pitch_semitones(0)
        self.assertEqual(none, 0)
        self.assertIn("Sin F0", reason)

    def test_advisor_disabled_respects_manual_pitch(self):
        adv = rc.PitchAdvisor(False, manual_pitch=-3)
        self.assertIsNone(adv.observe(200.0, 0.9, 400.0))
        snap = adv.snapshot()
        self.assertFalse(snap["enabled"])
        self.assertEqual(snap["applied_semitones"], -3)
        self.assertFalse(snap["locked"])
        self.assertIn("manual", snap["reason"].lower())

    def test_advisor_locks_once_and_is_stable(self):
        adv = rc.PitchAdvisor(True, manual_pitch=0)
        self.assertIsNone(adv.observe(220.0, 0.9, 400.0))
        self.assertIsNone(adv.observe(210.0, 0.9, 400.0))
        self.assertFalse(adv.locked)
        change = adv.observe(200.0, 0.9, 400.0)
        self.assertIsNotNone(change)
        self.assertTrue(change["changed"])
        self.assertTrue(change["locked"])
        expected, _ = rc.propose_pitch_semitones(210.0)
        self.assertEqual(change["recommended_semitones"], expected)
        self.assertEqual(adv.applied_semitones, expected)
        # Después de bloquear no vuelve a cambiar aunque la voz cambie.
        for f0 in (90.0, 350.0, 120.0):
            self.assertIsNone(adv.observe(f0, 0.9, 400.0))
        self.assertEqual(adv.snapshot()["applied_semitones"], expected)
        self.assertEqual(adv.snapshot()["recommended_semitones"], expected)

    def test_advisor_waits_for_voiced_audio(self):
        adv = rc.PitchAdvisor(True)
        for _ in range(5):
            self.assertIsNone(adv.observe(0.0, 0.0, 400.0))
        self.assertFalse(adv.locked)
        # bloques con muy poco tramo sonoro no completan la ventana
        self.assertIsNone(adv.observe(180.0, 0.1, 400.0))
        self.assertFalse(adv.locked)
        self.assertIsNone(adv.observe(180.0, 0.9, 400.0))
        self.assertIsNone(adv.observe(180.0, 0.9, 400.0))
        res = adv.observe(180.0, 0.9, 400.0)
        self.assertIsNotNone(res)
        self.assertTrue(adv.locked)


if __name__ == "__main__":
    unittest.main()
