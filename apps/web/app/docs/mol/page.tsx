import type { Metadata } from "next";
import Link from "next/link";
import { Wordmark } from "@/components/layout/wordmark";
import { LinkButton } from "@/components/ui/button";

export const metadata: Metadata = {
  title: "Manual of operation",
};

const clientConfig = `{
  "mcpServers": {
    "gateos": {
      "url": "https://your-gateos-host/mcp",
      "headers": { "Authorization": "Bearer go_..." }
    }
  }
}`;

const inlineLink = "text-accent underline-offset-2 hover:underline";

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="space-y-3">
      <h2 className="text-base font-semibold tracking-tight">{title}</h2>
      <div className="space-y-3 text-sm leading-relaxed text-muted">{children}</div>
    </section>
  );
}

export default function ManualOfOperationPage() {
  return (
    <div className="flex min-h-dvh flex-col">
      <header className="border-b border-line">
        <div className="mx-auto flex h-14 w-full max-w-3xl items-center justify-between px-4 lg:px-8">
          <Link href="/" aria-label="GateOS home">
            <Wordmark size="sm" />
          </Link>
          <LinkButton href="/dashboard" size="sm">
            Open GateOS
          </LinkButton>
        </div>
      </header>

      <main className="mx-auto w-full max-w-3xl flex-1 space-y-10 px-4 py-10 lg:px-8">
        <div className="space-y-2">
          <h1 className="text-2xl font-semibold tracking-tight">Manual of operation</h1>
          <p className="text-sm leading-relaxed text-muted">
            Connect your MCP servers to GateOS, then reach their tools from any MCP
            client through one endpoint. Your connections and credentials belong to
            your account only.
          </p>
        </div>

        <Section title="1. Add a connection">
          <p>
            Sign in with Google, then open{" "}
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
            Create a credential on the{" "}
            <Link href="/gateway" className={inlineLink}>
              Gateway
            </Link>{" "}
            page. The token is shown once, so copy it right away. The same page shows your
            exact endpoint URL.
          </p>
          <pre className="overflow-x-auto rounded-md border border-line bg-raised p-3 font-mono text-xs text-fg">
            {clientConfig}
          </pre>
          <p>
            Clients that support OAuth can sign in through your account instead: point
            them at the endpoint without a token. They then appear under Connected apps on
            the Gateway page.
          </p>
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

        <Section title="4. Review and revoke access">
          <p>
            The{" "}
            <Link href="/activity" className={inlineLink}>
              Activity
            </Link>{" "}
            page records logins, connection changes, capability refreshes, and credential
            lifecycle events.
          </p>
          <p>
            Revoke a credential or connected app on the Gateway page to cut its access.
            Active MCP sessions using a revoked credential end immediately.
          </p>
        </Section>
      </main>
    </div>
  );
}
