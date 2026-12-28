import type { Metadata } from "next";
import { FreshOnReturn } from "@/components/fresh-on-return";
import { NewConnectionWizard } from "./new-connection-wizard";

// Client-only wizard: no server data to cache, so instant-navigation
// validation sees nothing shell-like to verify. Opt out of the insight.
export const instant = false;

export const metadata: Metadata = { title: "Add connection" };

export default function Page() {
  return (
    <FreshOnReturn>
      <NewConnectionWizard />
    </FreshOnReturn>
  );
}
