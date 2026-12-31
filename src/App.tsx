import { lazy, Suspense, useEffect, useRef } from "react";
import {
  AlertTriangle,
  Cpu,
  FileAudio,
  GraduationCap,
  History,
  Home,
  Library,
  Loader2,
  MemoryStick,
  Mic,
  Radio,
  RefreshCw,
  Settings,
  Speech,
  Sparkles,
  Volume2,
  Waves,
  X,
  XCircle,
  CheckCircle2,
  Info,
} from "lucide-react";
import { AppProvider, useApp, type Toast } from "./state/AppContext";
import type { PageId } from "./types";
import { cn, formatBytes } from "./utils";
import { probeSummary } from "./engineStatus";
import { ToastIcon } from "./components/ui";
import { ActivationGate } from "./components/ActivationGate";
import { AdminPanel } from "./components/AdminPanel";
import { HomePage } from "./pages/HomePage";
import { TrainingPage } from "./pages/TrainingPage";
import { LibraryPage } from "./pages/LibraryPage";
import { RealtimePage } from "./pages/RealtimePage";
import { ConvertPage } from "./pages/ConvertPage";
import { TtsPage } from "./pages/TtsPage";
// Las herramientas de audio se cargan bajo demanda para no aumentar el arranque ni el bundle inicial.
const SeparationPage = lazy(() => import("./pages/SeparationPage").then((m) => ({ default: m.SeparationPage })));
const DenoisePage = lazy(() => import("./pages/DenoisePage").then((m) => ({ default: m.DenoisePage })));
import { RecordingsPage } from "./pages/RecordingsPage";
import { HistoryPage } from "./pages/HistoryPage";
import { SettingsPage } from "./pages/SettingsPage";

const PAGE_TITLES: Record<PageId, string> = {
  home: "Inicio",
  training: "Entrenamiento de voces",
  library: "Biblioteca de voces",
  realtime: "Conversión en tiempo real",
  convert: "Conversión de grabaciones",
  separation: "Separación de pistas",
  denoise: "Reducción de ruido",
  tts: "Texto a voz",
  recordings: "Grabaciones",
  history: "Historial de actividades",
  settings: "Configuración",
};

const NAV_GROUPS: Array<{ label: string; items: Array<{ id: PageId; label: string; icon: React.ReactNode }> }> = [
  {
    label: "Estudio",
    items: [
      { id: "home", label: "Inicio", icon: <Home size={17} /> },
      { id: "training", label: "Entrenamiento", icon: <GraduationCap size={17} /> },
      { id: "library", label: "Biblioteca", icon: <Library size={17} /> },
      { id: "realtime", label: "Tiempo real", icon: <Radio size={17} /> },
      { id: "convert", label: "Conversión", icon: <FileAudio size={17} /> },
      { id: "tts", label: "Texto a voz", icon: <Speech size={17} /> },
    ],
  },
  {
    label: "Audio",
    items: [
      { id: "separation", label: "Separación de pistas", icon: <Waves size={17} /> },
      { id: "denoise", label: "Reducción de ruido", icon: <Sparkles size={17} /> },
    ],
  },
  {
    label: "Recursos",
    items: [
      { id: "recordings", label: "Grabaciones", icon: <Mic size={17} /> },
      { id: "history", label: "Historial", icon: <History size={17} /> },
    ],
  },
  {
    label: "Sistema",
    items: [
      { id: "settings", label: "Configuración", icon: <Settings size={17} /> },
    ],
  },
];

function Toasts({ toasts, dismiss }: { toasts: Toast[]; dismiss: (id: number) => void }) {
  if (toasts.length === 0) return null;
  return (
    <div className="toast-host">
      {toasts.map((t) => (
        <div key={t.id} className={`toast ${t.type}`}>
          <span className="toast-icon"><ToastIcon type={t.type} /></span>
          <div className="grow min-w-0">
            <div className="toast-title">{t.title}</div>
            {t.message && <div className="toast-msg">{t.message}</div>}
          </div>
          <button className="toast-close" onClick={() => dismiss(t.id)} aria-label="Cerrar notificación"><X size={15} /></button>
        </div>
      ))}
    </div>
  );
}

