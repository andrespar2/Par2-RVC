import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import * as api from "../api";
import type { ActivationStatus, AudioDevice, Character, EngineProbe, PageId, Settings, SystemStatus } from "../types";

export type ToastType = "success" | "error" | "warning" | "info";

export interface Toast {
  id: number;
  type: ToastType;
  title: string;
  message?: string;
}

interface AppContextValue {
  settings: Settings | null;
  system: SystemStatus | null;
  engineProbe: EngineProbe | null;
  characters: Character[];
  devices: AudioDevice[];
  page: PageId;
  navigate: (page: PageId) => void;
  bootError: string | null;
  booting: boolean;
  activation: ActivationStatus | null;
  refreshActivation: () => Promise<ActivationStatus | null>;
  adminOpen: boolean;
  openAdmin: () => void;
  closeAdmin: () => void;
  saveSettingsFull: (next: Settings) => Promise<Settings | null>;
  patchSettings: (patch: Partial<Settings>) => Promise<Settings | null>;
  reloadSettings: () => Promise<void>;
  refreshSystem: (silent?: boolean) => Promise<void>;
  refreshProbe: () => Promise<void>;
  reloadCharacters: () => Promise<void>;
  reloadDevices: () => Promise<void>;
  toasts: Toast[];
  toast: (type: ToastType, title: string, message?: string) => void;
  dismissToast: (id: number) => void;
}

const AppContext = createContext<AppContextValue | null>(null);

