"use client";

import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import { Route, ArrowUpRight } from "lucide-react";
import { mockMode } from "@/lib/api/client";
import { freshNewConnectionHref } from "@/lib/navigation";
import { Badge } from "@/components/ui/badge";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { UserMenu } from "@/components/layout/user-menu";

const titles: [string, string][] = [
  ["/dashboard", "Overview"],
  ["/connections/new", "Add connection"],
  ["/connections", "Connections"],
  ["/gateway", "Gateway"],
  ["/explorer", "Explorer"],
  ["/activity", "Activity"],
  ["/settings", "Settings"],
];

function titleFor(pathname: string) {
  const match = titles.find(([prefix]) => pathname === prefix);
  if (match) return match[1];
  if (pathname.startsWith("/connections/")) return "Connection";
  return "GateOS";
}

export function Header() {
  const pathname = usePathname();
  const router = useRouter();
  const followLink = (event: React.MouseEvent) => {
    const fresh = freshNewConnectionHref(pathname);
    if (fresh) {
      event.preventDefault();
      router.push(fresh);
    }
  };

  return (
    <header className="sticky top-0 z-30 flex h-14 shrink-0 items-center gap-3 border-b border-line bg-surface/80 px-4 backdrop-blur lg:px-8">
      <h1 className="text-sm font-semibold tracking-tight">{titleFor(pathname)}</h1>

      {mockMode ? (
        <Tooltip>
          <TooltipTrigger asChild>
            <Badge variant="warning" className="cursor-default">
              Demo data
            </Badge>
          </TooltipTrigger>
          <TooltipContent>
            Mock mode is on (NEXT_PUBLIC_USE_MOCKS=true). Requests never leave the browser.
          </TooltipContent>
        </Tooltip>
      ) : null}

      <div className="ml-auto flex items-center gap-3">
        <Link
          href="/connections/new"
          onClick={followLink}
          className="hidden h-8 items-center gap-1.5 rounded-md bg-accent px-2.5 text-[13px] font-medium text-accent-fg transition hover:bg-accent/85 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent sm:inline-flex"
        >
          <Route className="size-3.5" aria-hidden />
          Connect MCP server
        </Link>
        <a
          href="/docs/mol"
          className="hidden items-center gap-1 rounded-md px-2 py-1 text-[13px] text-muted transition hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent md:inline-flex"
        >
          Docs
          <ArrowUpRight className="size-3.5" aria-hidden />
        </a>
        <UserMenu />
      </div>
    </header>
  );
}
