/** The URL MCP clients use to reach this gateway. */
export function mcpEndpoint(): string {
  const configured = process.env.NEXT_PUBLIC_MCP_BASE_URL;
  if (configured) return `${configured.replace(/\/+$/, "")}/mcp`;
  if (typeof window === "undefined") return "http://127.0.0.1:8180/mcp";
  const { protocol, hostname, port } = window.location;
  if (port === "4300") return `${protocol}//${hostname}:8180/mcp`;
  return `${protocol}//${hostname}${port ? `:${port}` : ""}/mcp`;
}
