import type { Metadata } from "next";

import { VirtualServersPage } from "./virtual-servers-page";

export const metadata: Metadata = { title: "Virtual servers" };

export default function Page() {
  return <VirtualServersPage />;
}
