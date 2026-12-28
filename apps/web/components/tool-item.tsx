"use client";

import { Button, CopyValue, Item } from "designos";
import { useId, useState } from "react";
import { SchemaTable } from "@/components/schema-table";

/** One tool: its name for clients, what it does, and its parameters on demand. */
export function ToolItem({ title, description, gatewayName, schema, defaultOpen = false }: {
  title: string;
  description?: string | null;
  gatewayName: string;
  schema?: object;
  defaultOpen?: boolean;
}) {
  const [open, setOpen] = useState(defaultOpen);
  const id = useId();

  return (
    <Item
      title={title}
      description={<span className={open ? "whitespace-pre-line" : "line-clamp-2"}>{description || "No description."}</span>}
      end={
        <span className="flex min-w-0 items-center gap-2">
          <CopyValue value={gatewayName} label="Copy tool name" />
          <Button size="sm" variant="ghost" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>
            {open ? "Hide details" : "Details"}
          </Button>
        </span>
      }
    >
      <div id={id} hidden={!open} className="w-full">
        {open ? <SchemaTable schema={schema} /> : null}
      </div>
    </Item>
  );
}