function BootScreen({ error, onRetry }: { error?: string | null; onRetry?: () => void }) {
  return (
    <div className="boot-screen">
      <div className="boot-logo">
        <Volume2 size={30} />
      </div>
      <div className="boot-title">Par2 <span>RVC</span></div>
      <div className="boot-sub">Estudio de voces con IA · RVC · TTS · Audio</div>
      {error ? (
        <div className="boot-error">
          <div className="row gap-8" style={{ justifyContent: "center", color: "#fda4af", fontWeight: 700 }}><XCircle size={18} /> No se pudo iniciar la aplicación</div>
          <div className="mono break mt-8">{error}</div>
          <div className="small faint mt-12">Comprueba que la aplicación se ejecuta como ejecutable de escritorio (no en un navegador) y que la carpeta de almacenamiento es accesible. Puedes ver más detalles en <span className="mono">%LOCALAPPDATA%\Par2RVC\data\logs</span>.</div>
          {onRetry && <button className="btn btn-primary mt-16" onClick={onRetry}><RefreshCw size={15} /> Reintentar</button>}
        </div>
      ) : (
        <div className="row gap-8 mt-16 small muted" style={{ justifyContent: "center" }}><Loader2 size={16} className="spin" /> Cargando configuración, biblioteca y motor de IA…</div>
      )}
    </div>
  );
}

