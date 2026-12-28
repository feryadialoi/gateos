import { useSyncExternalStore } from "react";

export type Theme = "dark" | "light";

const THEME_EVENT = "gateos:theme";
const STORAGE_KEY = "theme";

function subscribe(onChange: () => void) {
  window.addEventListener(THEME_EVENT, onChange);
  return () => window.removeEventListener(THEME_EVENT, onChange);
}

/**
 * The `dark` or `light` class on <html> is the source of truth. The inline script
 * in the root layout sets it before first paint: saved preference, otherwise
 * system. DesignOS needs `light` too: without a class it follows the system.
 */
function readTheme(): Theme {
  return document.documentElement.classList.contains("dark") ? "dark" : "light";
}

export function useTheme(): Theme {
  return useSyncExternalStore(subscribe, readTheme, () => "dark");
}

function applyTheme(theme: Theme) {
  document.documentElement.classList.toggle("dark", theme === "dark");
  document.documentElement.classList.toggle("light", theme === "light");
  window.dispatchEvent(new Event(THEME_EVENT));
}

function hasSavedTheme() {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    return saved === "dark" || saved === "light";
  } catch {
    return false;
  }
}

/** An explicit choice: saved, and takes priority over the system theme. */
export function saveTheme(theme: Theme) {
  try {
    localStorage.setItem(STORAGE_KEY, theme);
  } catch {
    // Storage blocked: the choice still applies to this page.
  }
  applyTheme(theme);
}

/** Tracks system theme changes while no explicit choice is saved. Returns cleanup. */
export function followSystemTheme() {
  const query = window.matchMedia("(prefers-color-scheme: dark)");
  const onChange = (event: MediaQueryListEvent) => {
    if (!hasSavedTheme()) applyTheme(event.matches ? "dark" : "light");
  };
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}
