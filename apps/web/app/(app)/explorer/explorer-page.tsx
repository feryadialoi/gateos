"use client";

import { Button, EmptyState, ErrorAlert, List, PageHeader, Panel, SearchInput, Skeleton } from "designos";
import { Compass } from "lucide-react";
import Link from "next/link";
import { useSearchParams } from "next/navigation";
import { useMemo, useState } from "react";
import { ToolItem } from "@/components/tool-item";
import type { NamespacedTool } from "@/lib/api/types";
import { errorMessage } from "@/lib/format";
import { useTools } from "@/lib/queries";

/** `?q=` comes from the search in the top bar; a new value starts a new search here. */
export function ExplorerPage() {
  const q = useSearchParams().get("q") ?? "";
  return <Explorer key={q} initialQuery={q} />;
}

function Explorer({ initialQuery }: { initialQuery: string }) {
  const tools = useTools();
  const [query, setQuery] = useState(initialQuery);

  const { groups, total } = useMemo(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    const byConnection = new Map<string, NamespacedTool[]>();
    let matches = 0;
    for (const tool of tools.data ?? []) {
      const text = `${tool.gateway_tool_name} ${tool.title ?? ""} ${tool.description}`.toLowerCase();
      if (!words.every((word) => text.includes(word))) continue;
      matches += 1;
      const group = byConnection.get(tool.connection_id);
      if (group) group.push(tool);
      else byConnection.set(tool.connection_id, [tool]);
    }
    return { groups: [...byConnection], total: matches };
  }, [tools.data, query]);

  const all = tools.data?.length ?? 0;

  return (
    <>
      <PageHeader
        title="Explorer"
        description="Every tool of your enabled connections, with the exact name an MCP client sees."
      />

      {tools.isPending ? (
        <div className="grid gap-3.5" aria-busy>
          <Skeleton className="h-10 max-w-md" />
          <Skeleton className="h-72" />
        </div>
      ) : tools.isLoadingError ? (
        <ErrorAlert
          title="Could not load tools"
          message={errorMessage(tools.error)}
          onRetry={() => void tools.refetch()}
          retrying={tools.isRefetching}
        />
      ) : all === 0 ? (
        <Panel>
          <EmptyState
            icon={Compass}
            title="No tools yet"
            description="Tools appear when a connection is enabled and GateOS has read its tool list."
            action={
              <Button asChild variant="primary">
                <Link href="/connections">Go to connections</Link>
              </Button>
            }
          />
        </Panel>
      ) : (
        <>
          <div className="mb-3.5 flex flex-wrap items-center gap-3">
            <SearchInput
              className="w-full max-w-md"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Search by name or description"
              aria-label="Search tools"
            />
            <p className="text-[13px] text-subtle" role="status">
              {total === all ? all : `${total} of ${all}`} {all === 1 ? "tool" : "tools"}
            </p>
          </div>
          {groups.length === 0 ? (
            <Panel>
              <EmptyState
                icon={Compass}
                title="No tool matches"
                description={`Nothing matches “${query}”. Try fewer or shorter words.`}
                action={<Button onClick={() => setQuery("")}>Clear search</Button>}
              />
            </Panel>
          ) : (
            <div className="grid gap-3.5">
              {groups.map(([connectionId, group]) => (
                <Panel
                  key={connectionId}
                  title={group[0].connection_name ?? group[0].connection_slug}
                  description={`${group.length} ${group.length === 1 ? "tool" : "tools"}`}
                  actions={
                    <Button asChild size="sm">
                      <Link href={`/connections/${connectionId}`}>Open connection</Link>
                    </Button>
                  }
                >
                  <List>
                    {group.map((tool) => (
                      <ToolItem
                        key={tool.gateway_tool_name}
                        title={tool.title ?? tool.tool_name}
                        description={tool.description}
                        gatewayName={tool.gateway_tool_name}
                        schema={tool.input_schema}
                        defaultOpen={tool.gateway_tool_name === initialQuery}
                      />
                    ))}
                  </List>
                </Panel>
              ))}
            </div>
          )}
        </>
      )}
    </>
  );
}
