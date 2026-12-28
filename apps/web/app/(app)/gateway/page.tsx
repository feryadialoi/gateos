import type { Metadata } from "next";
import { Suspense } from "react";
import { FreshOnReturn } from "@/components/fresh-on-return";
import { GatewayPage } from "./gateway-page";

export const metadata: Metadata = { title: "Gateway" };

export default function Page() {
  return (
    <Suspense fallback={null}>
      <FreshOnReturn>
        <GatewayPage />
      </FreshOnReturn>
    </Suspense>
  );
}
