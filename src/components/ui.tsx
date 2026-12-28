import React, { useEffect } from "react";
import { AlertTriangle, CheckCircle2, Info, Loader2, X, XCircle } from "lucide-react";
import { cn } from "../utils";
import { fileUrl } from "../api";
import type { ToastType } from "../state/AppContext";

export type Tone = "neutral" | "success" | "warning" | "danger" | "info" | "accent" | "ai";

export function Badge({ tone = "neutral", children, className, icon }: { tone?: Tone; children: React.ReactNode; className?: string; icon?: React.ReactNode }) {
  return (
    <span className={cn("badge", `badge-${tone}`, className)}>
      {icon}
      {children}
    </span>
  );
}

export function Avatar({ name, path, size = "md" }: { name: string; path?: string | null; size?: "sm" | "md" | "lg" | "xl" }) {
  const [failed, setFailed] = React.useState(false);
  useEffect(() => { setFailed(false); }, [path]);
  const initials = name
    .trim()
    .split(/\s+/)
    .slice(0, 2)
    .map((w) => w[0]?.toUpperCase() ?? "")
    .join("") || "?";
  return (
    <div className={cn("avatar", size === "sm" && "sm", size === "lg" && "lg", size === "xl" && "xl")}>
      {path && !failed ? (
        <img src={fileUrl(path)} alt={name} onError={() => setFailed(true)} />
      ) : (
        initials
      )}
    </div>
  );
}

export function Modal({
  open,
  title,
  subtitle,
  onClose,
  children,
  footer,
  size = "md",
}: {
  open: boolean;
  title: string;
  subtitle?: string;
  onClose: () => void;
  children: React.ReactNode;
  footer?: React.ReactNode;
  size?: "md" | "lg" | "xl";
}) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);
  if (!open) return null;
  return (
    <div className="modal-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className={cn("modal", size === "lg" && "modal-lg", size === "xl" && "modal-xl")} role="dialog" aria-modal="true">
        <div className="modal-header">
          <div className="min-w-0">
            <h3 className="modal-title">{title}</h3>
            {subtitle && <div className="modal-subtitle">{subtitle}</div>}
          </div>
          <button className="btn btn-ghost btn-sm btn-icon" onClick={onClose} aria-label="Cerrar">
            <X size={16} />
          </button>
        </div>
        <div className="modal-body">{children}</div>
        {footer && <div className="modal-footer">{footer}</div>}
      </div>
    </div>
  );
}

export function ConfirmDialog({
  open,
  title,
  children,
  confirmLabel = "Confirmar",
  cancelLabel = "Cancelar",
  tone = "primary",
  busy = false,
  confirmDisabled = false,
  onConfirm,
  onCancel,
}: {
  open: boolean;
  title: string;
  children?: React.ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  tone?: "primary" | "danger";
  busy?: boolean;
  confirmDisabled?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <Modal
      open={open}
      title={title}
      onClose={busy ? () => undefined : onCancel}
      footer={
        <>
          <button className="btn" onClick={onCancel} disabled={busy}>{cancelLabel}</button>
          <button className={cn("btn", tone === "danger" ? "btn-danger" : "btn-primary")} onClick={onConfirm} disabled={busy || confirmDisabled}>
            {busy && <Loader2 size={15} className="spin" />}
            {confirmLabel}
          </button>
        </>
      }
    >
      {children}
    </Modal>
  );
}

export function EmptyState({ icon, title, text, action }: { icon: React.ReactNode; title: string; text?: string; action?: React.ReactNode }) {
  return (
    <div className="empty">
      <div className="empty-icon">{icon}</div>
      <div className="empty-title">{title}</div>
      {text && <div className="empty-text">{text}</div>}
      {action && <div className="mt-8">{action}</div>}
    </div>
  );
}

export function ProgressBar({ value, tone = "gradient", animated = false, size = "md" }: { value: number; tone?: "gradient" | "green" | "amber" | "red"; animated?: boolean; size?: "sm" | "md" | "lg" }) {
  const pct = Math.max(0, Math.min(100, value));
  return (
    <div className={cn("progress", size === "sm" && "progress-sm", size === "lg" && "progress-lg")}>
      <div className={cn("progress-bar", tone === "green" && "green", tone === "amber" && "amber", tone === "red" && "red", animated && "animated")} style={{ width: `${pct}%` }} />
    </div>
  );
}

