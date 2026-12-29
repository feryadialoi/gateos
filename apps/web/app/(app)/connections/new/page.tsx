import type { Metadata } from "next";
import { FreshOnReturn } from "@/components/fresh-on-return";
import { NewConnectionWizard } from "./new-connection-wizard";


export const metadata: Metadata = { title: "Add connection" };

export default function Page() {
  return (
    <FreshOnReturn>
      <NewConnectionWizard />
    </FreshOnReturn>
  );
}
