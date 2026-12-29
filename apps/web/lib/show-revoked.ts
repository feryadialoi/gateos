import { useSyncExternalStore } from "react";

export type RevocableList = "credentials" | "apps";

const CHANGE_EVENT = "gateos:show-revoked";
const storageKey = (list: RevocableList) => `show-revoked:${list}`;

// Holds the choice for this page when storage is blocked.
const chosen = new Map<RevocableList, boolean>();

function subscribe(onChange: () => void) {
  window.addEventListener(CHANGE_EVENT, onChange);
  return () => window.removeEventListener(CHANGE_EVENT, onChange);
}

function read(list: RevocableList): boolean {
  const choice = chosen.get(list);
  if (choice !== undefined) return choice;
  try {
    return localStorage.getItem(storageKey(list)) === "1";
  } catch {
    return false;
  }
}

/** Whether a list shows its revoked entries. Hidden by default; this browser remembers the choice. */
export function useShowRevoked(list: RevocableList): [boolean, (show: boolean) => void] {
  const show = useSyncExternalStore(subscribe, () => read(list), () => false);
  function save(next: boolean) {
    chosen.set(list, next);
    try {
      localStorage.setItem(storageKey(list), next ? "1" : "0");
    } catch {
      // Storage blocked: the choice still applies to this page.
    }
    window.dispatchEvent(new Event(CHANGE_EVENT));
  }
  return [show, save];
}
