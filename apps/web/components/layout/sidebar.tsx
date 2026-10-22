"use client";

import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import { useState } from "react";
import {
  ChevronDown,
  Cable,
  Compass,
  Gauge,
  Network,
  Plus,
  ScrollText,
  Settings,
} from "lucide-react";
import { GateMark, Wordmark } from "@/components/layout/wordmark";
import { freshNewConnectionHref } from "@/lib/navigation";
import { cn } from "@/lib/utils";

type NavItem = {
  label: string;
  href: string;
  icon: React.ComponentType<{ className?: string }>;
  /** Sub-pages rendered under this item when expanded. */
  items?: { label: string; href: string; icon?: React.ComponentType<{ className?: string }> }[];
  defaultOpen?: boolean;
};

const nav: NavItem[] = [
  { label: "Overview", href: "/dashboard", icon: Gauge },
  {
    label: "Connections",
    href: "/connections",
    icon: Network,
    defaultOpen: true,
    items: [{ label: "Add connection", href: "/connections/new", icon: Plus }],
  },
  { label: "Gateway", href: "/gateway", icon: Cable },
  { label: "Explorer", href: "/explorer", icon: Compass },
  { label: "Activity", href: "/activity", icon: ScrollText },
  { label: "Settings", href: "/settings", icon: Settings },
];

function isActive(pathname: string, href: string) {
  return pathname === href || pathname.startsWith(`${href}/`);
}

export function Sidebar() {
  const pathname = usePathname();
  const router = useRouter();
  const [open, setOpen] = useState<Record<string, boolean>>(() =>
    Object.fromEntries(nav.map((item) => [item.label, item.defaultOpen ?? false])),
  );

  // Re-entering the wizard restarts it from scratch (see WizardMount).
  const followLink = (href: string) => (event: React.MouseEvent) => {
    const fresh = freshNewConnectionHref(pathname);
    if (href === "/connections/new" && fresh) {
      event.preventDefault();
      router.push(fresh);
    }
  };

  return (
    <aside className="sticky top-0 flex h-dvh w-14 shrink-0 flex-col border-r border-line bg-surface lg:w-60">
      <div className="flex h-14 items-center justify-center border-b border-line px-2 lg:justify-start lg:px-4">
        <Link
          href="/dashboard"
          className="rounded focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
          aria-label="GateOS home"
        >
          <GateMark className="size-5 text-fg lg:hidden" />
          <Wordmark size="sm" className="hidden lg:inline-flex" />
        </Link>
      </div>

      <nav
        aria-label="Primary"
        className="flex flex-1 flex-col gap-0.5 overflow-y-auto overflow-x-hidden p-2"
      >
        {nav.map((item) => {
          const active = isActive(pathname, item.href);
          const expanded = open[item.label];
          return (
            <div key={item.label}>
              <div className="flex items-center">
                <Link
                  href={item.href}
                  aria-current={active ? "page" : undefined}
                  title={item.label}
                  className={cn(
                    "group flex h-9 min-w-0 flex-1 items-center gap-2.5 rounded-md px-2 text-[13px] font-medium transition-colors",
                    "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent",
                    active
                      ? "text-accent"
                      : "text-muted hover:bg-raised/70 hover:text-fg",
                    "lg:px-2.5",
                  )}
                >
                  <item.icon
                    className={cn(
                      "size-4 shrink-0",
                      active ? "text-accent" : "text-subtle group-hover:text-fg",
                    )}
                  />
                  <span className="truncate">{item.label}</span>
                </Link>
                {item.items ? (
                  <button
                    type="button"
                    aria-expanded={expanded}
                    aria-label={`${expanded ? "Collapse" : "Expand"} ${item.label}`}
                    onClick={() =>
                      setOpen((prev) => ({ ...prev, [item.label]: !prev[item.label] }))
                    }
                    className="hidden size-6 items-center justify-center rounded text-subtle hover:bg-raised hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent lg:flex"
                  >
                    <ChevronDown
                      className={cn(
                        "size-3.5 transition-transform",
                        !expanded && "-rotate-90",
                      )}
                    />
                  </button>
                ) : null}
              </div>

              {item.items && expanded ? (
                <div className="mt-0.5 mb-1 ml-[26px] hidden flex-col gap-0.5 border-l border-line pl-2 lg:flex">
                  {item.items.map((sub) => (
                    <Link
                      key={sub.href}
                      href={sub.href}
                      onClick={followLink(sub.href)}
                      aria-current={pathname === sub.href ? "page" : undefined}
                      className={cn(
                        "flex h-7 items-center gap-1.5 rounded-md px-2 text-[13px] transition-colors",
                        "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent",
                        pathname === sub.href
                          ? "text-accent"
                          : "text-subtle hover:bg-raised/70 hover:text-fg",
                      )}
                    >
                      {sub.icon ? <sub.icon className="size-3.5" /> : null}
                      {sub.label}
                    </Link>
                  ))}
                </div>
              ) : null}
            </div>
          );
        })}
      </nav>

      <div className="hidden border-t border-line px-4 py-3 lg:block">
        <p className="text-[11px] leading-4 text-subtle">
          Multi-user MCP gateway
        </p>
      </div>
    </aside>
  );
}
