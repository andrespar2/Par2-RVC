"""Política pura de configuración automática de tiempo real (sin dependencias de audio/torch).

Incluye:
- Selección inicial de bloque/contexto según dispositivo real (CPU/CUDA/DirectML).
- Adaptación con histéresis, ventanas de estabilización y aviso honesto de hardware
  insuficiente.
- Asesor de pitch automático estable (recomendación bloqueada una vez por sesión).

Conceptos adaptados de Applio (MIT License, Copyright (c) 2026 AI Hispano,
https://github.com/IAHispano/Applio): `automatic_block_frame`, umbral propuesto de F0
(155 Hz) y ajuste por histéresis. El código es propio y solo decide parámetros; no
sintetiza ni modifica la voz. Ver `engines/worker/THIRD_PARTY_NOTICES.md`.
"""
from __future__ import annotations

from collections import deque
import math
import statistics

AUTO_BLOCK_STEPS = (100, 160, 250, 400, 600, 800, 1000, 1200, 1600, 2000)
MIN_BLOCK_MS = 100
MAX_BLOCK_MS = 2000
MIN_EXTRA_MS = 500
MAX_CROSSFADE_MS = 200
DEFAULT_PITCH_THRESHOLD_HZ = 155.0
DEFAULT_PITCH_LIMIT_ST = 12


def _clamp_block(block_ms) -> int:
    try:
        value = int(round(float(block_ms)))
    except Exception:
        value = 250
    return max(MIN_BLOCK_MS, min(MAX_BLOCK_MS, value))


def _clamp_crossfade(cross_ms) -> int:
    try:
        value = int(round(float(cross_ms)))
    except Exception:
        value = 50
    return max(20, min(MAX_CROSSFADE_MS, value))


def initial_auto_config(device_kind: str, requested_block_ms=250, requested_extra_ms=1000, requested_cross_ms=50) -> dict:
    """Configuración inicial del modo Automático según el dispositivo real de inferencia.

    En CPU se parte de un bloque grande y contexto corto (mejor rendimiento efectivo);
    en CUDA se parte de un bloque pequeño para baja latencia y se ajustará con mediciones.
    En DirectML (experimental) se usa un punto intermedio conservador.
    """
    kind = (device_kind or "cpu").lower()
    cross = _clamp_crossfade(requested_cross_ms or 50)
    if kind == "cuda":
        block, extra = 250, 750
        reason = "GPU CUDA detectada: bloque inicial de 250 ms y contexto de 750 ms; se ajustará según el tiempo real medido."
    elif kind == "directml":
        block, extra = 400, 500
        reason = "GPU DirectML (experimental): bloque inicial conservador de 400 ms y contexto de 500 ms."
    else:
        block, extra = 1200, 500
        reason = "CPU detectada: bloque inicial grande de 1200 ms y contexto mínimo de 500 ms para maximizar el rendimiento efectivo."
    return {"block_ms": block, "extra_ms": extra, "crossfade_ms": cross, "reason": reason}


