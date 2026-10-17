import type { Metadata } from "next";
import { GatewayPage } from "./gateway-page";

export const metadata: Metadata = { title: "Gateway" };

export default function Page() {
  return <GatewayPage />;
}
