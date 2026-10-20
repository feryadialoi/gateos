"use client";

import { useMemo, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/input";
import { errorMessage, truncate } from "@/lib/format";
import type { EligibleCapability } from "@/lib/api/types";
import { useConnections } from "@/lib/queries";

export function selectionKey(connectionId: string, upstreamName: string) {
  return `${connectionId}:${upstreamName}`;
}

/**
 * Shared capability browser for the create wizard and the add-capability
 * dialog: same search, connection filter, checkbox multi-select, and schema
 * preview in both places, so the two flows behave identically.
 */
export function CapabilityPicker({
  items,
  isPending,
  error,
  excludeKeys = [],
  selectedKeys,
  onToggle,
  onSelectAll,
  onClear,
  emptyMessage = "No capabilities match. Add a connection first, or refresh it to discover its tools.",
}: {
  items: EligibleCapability[];
  isPending: boolean;
  error?: unknown;
  /** Keys of capabilities already on the server; hidden rather than re-selectable. */
  excludeKeys?: string[];
  selectedKeys: string[];
  onToggle: (item: EligibleCapability) => void;
  onSelectAll?: (items: EligibleCapability[]) => void;
  onClear?: () => void;
  emptyMessage?: string;
}) {
  const connections = useConnections();
  const [search, setSearch] = useState("");
  const [connectionFilter, setConnectionFilter] = useState("all");

  const visible = useMemo(() => {
    const excluded = new Set(excludeKeys);
    const needle = search.trim().toLowerCase();
    return items.filter((item) => {
      if (excluded.has(selectionKey(item.connection_id, item.upstream_name)))
        return false;
      if (connectionFilter !== "all" && item.connection_id !== connectionFilter)
        return false;
      if (!needle) return true;
      return (
        item.upstream_name.toLowerCase().includes(needle) ||
        (item.description ?? "").toLowerCase().includes(needle) ||
        item.connection_name.toLowerCase().includes(needle)
      );
    });
  }, [items, excludeKeys, connectionFilter, search]);

  const selected = new Set(selectedKeys);

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Input
          value={search}
          onChange={(event) => setSearch(event.target.value)}
          placeholder="Search tools"
          aria-label="Search tools"
          className="min-w-64 flex-1"
        />
        <Select
          value={connectionFilter}
          onChange={(event) => setConnectionFilter(event.target.value)}
          className="sm:w-56"
          aria-label="Filter by connection"
        >
          <option value="all">All connections</option>
          {(connections.data ?? []).map((connection) => (
            <option key={connection.id} value={connection.id}>
              {connection.display_name}
            </option>
          ))}
        </Select>
      </div>

      {isPending ? (
        <p className="py-6 text-center text-[13px] text-muted" aria-busy="true">
          Loading capabilities…
        </p>
      ) : error ? (
        <p role="alert" className="text-[13px] text-danger">
          {errorMessage(error)}
        </p>
      ) : visible.length === 0 ? (
        <div className="rounded-md border border-dashed border-line px-4 py-8 text-center text-[13px] text-muted">
          {emptyMessage}
        </div>
      ) : (
        <>
          {onSelectAll && onClear ? (
            <div className="flex flex-wrap gap-2 border-b border-line pb-2">
              <Button
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => onSelectAll(visible)}
              >
                Select all in view
              </Button>
              <Button type="button" variant="ghost" size="sm" onClick={onClear}>
                Clear selection
              </Button>
            </div>
          ) : null}
          <ul className="max-h-[26rem] space-y-1 overflow-y-auto pr-1">
            {visible.map((item) => {
              const key = selectionKey(item.connection_id, item.upstream_name);
              const isSelected = selected.has(key);
              return (
                <li key={key}>
                  <label className="flex cursor-pointer items-start gap-3 rounded-md border border-transparent px-2 py-2 hover:border-line hover:bg-raised/40">
                    <input
                      type="checkbox"
                      className="mt-1 size-4 accent-[var(--accent)]"
                      checked={isSelected}
                      onChange={() => onToggle(item)}
                    />
                    <span className="min-w-0 flex-1">
                      <span className="flex flex-wrap items-center gap-2">
                        <span className="font-mono text-[13px] text-fg">
                          {item.upstream_name}
                        </span>
                        <Badge variant="outline">{item.connection_name}</Badge>
                        <Badge variant="muted">tool</Badge>
                      </span>
                      {item.description ? (
                        <span className="mt-0.5 block text-xs text-muted">
                          {truncate(item.description, 140)}
                        </span>
                      ) : null}
                      <details className="mt-1 text-xs text-subtle">
                        <summary className="cursor-pointer select-none hover:text-fg">
                          Schema preview
                        </summary>
                        <pre className="mt-1 max-h-40 overflow-auto rounded border border-line bg-raised p-2 font-mono text-[11px] leading-relaxed">
                          {JSON.stringify(item.upstream_schema ?? {}, null, 2)}
                        </pre>
                      </details>
                    </span>
                  </label>
                </li>
              );
            })}
          </ul>
        </>
      )}
    </div>
  );
}
