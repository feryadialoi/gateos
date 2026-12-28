"use client";

import { Chip } from "designos";
import { needsProviderSignIn } from "@/components/connection-status";
import type { Connection } from "@/lib/api/types";
import { useTools } from "@/lib/queries";

/** How many tools a connection serves. Nothing while it is disabled or not signed in: the tool list leaves it out. */
export function ToolCount({ connection }: { connection: Connection }) {
  const tools = useTools().data;
  if (!tools || !connection.enabled || needsProviderSignIn(connection)) return null;
  const count = tools.filter((tool) => tool.connection_id === connection.id).length;
  return (
    <Chip>
      {count} {count === 1 ? "tool" : "tools"}
    </Chip>
  );
}