export function AppProvider({ children }: { children: React.ReactNode }) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [system, setSystem] = useState<SystemStatus | null>(null);
  const [characters, setCharacters] = useState<Character[]>([]);
  const [devices, setDevices] = useState<AudioDevice[]>([]);
  const [page, setPage] = useState<PageId>("home");
  const [bootError, setBootError] = useState<string | null>(null);
  const [booting, setBooting] = useState(true);
  const [activation, setActivation] = useState<ActivationStatus | null>(null);
  const [adminOpen, setAdminOpen] = useState(false);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const settingsRef = useRef<Settings | null>(null);
  const toastId = useRef(1);
  const systemBusy = useRef(false);
  const activationBusy = useRef(false);

  const openAdmin = useCallback(() => setAdminOpen(true), []);
  const closeAdmin = useCallback(() => setAdminOpen(false), []);

  const refreshActivation = useCallback(async (): Promise<ActivationStatus | null> => {
    if (activationBusy.current) return null;
    activationBusy.current = true;
    try {
      const st = await api.getActivationStatus();
      setActivation(st);
      return st;
    } catch {
      return null;
    } finally {
      activationBusy.current = false;
    }
  }, []);

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const toast = useCallback(
    (type: ToastType, title: string, message?: string) => {
      const id = toastId.current++;
      setToasts((prev) => [...prev.slice(-4), { id, type, title, message }]);
      window.setTimeout(() => dismissToast(id), type === "error" ? 10000 : 6500);
    },
    [dismissToast],
  );

  const reloadSettings = useCallback(async () => {
    try {
      const s = await api.getSettings();
      settingsRef.current = s;
      setSettings(s);
    } catch (e) {
      toast("error", "No se pudo cargar la configuración", api.errorMessage(e));
    }
  }, [toast]);

  const refreshSystem = useCallback(async (silent = false) => {
    if (systemBusy.current) return;
    systemBusy.current = true;
    try {
      const st = await api.getSystemStatus();
      setSystem(st);
    } catch (e) {
      if (!silent) toast("warning", "No se pudo consultar el estado del sistema", api.errorMessage(e));
    } finally {
      systemBusy.current = false;
    }
  }, [toast]);

  const refreshProbe = useCallback(async () => {
    try {
      await api.refreshEngineProbe();
      toast("info", "Diagnóstico del motor iniciado", "El análisis puede tardar unos segundos (la primera vez en DirectML puede tardar más).");
      window.setTimeout(() => void refreshSystem(true), 2500);
    } catch (e) {
      toast("error", "No se pudo iniciar el diagnóstico", api.errorMessage(e));
    }
  }, [refreshSystem, toast]);

  const reloadCharacters = useCallback(async () => {
    try {
      setCharacters(await api.listCharacters());
    } catch (e) {
      toast("error", "No se pudo cargar la biblioteca", api.errorMessage(e));
    }
  }, [toast]);

  const reloadDevices = useCallback(async () => {
    try {
      setDevices(await api.listAudioDevices());
    } catch (e) {
      toast("warning", "No se pudieron enumerar los dispositivos de audio", api.errorMessage(e));
    }
  }, [toast]);

  const saveSettingsFull = useCallback(async (next: Settings): Promise<Settings | null> => {
    try {
      const saved = await api.saveSettings(next);
      settingsRef.current = saved;
      setSettings(saved);
      return saved;
    } catch (e) {
      toast("error", "No se pudo guardar la configuración", api.errorMessage(e));
      return null;
    }
  }, [toast]);

  const patchSettings = useCallback(async (patch: Partial<Settings>): Promise<Settings | null> => {
    const base = settingsRef.current;
    if (!base) return null;
    const next: Settings = { ...base, ...patch };
    return saveSettingsFull(next);
  }, [saveSettingsFull]);

  const navigate = useCallback((next: PageId) => {
    setPage(next);
    const content = document.querySelector(".content");
    if (content) content.scrollTop = 0;
  }, []);

  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const [s, st, chars, devs, act] = await Promise.all([
          api.getSettings(),
          api.getSystemStatus().catch((e) => { throw e; }),
          api.listCharacters().catch(() => [] as Character[]),
          api.listAudioDevices().catch(() => [] as AudioDevice[]),
          api.getActivationStatus(),
        ]);
        if (!alive) return;
        settingsRef.current = s;
        setSettings(s);
        setSystem(st);
        setCharacters(chars);
        setDevices(devs);
        setActivation(act);
      } catch (e) {
        if (!alive) return;
        setBootError(api.errorMessage(e));
      } finally {
        if (alive) setBooting(false);
      }
    })();
    const timer = window.setInterval(() => void refreshSystem(true), 5000);
    const activationTimer = window.setInterval(() => {
      if (document.visibilityState === "visible") void refreshActivation();
    }, 8000);
    let unlistenProbe: (() => void) | null = null;
    let unlistenTraining: (() => void) | null = null;
    void api.listenEvent<unknown>("engine://probe", () => {
      void refreshSystem(true);
    }).then((fn) => { unlistenProbe = fn; }).catch(() => undefined);
    void api.listenEvent<{ status?: string }>("training://completed", (payload) => {
      void reloadCharacters();
      void refreshSystem(true);
      if (payload?.status === "completed") {
        toast("success", "Entrenamiento completado", "El nuevo modelo ya está disponible en la biblioteca.");
      }
    }).then((fn) => { unlistenTraining = fn; }).catch(() => undefined);
    return () => {
      alive = false;
      window.clearInterval(timer);
      window.clearInterval(activationTimer);
      if (unlistenProbe) unlistenProbe();
      if (unlistenTraining) unlistenTraining();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const engineProbe = (system?.engine?.probe as EngineProbe | undefined) ?? null;

  const value = useMemo<AppContextValue>(() => ({
    settings,
    system,
    engineProbe,
    characters,
    devices,
    page,
    navigate,
    bootError,
    booting,
    activation,
    refreshActivation,
    adminOpen,
    openAdmin,
    closeAdmin,
    saveSettingsFull,
    patchSettings,
    reloadSettings,
    refreshSystem,
    refreshProbe,
    reloadCharacters,
    reloadDevices,
    toasts,
    toast,
    dismissToast,
  }), [settings, system, engineProbe, characters, devices, page, navigate, bootError, booting, activation, refreshActivation, adminOpen, openAdmin, closeAdmin, saveSettingsFull, patchSettings, reloadSettings, refreshSystem, refreshProbe, reloadCharacters, reloadDevices, toasts, toast, dismissToast]);

  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}

export function useApp(): AppContextValue {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error("useApp debe usarse dentro de AppProvider");
  return ctx;
}