class AdaptiveConfig:
    """Ajuste automático de bloque/contexto con ventanas, histéresis y límites.

    - Sube el tamaño de bloque si el procesamiento supera de forma sostenida ~85 % del
      tiempo disponible del bloque (o si llegan cortes de reproducción).
    - Baja el bloque solo tras una ventana estable más larga, con pausa mínima entre
      cambios y sin volver a un tamaño que ya resultó insuficiente.
    - Al llegar al bloque máximo con procesamiento > 100 % marca `stable=False` y explica
      que el hardware no alcanza el tiempo real; no sigue cambiando parámetros.
    - En modo manual no cambia nada.
    """

    def __init__(self, device_kind: str, enabled: bool, initial: dict):
        self.device_kind = (device_kind or "cpu").lower()
        self.enabled = bool(enabled)
        self.block_ms = _clamp_block(initial.get("block_ms", 250))
        self.extra_ms = max(MIN_EXTRA_MS, int(round(float(initial.get("extra_ms", 1000)))))
        self.crossfade_ms = _clamp_crossfade(initial.get("crossfade_ms", 50))
        self.min_block_ms = MIN_BLOCK_MS
        self.samples: deque[float] = deque(maxlen=12)
        self.last_change_at: float | None = None
        self.last_direction: str | None = None
        self.changes = 0
        self.stable = True
        self.reason = initial.get("reason", "") if self.enabled else "Modo manual: los parámetros no se modifican automáticamente."
        self.hardware_insufficient = False
        self.underrun_events = 0

    def snapshot(self) -> dict:
        return {
            "enabled": self.enabled,
            "device_kind": self.device_kind,
            "block_ms": self.block_ms,
            "extra_ms": self.extra_ms,
            "crossfade_ms": self.crossfade_ms,
            "changes": self.changes,
            "stable": self.stable,
            "hardware_insufficient": self.hardware_insufficient,
            "reason": self.reason,
        }

    def _step_up(self) -> int | None:
        for step in AUTO_BLOCK_STEPS:
            if step > self.block_ms:
                return step
        return None

    def _step_down(self) -> int | None:
        previous: int | None = None
        for step in AUTO_BLOCK_STEPS:
            if step >= self.block_ms:
                break
            previous = step
        if previous is None or previous < self.min_block_ms:
            return None
        return previous

    def _apply(self, new_block: int, now: float, direction: str, reason: str) -> dict:
        self.block_ms = _clamp_block(new_block)
        # En modo auto el contexto extra se mantiene en el mínimo al subir carga para no
        # encarecer cada bloque; nunca se cambia la voz ni el pitch.
        self.extra_ms = max(MIN_EXTRA_MS, min(self.extra_ms, 500)) if direction == "up" else self.extra_ms
        self.changes += 1
        self.last_change_at = now
        self.last_direction = direction
        self.samples.clear()
        self.reason = reason
        if direction == "up":
            # Nunca reintentar un bloque que ya resultó demasiado pequeño en esta sesión.
            self.min_block_ms = max(self.min_block_ms, self.block_ms)
        return {
            "changed": True,
            "block_ms": self.block_ms,
            "extra_ms": self.extra_ms,
            "crossfade_ms": self.crossfade_ms,
            "changes": self.changes,
            "stable": self.stable,
            "hardware_insufficient": self.hardware_insufficient,
            "reason": self.reason,
        }

    def observe(self, processing_ms: float, block_ms_effective: float, now: float, skipped: bool = False) -> dict | None:
        if not self.enabled or skipped or self.hardware_insufficient:
            return None
        if not math.isfinite(processing_ms) or block_ms_effective <= 0:
            return None
        ratio = processing_ms / block_ms_effective
        self.samples.append(ratio)

        since_change = 1e9 if self.last_change_at is None else now - self.last_change_at
        if len(self.samples) < 4 or since_change < 6.0:
            return None
        recent = list(self.samples)[-4:]
        avg_ratio = sum(recent) / len(recent)

        if avg_ratio > 0.85:
            next_block = self._step_up()
            if next_block is not None:
                reason = (
                    f"Procesamiento {processing_ms:.0f} ms por bloque de {block_ms_effective:.0f} ms "
                    f"({avg_ratio * 100:.0f} %): se aumenta el bloque a {next_block} ms para reducir la sobrecarga."
                )
                return self._apply(next_block, now, "up", reason)
            # Ya en el máximo (o sin siguiente paso): declarar hardware insuficiente una vez.
            self.hardware_insufficient = True
            self.stable = False
            self.reason = (
                f"La inferencia ({processing_ms:.0f} ms) supera el tiempo real disponible incluso con "
                f"bloques de {self.block_ms} ms. Se descartará audio obsoleto para evitar latencia acumulada; "
                "usa una GPU compatible o un modelo más ligero."
            )
            return {
                "changed": False,
                "block_ms": self.block_ms,
                "extra_ms": self.extra_ms,
                "crossfade_ms": self.crossfade_ms,
                "changes": self.changes,
                "stable": self.stable,
                "hardware_insufficient": True,
                "reason": self.reason,
            }

        # Bajar latencia solo con margen amplio, ventana más larga y sin oscilar.
        if avg_ratio < 0.40 and len(self.samples) >= 8 and since_change >= 12.0 and self.last_direction != "up":
            next_block = self._step_down()
            if next_block is not None and next_block >= self.min_block_ms:
                reason = (
                    f"Margen de rendimiento amplio ({avg_ratio * 100:.0f} % del bloque): "
                    f"se reduce el bloque a {next_block} ms para bajar la latencia."
                )
                return self._apply(next_block, now, "down", reason)
        return None

    def observe_feedback(self, underruns_delta: int, dropped_delta: int, now: float) -> dict | None:
        """Ajusta si llegan cortes de reproducción sostenidos con margen de CPU/GPU."""
        if not self.enabled or self.hardware_insufficient:
            return None
        if underruns_delta <= 0:
            return None
        self.underrun_events += underruns_delta
        if self.underrun_events < 3:
            return None
        self.underrun_events = 0
        since_change = 1e9 if self.last_change_at is None else now - self.last_change_at
        if since_change < 8.0:
            return None
        next_block = self._step_up()
        if next_block is None:
            self.stable = False
            self.reason = (
                f"Se detectan cortes de reproducción incluso con bloques de {self.block_ms} ms; "
                "el hardware no mantiene el tiempo real de forma estable."
            )
            return {
                "changed": False,
                "block_ms": self.block_ms,
                "extra_ms": self.extra_ms,
                "crossfade_ms": self.crossfade_ms,
                "changes": self.changes,
                "stable": False,
                "hardware_insufficient": False,
                "reason": self.reason,
            }
        reason = (
            f"Se detectaron cortes de reproducción con bloque de {self.block_ms} ms: "
            f"se aumenta a {next_block} ms para estabilizar el audio."
        )
        return self._apply(next_block, now, "up", reason)


