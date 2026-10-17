import type { Metadata } from "next";
import { DashboardPage } from "./dashboard-page";

export const metadata: Metadata = { title: "Overview" };

export default function Page() {
  return <DashboardPage />;
}
