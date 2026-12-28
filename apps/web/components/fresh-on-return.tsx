"use client";

import { Fragment, useEffect, useState, type ReactNode } from "react";

/**
 * Starts its children from scratch each time the user comes back to the page.
 *
 * With `cacheComponents`, Next.js keeps a page the user leaves, hidden and with
 * its state. For a form that holds a token, that would show it again later. A
 * page that gets hidden runs its effect cleanups, so the new key is set there.
 */
export function FreshOnReturn({ children }: { children: ReactNode }) {
  const [visit, setVisit] = useState(0);
  useEffect(() => () => setVisit((n) => n + 1), []);
  return <Fragment key={visit}>{children}</Fragment>;
}