def propose_pitch_semitones(
    median_f0_hz: float,
    threshold_hz: float = DEFAULT_PITCH_THRESHOLD_HZ,
    limit: int = DEFAULT_PITCH_LIMIT_ST,
) -> tuple[int, str]:
    """Recomendación de desplazamiento en semitonos a partir de la F0 de entrada.

    Adaptado de Applio `proposed_pitch` (MIT, Copyright (c) 2026 AI Hispano):
    `round(12 * log2(threshold / median_f0))` limitado a ±`limit`. Devuelve un valor
    estable y justificable; si no hay F0 válida no propone cambio.
    """
    try:
        f0 = float(median_f0_hz)
    except Exception:
        f0 = 0.0
    try:
        threshold = float(threshold_hz)
    except Exception:
        threshold = DEFAULT_PITCH_THRESHOLD_HZ
    if not math.isfinite(threshold) or threshold <= 0:
        threshold = DEFAULT_PITCH_THRESHOLD_HZ
    if not math.isfinite(f0) or f0 <= 0:
        return 0, "Sin F0 sonora suficiente en la entrada: no se propone desplazamiento automático (0 st)."
    raw = 12.0 * math.log2(threshold / f0)
    semis = int(max(-limit, min(limit, round(raw))))
    reason = (
        f"F0 mediana de entrada {f0:.0f} Hz frente a referencia {threshold:.0f} Hz: "
        f"recomendación {semis:+d} st (límite ±{limit})."
    )
    return semis, reason


class PitchAdvisor:
    """Recomendación automática de pitch estable y bloqueada una vez por sesión.

    - No cambia los semitonos de forma continua: recopila una ventana de F0 y aplica una
      única recomendación cuando hay voz suficiente; después queda bloqueada.
    - Si está desactivado, respeta el valor manual del usuario sin tocarlo.
    - Es independiente del algoritmo F0: este motor solo dispone de AstraF0.
    """

    def __init__(
        self,
        enabled: bool,
        manual_pitch: int = 0,
        threshold_hz: float = DEFAULT_PITCH_THRESHOLD_HZ,
        limit: int = DEFAULT_PITCH_LIMIT_ST,
        min_voiced_ms: float = 1000.0,
        min_blocks: int = 3,
    ):
        self.enabled = bool(enabled)
        self.manual_pitch = int(manual_pitch)
        self.threshold_hz = float(threshold_hz)
        self.limit = int(limit)
        self.min_voiced_ms = float(min_voiced_ms)
        self.min_blocks = int(min_blocks)
        self.samples: list[float] = []
        self.voiced_ms = 0.0
        self.blocks = 0
        self.locked = False
        self.applied_semitones = self.manual_pitch
        self.recommended_semitones: int | None = None
        self.last_median_f0_hz: float | None = None
        self.reason = (
            "Pitch manual: "
            f"{self.manual_pitch:+d} st (recomendación automática desactivada)."
            if not self.enabled
            else "Pitch automático activo: recopilando F0 de entrada para una recomendación estable..."
        )

    def snapshot(self) -> dict:
        return {
            "enabled": self.enabled,
            "manual_pitch": self.manual_pitch,
            "applied_semitones": self.applied_semitones,
            "recommended_semitones": self.recommended_semitones,
            "last_median_f0_hz": self.last_median_f0_hz,
            "locked": self.locked,
            "voiced_ms": round(self.voiced_ms, 1),
            "threshold_hz": self.threshold_hz,
            "reason": self.reason,
        }

    def observe(self, f0_median_hz: float | None, voiced_ratio: float, block_ms: float) -> dict | None:
        """Registra F0 de un bloque procesado. Devuelve un cambio solo al bloquear."""
        if not self.enabled or self.locked:
            return None
        self.blocks += 1
        try:
            ratio = max(0.0, min(1.0, float(voiced_ratio)))
        except Exception:
            ratio = 0.0
        if f0_median_hz is not None:
            try:
                value = float(f0_median_hz)
            except Exception:
                value = 0.0
            if math.isfinite(value) and value > 0 and ratio >= 0.05:
                self.last_median_f0_hz = value
                self.samples.append(value)
                self.voiced_ms += max(0.0, float(block_ms)) * ratio
        if len(self.samples) < self.min_blocks or self.voiced_ms < self.min_voiced_ms:
            if self.voiced_ms > 0:
                self.reason = (
                    "Pitch automático activo: recopilando F0 de entrada "
                    f"({self.voiced_ms:.0f}/{self.min_voiced_ms:.0f} ms sonoros)."
                )
            return None
        median_f0 = float(statistics.median(self.samples))
        semis, reason = propose_pitch_semitones(median_f0, self.threshold_hz, self.limit)
        self.recommended_semitones = semis
        self.applied_semitones = semis
        self.locked = True
        self.reason = f"Pitch automático bloqueado tras calibración: {reason}"
        return {
            "changed": True,
            "pitch_used": semis,
            "recommended_semitones": semis,
            "median_f0_hz": round(median_f0, 1),
            "locked": True,
            "reason": self.reason,
        }
