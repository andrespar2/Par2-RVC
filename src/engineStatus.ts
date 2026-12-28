import type { EngineProbe } from "./types";

export function probeLoaded(probe: EngineProbe | null | undefined): boolean {
  return !!probe && probe.ok !== null && probe.ok !== undefined;
}

export function probeReady(probe: EngineProbe | null | undefined): boolean {
  return !!probe && probe.ok === true && (probe.missing_assets?.length ?? 0) === 0;
}

export function probeSummary(probe: EngineProbe | null | undefined): { label: string; sub: string; tone: "ok" | "warn" | "err" } {
  if (!probe || probe.ok === null || probe.ok === undefined) {
    return { label: "Analizando motor…", sub: "Comprobando Python, PyTorch y modelos RVC", tone: "warn" };
  }
  if (probe.ok === false) {
    return { label: "Motor no disponible", sub: probe.error ?? "Faltan componentes del motor de IA", tone: "err" };
  }
  if ((probe.missing_assets?.length ?? 0) > 0) {
    return { label: "Motor incompleto", sub: `Faltan ${probe.missing_assets!.length} recurso(s) del motor`, tone: "err" };
  }
  const dev = probe.inference_device ?? "cpu";
  return { label: "Motor listo", sub: dev === "cpu" ? "Inferencia en CPU" : dev.startsWith("cuda") ? "GPU NVIDIA CUDA" : "GPU DirectML", tone: "ok" };
}

export function inferenceDeviceText(probe: EngineProbe | null | undefined): string {
  if (!probe || !probe.ok) return "No disponible";
  const device = probe.inference_device ?? "cpu";
  if (device.startsWith("cuda")) {
    const gpu = probe.cuda_devices?.[0]?.name;
    return `GPU CUDA${gpu ? ` · ${gpu}` : ""} (${probe.inference_precision ?? "fp16"})`;
  }
  if (device.startsWith("privateuseone")) {
    return `GPU DirectML · ${probe.directml_device_name ?? "DirectX 12"} (fp32)`;
  }
  return probe.directml_available
    ? "CPU (fp32) · DirectML disponible solo en modo GPU experimental"
    : "CPU (fp32)";
}

export function hasCuda(probe: EngineProbe | null | undefined): boolean {
  return !!probe && (probe.cuda_available ?? probe.cudaAvailable) === true;
}

export function quickCudaHint(probe: EngineProbe | null | undefined): string {
  if (!probe) return "Analizando…";
  if (hasCuda(probe)) return "GPU NVIDIA CUDA detectada";
  if (probe.directml_available) return "Sin CUDA: modo Automático usa CPU (DirectML experimental disponible en modo GPU)";
  return "Sin CUDA: el entrenamiento y la inferencia usan CPU";
}