function Shell() {
  const { page, navigate, settings, system, engineProbe, characters, booting, bootError, refreshProbe, openAdmin } = useApp();
  const versionClicks = useRef<{ count: number; last: number }>({ count: 0, last: 0 });
  if (booting) return <BootScreen />;
  if (bootError) return <BootScreen error={bootError} onRetry={() => window.location.reload()} />;

  const onVersionClick = () => {
    const now = Date.now();
    const state = versionClicks.current;
    if (now - state.last > 1500) state.count = 0;
    state.count += 1;
    state.last = now;
    // Acceso discreto al panel de administración: triple clic en la versión.
    if (state.count >= 3) {
      state.count = 0;
      openAdmin();
    }
  };

  const summary = probeSummary(engineProbe);
  const counts = system?.counts;
  const cpuPct = system?.cpuUsage ?? 0;
  const ramPct = system && system.ramTotalMb > 0 ? (system.ramUsedMb / system.ramTotalMb) * 100 : 0;
  const gpuLabel = system?.gpus?.length ? system.gpus[0].name : engineProbe?.directml_available ? engineProbe.directml_device_name || "GPU DirectML" : "Sin GPU";

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark"><Volume2 size={21} /></div>
          <div>
            <div className="brand-name">Par2 <span>RVC</span></div>
            <div className="brand-sub">Voice Studio · IA</div>
          </div>
        </div>
        {NAV_GROUPS.map((group) => (
          <div className="nav-section" key={group.label}>
            <div className="nav-label">{group.label}</div>
            {group.items.map((item) => {
              const active = page === item.id;
              let badge: string | null = null;
              if (item.id === "library" && characters.length > 0) badge = String(characters.length);
              if (item.id === "recordings" && (counts?.recordings ?? 0) > 0) badge = String(counts?.recordings);
              return (
                <button key={item.id} className={cn("nav-item", active && "active")} onClick={() => navigate(item.id)} title={item.label}>
                  <span className="nav-icon">{item.icon}</span>
                  <span>{item.label}</span>
                  {badge && <span className="nav-badge">{badge}</span>}
                </button>
              );
            })}
          </div>
        ))}
        <div className="sidebar-footer">
          <button className="engine-mini" onClick={() => navigate("settings")} style={{ width: "100%", textAlign: "left", cursor: "pointer" }} title="Ver estado del motor en Configuración">
            <span className={cn("dot", summary.tone === "ok" && "ok", summary.tone === "err" && "err")} />
            <span className="min-w-0">
              <span className="engine-mini-title" style={{ display: "block" }}>{summary.label}</span>
              <span className="engine-mini-sub" style={{ display: "block" }}>{summary.sub}</span>
            </span>
          </button>
          <div className="version-line" onClick={onVersionClick} style={{ cursor: "default", userSelect: "none" }}>
            <span>v{system?.appVersion ?? "1.0.0-beta.2"}</span>
            <span>Windows x64 · local</span>
          </div>
          <div className="version-credit">Desarrollado por: andrespar2</div>
        </div>
      </aside>

      <main className="main">
        <header className="topbar">
          <div className="topbar-title">
            <span className="eyebrow" style={{ margin: 0 }}>Par2 RVC</span>
            <span className="muted">/</span>
            <span>{PAGE_TITLES[page]}</span>
          </div>
          <div className="topbar-chips">
            <span className="chip" title={`Uso de CPU: ${cpuPct.toFixed(0)}%`}><Cpu size={13} className="icon" /> CPU <b>{cpuPct.toFixed(0)}%</b></span>
            <span className="chip" title={`RAM: ${formatBytes(system ? system.ramUsedMb * 1048576 : 0)} de ${formatBytes(system ? system.ramTotalMb * 1048576 : 0)}`}><MemoryStick size={13} className="icon" /> RAM <b>{ramPct.toFixed(0)}%</b></span>
            <span className="chip gpu-chip" title={gpuLabel}><span style={{ width: 6, height: 6, borderRadius: "50%", background: (engineProbe?.cuda_available || engineProbe?.directml_available) ? "#34d399" : "#8b97ae", display: "inline-block" }} /> <b>{gpuLabel}</b></span>
            {summary.tone === "err" && (
              <button className="btn btn-sm btn-danger" onClick={() => void refreshProbe()} title="Reanalizar el motor de IA"><AlertTriangle size={13} /> Motor con problemas</button>
            )}
          </div>
        </header>
        <div className="content">
          {page === "home" && <HomePage />}
          {page === "training" && <TrainingPage />}
          {page === "library" && <LibraryPage />}
          {page === "realtime" && <RealtimePage />}
          {page === "convert" && <ConvertPage />}
          {(page === "separation" || page === "denoise") && (
            <Suspense fallback={<div className="card card-pad"><Loader2 size={18} className="spin" /> Cargando herramientas de audio…</div>}>
              {page === "separation" && <SeparationPage />}
              {page === "denoise" && <DenoisePage />}
            </Suspense>
          )}
          {page === "tts" && <TtsPage />}
          {page === "recordings" && <RecordingsPage />}
          {page === "history" && <HistoryPage />}
          {page === "settings" && <SettingsPage />}
        </div>
      </main>
      {settings?.engineMode === "cpu" && (
        <span className="hidden" aria-hidden="true"><Info size={12} /><CheckCircle2 size={12} /></span>
      )}
    </div>
  );
}

function AppContent() {
  const { booting, bootError, activation, toasts, dismissToast, adminOpen, openAdmin } = useApp();

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.altKey && e.shiftKey && (e.code === "KeyA" || e.key.toLowerCase() === "a")) {
        e.preventDefault();
        openAdmin();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openAdmin]);

  if (booting) return <BootScreen />;
  if (bootError) return <BootScreen error={bootError} onRetry={() => window.location.reload()} />;

  const usable = activation?.usable === true;
  return (
    <>
      {usable ? <Shell /> : <ActivationGate />}
      {adminOpen && <AdminPanel />}
      <Toasts toasts={toasts} dismiss={dismissToast} />
    </>
  );
}

export default function App() {
  return (
    <AppProvider>
      <AppContent />
    </AppProvider>
  );
}
