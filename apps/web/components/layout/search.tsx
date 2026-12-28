"use client";

import { Finder, SearchIcon, type FinderItem } from "designos";
import { useRouter } from "next/navigation";
import { useEffect, useMemo, useState } from "react";
import { useConnections, useTools } from "@/lib/queries";

/** Search over connections and tools, opened from the top bar or with ⌘K / Ctrl K. */
export function Search() {
  const router = useRouter();
  const [open, setOpen] = useState(false);
  const connections = useConnections();
  const tools = useTools();

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() !== "k" || !(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return;
      event.preventDefault();
      setOpen((value) => !value);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const items = useMemo<FinderItem[]>(
    () => [
      ...(connections.data ?? []).map((conn) => ({
        id: `/connections/${conn.id}`,
        label: conn.display_name,
        detail: conn.server_url,
        group: "Connections",
      })),
      ...(tools.data ?? []).map((tool) => ({
        id: `/explorer?q=${encodeURIComponent(tool.gateway_tool_name)}`,
        label: tool.title ?? tool.tool_name,
        detail: tool.gateway_tool_name,
        group: "Tools",
      })),
    ],
    [connections.data, tools.data],
  );

  const parts = [
    { name: "connections", query: connections },
    { name: "tools", query: tools },
  ];
  const names = (state: "isPending" | "isLoadingError") =>
    parts.filter((part) => part.query[state]).map((part) => part.name).join(" and ");
  const loading = names("isPending");
  const failed = names("isLoadingError");
  const status = [loading && `Loading ${loading}…`, failed && `Could not load ${failed}. Reload the page to try again.`]
    .filter(Boolean)
    .join(" ");

  return (
    <>
      <button type="button" className="ds-pill" aria-keyshortcuts="Meta+K Control+K" onClick={() => setOpen(true)}>
        <SearchIcon />
        <span className="sm:pr-10">Search</span>
        <kbd className="ds-kbd hidden sm:inline">⌘K</kbd>
      </button>
      <Finder
        open={open}
        onOpenChange={setOpen}
        items={items}
        status={status || undefined}
        placeholder="Search connections and tools"
        onSelect={(item) => {
          setOpen(false);
          router.push(item.id);
        }}
      />
    </>
  );
}