export function StatCard({ icon, label, value, sub, tone = "violet" }: { icon: React.ReactNode; label: string; value: React.ReactNode; sub?: string; tone?: "violet" | "cyan" | "green" | "amber" | "pink" }) {
  return (
    <div className="stat-card">
      <div className={cn("stat-icon", tone === "cyan" && "cyan", tone === "green" && "green", tone === "amber" && "amber", tone === "pink" && "pink")}>{icon}</div>
      <div className="min-w-0">
        <div className="stat-label">{label}</div>
        <div className="stat-value">{value}</div>
        {sub && <div className="stat-sub">{sub}</div>}
      </div>
    </div>
  );
}

export function Toggle({ checked, onChange, label, disabled = false }: { checked: boolean; onChange: (v: boolean) => void; label?: React.ReactNode; disabled?: boolean }) {
  return (
    <label className={cn("switch", disabled && "pointer")} style={disabled ? { cursor: "not-allowed", opacity: 0.6 } : undefined}>
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} disabled={disabled} />
      <span className="switch-track" />
      {label && <span>{label}</span>}
    </label>
  );
}

export function SliderField({
  label,
  value,
  min,
  max,
  step,
  onChange,
  format,
  hint,
  disabled = false,
  right,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  onChange: (v: number) => void;
  format?: (v: number) => string;
  hint?: string;
  disabled?: boolean;
  right?: React.ReactNode;
}) {
  const pct = ((value - min) / (max - min)) * 100;
  return (
    <div className="field">
      <div className="field-label">
        <span>{label}</span>
        {right}
      </div>
      <div className="slider-row">
        <input
          type="range"
          className="slider"
          min={min}
          max={max}
          step={step}
          value={value}
          disabled={disabled}
          style={{ ["--fill" as string]: `${Math.max(0, Math.min(100, pct))}%` }}
          onChange={(e) => onChange(Number(e.target.value))}
        />
        <span className="slider-val">{format ? format(value) : value}</span>
      </div>
      {hint && <div className="field-hint">{hint}</div>}
    </div>
  );
}

export function LoadingBlock({ label = "Cargando..." }: { label?: string }) {
  return (
    <div className="empty">
      <Loader2 size={26} className="spin" color="#9b85ff" />
      <div className="empty-text">{label}</div>
    </div>
  );
}

export function Alert({ tone = "info", title, children, icon }: { tone?: "info" | "warning" | "danger" | "success"; title?: string; children?: React.ReactNode; icon?: React.ReactNode }) {
  const defaultIcon = tone === "warning" ? <AlertTriangle size={17} /> : tone === "danger" ? <XCircle size={17} /> : tone === "success" ? <CheckCircle2 size={17} /> : <Info size={17} />;
  return (
    <div className={cn("alert", `alert-${tone}`)}>
      {icon ?? defaultIcon}
      <div className="min-w-0">
        {title && <div className="alert-title">{title}</div>}
        {children && <div>{children}</div>}
      </div>
    </div>
  );
}

export function ToastIcon({ type }: { type: ToastType }) {
  if (type === "success") return <CheckCircle2 size={18} />;
  if (type === "error") return <XCircle size={18} />;
  if (type === "warning") return <AlertTriangle size={18} />;
  return <Info size={18} />;
}

export function Segmented<T extends string>({ value, options, onChange }: { value: T; options: Array<{ value: T; label: React.ReactNode }>; onChange: (v: T) => void }) {
  return (
    <div className="tabbar">
      {options.map((opt) => (
        <button key={opt.value} type="button" className={cn("tab", value === opt.value && "active")} onClick={() => onChange(opt.value)}>
          {opt.label}
        </button>
      ))}
    </div>
  );
}

export function KeyValue({ label, value, mono = false }: { label: string; value: React.ReactNode; mono?: boolean }) {
  return (
    <div className="kv">
      <div className="kv-label">{label}</div>
      <div className={cn("kv-value", mono && "mono")}>{value}</div>
    </div>
  );
}
