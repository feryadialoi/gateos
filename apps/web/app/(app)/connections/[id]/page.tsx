import type { Metadata } from "next";
import { FreshOnReturn } from "@/components/fresh-on-return";
import { ConnectionDetail } from "./connection-detail";

export const metadata: Metadata = { title: "Connection" };

export default function Page() {
  return (
    <FreshOnReturn>
      <ConnectionDetail />
    </FreshOnReturn>
  );
}
