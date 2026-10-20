import type { Metadata } from "next";

import { NewVirtualServerWizard } from "./new-server-wizard";

export const metadata: Metadata = { title: "New virtual server" };

export default function Page() {
  return <NewVirtualServerWizard />;
}
