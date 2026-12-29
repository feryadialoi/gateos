"use client";

import { Badge, Pill, Tooltip, TopbarEnd } from "designos";
import { Compass, KeyRound, Network } from "lucide-react";
import Link from "next/link";
import { Search } from "@/components/layout/search";
import { UserMenu } from "@/components/layout/user-menu";
import { mockMode } from "@/lib/api/client";
import { useConnections, useGatewayCredentials, useStandalone, useTools } from "@/lib/queries";

export function Topbar() {
  const connections = useConnections().data;
  const tools = useTools().data;
  const credentials = useGatewayCredentials().data;
  const standalone = useStandalone();

  return (
    <>
      <div className="hidden gap-2 md:flex">
        {connections ? (
          <Pill asChild>
            <Link href="/connections">
              <Network aria-hidden />
              Connections on
              <strong>
                {connections.filter((c) => c.enabled).length}/{connections.length}
              </strong>
            </Link>
          </Pill>
        ) : null}
        {tools ? (
          <Pill asChild>
            <Link href="/explorer">
              <Compass aria-hidden />
              Tools
              <strong>{tools.length}</strong>
            </Link>
          </Pill>
        ) : null}
        {credentials && !standalone ? (
          <Pill asChild>
            <Link href="/gateway">
              <KeyRound aria-hidden />
              Active keys
              <strong>{credentials.filter((c) => !c.revoked).length}</strong>
            </Link>
          </Pill>
        ) : null}
      </div>
      {mockMode ? (
        <Tooltip side="bottom" text="Sample data (NEXT_PUBLIC_USE_MOCKS=true). Requests never leave the browser.">
          <Badge tone="warn" tabIndex={0}>Demo data</Badge>
        </Tooltip>
      ) : null}
      <TopbarEnd>
        <Search />
        <UserMenu />
      </TopbarEnd>
    </>
  );
}
