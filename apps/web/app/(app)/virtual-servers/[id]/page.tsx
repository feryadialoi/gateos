import type { Metadata } from "next";

import { VirtualServerDetail } from "./virtual-server-detail";

export const metadata: Metadata = { title: "Virtual server" };

export default function Page() {
  return <VirtualServerDetail />;
}
