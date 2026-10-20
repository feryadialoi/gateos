import type { Metadata } from "next";
import { NewConnectionWizard } from "./new-connection-wizard";

export const metadata: Metadata = { title: "Add connection" };

export default function Page() {
  return <NewConnectionWizard />;
}
