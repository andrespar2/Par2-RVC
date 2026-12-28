import { useEffect, useState, type Dispatch, type SetStateAction } from "react";

/** Estado de React persistido en localStorage (borradores de formularios, etc.). */
export function usePersistentState<T>(key: string, initial: T | (() => T)): [T, Dispatch<SetStateAction<T>>] {
  const [value, setValue] = useState<T>(() => {
    try {
      const raw = window.localStorage.getItem(key);
      if (raw !== null) return JSON.parse(raw) as T;
    } catch {
      // ignorar almacenamiento corrupto o no disponible
    }
    return typeof initial === "function" ? (initial as () => T)() : initial;
  });
  useEffect(() => {
    try {
      window.localStorage.setItem(key, JSON.stringify(value));
    } catch {
      // sin espacio o almacenamiento deshabilitado
    }
  }, [key, value]);
  return [value, setValue];
}
