import type { ActivationStatus } from "./types";

export type ActivationTone = "success" | "warning" | "danger" | "info" | "neutral" | "accent";

export interface ActivationInfo {
  label: string;
  title: string;
  tone: ActivationTone;
}

export function activationInfo(state: string): ActivationInfo {
  switch (state) {
    case "active":
      return { label: "Activada", title: "Producto activado", tone: "success" };
    case "unactivated":
      return { label: "Sin activar", title: "Producto no activado", tone: "neutral" };
    case "expired":
      return { label: "Vencida", title: "La activación ha vencido", tone: "warning" };
    case "inactive":
      return { label: "Desactivada", title: "Activación desactivada", tone: "warning" };
    case "corrupt":
      return { label: "Datos dañados", title: "Datos de activación dañados", tone: "danger" };
    case "clock_rollback":
      return { label: "Reloj alterado", title: "Fecha del sistema incorrecta", tone: "danger" };
    default:
      return { label: state || "Desconocido", title: "Estado de activación", tone: "neutral" };
  }
}

export function remainingText(status: ActivationStatus | null | undefined): string {
  if (!status) return "—";
  if (status.usable && status.remainingText) return status.remainingText;
  if (status.state === "expired") return "Vencida";
  if (status.remainingText) return status.remainingText;
  return "—";
}
