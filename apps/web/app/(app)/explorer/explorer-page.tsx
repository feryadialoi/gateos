"use client";

import { useMemo, useState } from "react";
import {
  ChevronDown,
  Compass,
  Search,
  Wrench,
} from "lucide-react";
import { truncate } from "@/lib/format";
import { useTools } from "@/lib/queries";
import { Card } from "@/components/ui/card";
import { CopyValue } from "@/components/ui/copy-button";
import { EmptyState } from "@/components/ui/empty-state";
import { InlineAlert } from "@/components/ui/inline-alert";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";

export function ExplorerPage() {
  const tools = useTools();
  const [query, setQuery] = useState("");

  const filtered = useMemo(() => {
    const all = tools.data ?? [];
    const q = query.trim().toLowerCase();
    if (!q) return all;
    return all.filter(
      (tool) =>
        tool.tool_name.toLowerCase().includes(q) ||
        (tool.title?.toLowerCase().includes(q) ?? false) ||
        tool.description.toLowerCase().includes(q) ||
        tool.gateway_tool_name.toLowerCase().includes(q),
    );
  }, [tools.data, query]);

  const grouped = useMemo(() => {
    const map = new Map<string, typeof filtered>();
    for (const tool of filtered) {
      const list = map.get(tool.connection_id) ?? [];
      list.push(tool);
      map.set(tool.connection_id, list);
    }
    return map;
  }, [filtered]);

  if (tools.isError) {
    return (
      <InlineAlert
        message={tools.error.message}
        onRetry={() => void tools.refetch()}
        retrying={tools.isRefetching}
      />
    );
  }

  return (
    <div className="space-y-4">
      <p className="text-[13px] text-muted">
        Every tool across your enabled connections, with the exact name an MCP
        client sees through the gateway.
      </p>

      <div className="relative max-w-md">
        <Search
          className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-subtle"
          aria-hidden
        />
        <Input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="Search tools by name or description…"
          aria-label="Search tools"
          className="pl-9"
        />
      </div>

      {tools.isPending ? (
        <div className="space-y-3" aria-busy>
          {Array.from({ length: 3 }).map((_, i) => (
            <Skeleton key={i} className="h-14 w-full rounded-lg" />
          ))}
        </div>
      ) : (tools.data ?? []).length === 0 ? (
        <EmptyState
          icon={Compass}
          title="No tools available"
          description="Tools appear once you connect an MCP server and the gateway imports its capabilities. Disabled connections contribute nothing."
          hint="Add a connection first — the wizard does discovery automatically."
        />
      ) : filtered.length === 0 ? (
        <Card className="px-6 py-10 text-center text-[13px] text-muted">
          No tools match “{query}”. Try a shorter query.
        </Card>
      ) : (
        <div className="space-y-4">
          {[...grouped.entries()].map(([connectionId, toolsInGroup]) => (
            <ToolGroup key={connectionId} tools={toolsInGroup} defaultOpen />
          ))}
        </div>
      )}
    </div>
  );
}

type Tool = {
  gateway_tool_name: string;
  connection_id: string;
  connection_slug: string;
  connection_name?: string;
  tool_name: string;
  title?: string | null;
  description: string;
  input_schema?: object;
};

function ToolGroup({
  tools,
  defaultOpen,
}: {
  tools: Tool[];
  defaultOpen?: boolean;
}) {
  const [open, setOpen] = useState(defaultOpen ?? true);
  const first = tools[0];

  return (
    <Card className="overflow-hidden">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        className="flex w-full items-center gap-3 px-4 py-3 text-left transition hover:bg-raised/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
      >
        <ChevronDown
          className={cn("size-4 shrink-0 text-subtle transition-transform", !open && "-rotate-90")}
          aria-hidden
        />
        <span className="text-sm font-medium">{first.connection_name}</span>
        <span className="tnum text-xs text-subtle">{tools.length} tools</span>
      </button>

      {open ? (
        <ul className="divide-y divide-line border-t border-line">
          {tools.map((tool) => (
            <ToolRow key={tool.gateway_tool_name} tool={tool} />
          ))}
        </ul>
      ) : null}
    </Card>
  );
}

function ToolRow({ tool }: { tool: Tool }) {
  const [open, setOpen] = useState(false);
  const hasSchema =
    tool.input_schema &&
    Object.keys(tool.input_schema as Record<string, unknown>).length > 0;

  return (
    <li className="px-4 py-3">
      <div className="flex flex-wrap items-start gap-x-4 gap-y-2">
        <div className="min-w-0 flex-1">
          <p className="flex items-center gap-2 text-[13px] font-medium">
            <Wrench className="size-3.5 shrink-0 text-subtle" aria-hidden />
            {tool.title ?? tool.tool_name}
            {open ? (
              <button
                type="button"
                onClick={() => setOpen(false)}
                className="text-xs text-subtle hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              >
                hide schema
              </button>
            ) : hasSchema ? (
              <button
                type="button"
                onClick={() => setOpen(true)}
                className="text-xs text-subtle hover:text-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              >
                view input schema
              </button>
            ) : null}
          </p>
          <p className="mt-0.5 text-xs leading-relaxed text-muted">
            {truncate(tool.description, 140)}
          </p>
        </div>
        <CopyValue
          value={tool.gateway_tool_name}
          label="Copy gateway tool name"
          display={tool.gateway_tool_name}
        />
      </div>

      {open && hasSchema ? (
        <div className="mt-2">
          <SchemaTree schema={tool.input_schema} />
        </div>
      ) : null}
    </li>
  );
}

/** Renders a JSON Schema as a readable tree of properties. */
export function SchemaTree({ schema }: { schema?: object }) {
  const record = (schema ?? {}) as {
    type?: string;
    required?: string[];
    properties?: Record<string, unknown>;
  };
  const properties = Object.entries(record.properties ?? {});

  return (
    <pre className="tnum overflow-x-auto rounded-md border border-line bg-raised p-3 font-mono text-xs leading-relaxed text-muted">
      {properties.length === 0 ? (
        <span className="text-subtle">
          (no parameters{record.type ? ` · type: ${record.type}` : ""})
        </span>
      ) : (
        properties.map(([name, prop]) => {
          const p = (prop ?? {}) as { type?: string; description?: string };
          const required = record.required?.includes(name) ?? false;
          return (
            <div key={name} className="grid grid-cols-[auto_auto_1fr] gap-x-3">
              <span className="text-fg">{name}</span>
              <span className="text-accent">{p.type ?? "any"}</span>
              <span className="truncate text-subtle">
                {required ? "required" : "optional"}
                {p.description ? ` — ${truncate(p.description, 80)}` : ""}
              </span>
            </div>
          );
        })
      )}
    </pre>
  );
}
