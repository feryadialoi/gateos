import { Button, Code } from "designos";
import type { Metadata } from "next";
import Link from "next/link";
import { PublicHeader } from "@/components/layout/public-page";

export const metadata: Metadata = {
  title: "Manual of operation",
};

/** The manual inside the standalone app, which has no accounts and no tokens (ADR-0012). */
const standalone = process.env.GATEOS_WEB_EXPORT === "1";

const clientConfig = standalone
  ? `{
  "mcpServers": {
    "gateos": { "url": "http://127.0.0.1:8180/mcp" }
  }
}`
  : `{
  "mcpServers": {
    "gateos": {
      "url": "https://your-gateos-host/mcp",
      "headers": { "Authorization": "Bearer go_..." }
    }
  }
}`;

const inlineLink = "ds-link";

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="ds-panel space-y-3 sm:p-6!">
      <h2 className="text-lg font-semibold tracking-tight">{title}</h2>
      <div className="space-y-3 text-sm leading-relaxed text-muted">{children}</div>
    </section>
  );
}

export default function ManualOfOperationPage() {
  return (
    <div className="flex min-h-dvh flex-col">
      <PublicHeader width="max-w-3xl">
        <Button asChild size="sm" variant="primary">
          <Link href="/dashboard">Open GateOS</Link>
        </Button>
      </PublicHeader>

      <main className="mx-auto w-full max-w-3xl flex-1 space-y-3.5 px-4 py-10 lg:px-8">
        <div className="mb-8 space-y-2">
          <h1 className="text-3xl font-semibold tracking-tight">Manual of operation</h1>
          <p className="text-sm leading-relaxed text-muted">
            Connect your MCP servers to GateOS, then reach their tools from any MCP
            client through one endpoint.{" "}
            {standalone
              ? "Your connections and their secrets are saved on this computer only."
              : "Your connections and credentials belong to your account only."}
          </p>
        </div>

        <Section title="1. Add a connection">
          <p>
            {standalone ? "Open" : "Sign in with Google, then open"}{" "}
            <Link href="/connections/new" className={inlineLink}>
              Add connection
            </Link>
            . Pick a template (Notion, GitHub, Jev, or Custom), enter the server details,
            and choose an authentication type: none, bearer token, or OAuth.
          </p>
          <p>
            Check the imported tools in the{" "}
            <Link href="/explorer" className={inlineLink}>
              Explorer
            </Link>
            . Disabled connections contribute no tools.
          </p>
        </Section>

        <Section title="2. Connect your MCP client">
          <p>
            {standalone ? "Copy the configuration from the" : "Create a credential on the"}{" "}
            <Link href="/gateway" className={inlineLink}>
              Gateway
            </Link>{" "}
            {standalone
              ? "page. The URL is all a client on this computer needs."
              : "page. The token is shown once, so copy it right away. The same page shows your exact endpoint URL."}
          </p>
          <Code>{clientConfig}</Code>
          {standalone ? null : (
            <p>
              Clients that support OAuth can sign in through your account instead: point
              them at the endpoint without a token. They then appear under Connected apps on
              the Gateway page.
            </p>
          )}
        </Section>

        <Section title="3. Call tools">
          <p>
            Tools are namespaced per connection as{" "}
            <code className="font-mono text-xs text-fg">{"{connection-slug}__{tool}"}</code>
            , for example{" "}
            <code className="font-mono text-xs text-fg">github__create_issue</code>, so names
            from different servers never collide.
          </p>
          <p>
            Many connections can mean hundreds of tools in your agent&apos;s context. Switch
            Tool exposure to <strong>Tool search</strong> on the Gateway page and the client
            sees only two tools:{" "}
            <code className="font-mono text-xs text-fg">gateos__search_tools</code> finds
            tools by keyword and returns their input schemas, and{" "}
            <code className="font-mono text-xs text-fg">gateos__call_tool</code> calls one
            by name. Reconnect your client after changing the setting.
          </p>
          <p>
            <strong>Code mode</strong> goes one step further: the client sees{" "}
            <code className="font-mono text-xs text-fg">gateos__search_tools</code> and{" "}
            <code className="font-mono text-xs text-fg">gateos__run_code</code>. The agent
            writes one short JavaScript program, such as{" "}
            <code className="font-mono text-xs text-fg">
              {"const issues = await tools.github.list_issues({ state: \"open\" }); return issues.length;"}
            </code>
            , and only what the program returns comes back. Each tool call inside it is
            checked and audited like a direct call. A program runs for at most 30 seconds
            and 50 tool calls, with no network or file access of its own.
          </p>
        </Section>

        <Section title={standalone ? "4. Review what ran" : "4. Review and revoke access"}>
          <p>
            The{" "}
            <Link href="/activity" className={inlineLink}>
              Activity
            </Link>{" "}
            {standalone
              ? "page records tool calls, connection changes and capability refreshes."
              : "page records logins, connection changes, capability refreshes, and credential lifecycle events."}
          </p>
          {standalone ? null : (
            <p>
              Revoke a credential or connected app on the Gateway page to cut its access.
              Active MCP sessions using a revoked credential end immediately.
            </p>
          )}
        </Section>
      </main>
    </div>
  );
}
