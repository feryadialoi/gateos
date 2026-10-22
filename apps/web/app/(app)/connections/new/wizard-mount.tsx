"use client";

import { useSearchParams } from "next/navigation";
import { NewConnectionWizard } from "./new-connection-wizard";

// Re-entering /connections/new must start a fresh wizard — but same-route
// navigation does not remount client state, so a finished or half-finished
// wizard would reappear "stuck". The nav entry points add a `fresh` epoch to
// the URL when the user is already here; the epoch keys the wizard.
export function WizardMount() {
  const fresh = useSearchParams().get("fresh");
  return <NewConnectionWizard key={fresh ?? ""} />;
}
