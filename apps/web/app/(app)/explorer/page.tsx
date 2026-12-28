import type { Metadata } from "next";
import { Suspense } from "react";
import { ExplorerPage } from "./explorer-page";

export const metadata: Metadata = { title: "Explorer" };

export default function Page() {
  return (
    <Suspense fallback={null}>
      <ExplorerPage />
    </Suspense>
  );
}
