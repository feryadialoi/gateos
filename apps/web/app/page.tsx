import { Badge, Button, Chip, Code, Item, List, Panel } from "designos";
import { cookies } from "next/headers";
import Link from "next/link";
import { redirect } from "next/navigation";
import { Suspense } from "react";
import { PublicHeader } from "@/components/layout/public-page";
import { Wordmark } from "@/components/layout/wordmark";
import { SignedInRedirect } from "./session-redirect";

const steps = [
  {
    title: "Connect a server",
    body: "Register any MCP server with its own credentials. They are encrypted with AES-256-GCM before they reach the database.",
  },
  {
    title: "Create a gateway credential",
    body: "One token per person or per app. It is shown once, stored only as a SHA-256 hash, and you can revoke it at any time.",
  },
  {
    title: "Point your client at GateOS",
    body: "Tools arrive named connection__tool, so names never collide, and every call is recorded in the activity log.",
  },
];

const guarantees = [
  {
    term: "Separate accounts",
    body: "Connections and credentials belong to one account. GateOS checks this on every request.",
  },
  {
    term: "Filtered outgoing traffic",
    body: "Every address is checked for scheme, port and private networks before GateOS connects to it.",
  },
  {
    term: "A full activity log",
    body: "Sign-ins, new credentials and tool calls: who did what, and when.",
  },
  {
    term: "Works with any MCP client",
    body: "Claude, Cursor or your own code. GateOS speaks MCP over streamable HTTP, so there is nothing to install.",
  },
];

const securityFacts = [
  { term: "AES-256-GCM", body: "Envelope encryption with an external master key." },
  { term: "256-bit tokens", body: "Randomly generated, stored as SHA-256 hashes, shown once." },
  { term: "Rate limits", body: "Limits per token, and at most 1 MiB per request on /mcp." },
  { term: "Origin checks", body: "Requests are checked for origin and tied to their session." },
];

const heroTools = ["github__create_issue", "github__list_pull_requests", "notion__search", "grafana__query"];

const section = "mx-auto w-full max-w-5xl px-4 lg:px-8";
const heading = "text-2xl font-semibold tracking-tight sm:text-3xl";

export default function LandingPage() {
  // The standalone app has no sign-in, so it has no use for this page.
  if (process.env.GATEOS_WEB_EXPORT === "1") redirect("/dashboard");

  return (
    <div className="flex min-h-dvh flex-col">
      <Suspense fallback={null}>
        <SignedInRedirect />
      </Suspense>

      <PublicHeader>
        <Button asChild size="sm" variant="primary">
          <Link href="/login">Sign in</Link>
        </Button>
      </PublicHeader>

      <main className="flex-1">
        <section className={`${section} pb-16 pt-14 sm:pt-20 lg:pb-24`}>
          <div className="grid items-center gap-12 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.05fr)]">
            <div>
              <h1 className="max-w-[20ch] text-4xl font-semibold leading-[1.06] tracking-tight sm:text-5xl">
                One gate in front of every MCP server.
              </h1>
              <p className="mt-5 max-w-[52ch] text-[15px] leading-relaxed text-muted">
                GateOS is a self-hosted gateway between your MCP clients and the servers they use. Connect Notion, GitHub or
                any other MCP server once, then give each person a credential of their own instead of your keys.
              </p>
              <div className="mt-8 flex flex-wrap items-center gap-3">
                <Button asChild size="lg" variant="primary">
                  <Link href="/login">Sign in</Link>
                </Button>
                <Button asChild size="lg">
                  <a href="#how">See how it works</a>
                </Button>
              </div>
            </div>

            <Suspense fallback={null}>
              <GatewayPreview />
            </Suspense>
          </div>
        </section>

        <section id="how" className={`${section} scroll-mt-8 pb-16 lg:pb-20`}>
          <h2 className={heading}>How it works</h2>
          <ol className="mt-7 grid gap-3.5 sm:grid-cols-3">
            {steps.map((step, i) => (
              <li key={step.title} className="ds-panel p-6!">
                <span className="grid size-8 place-items-center rounded-full bg-raised text-sm font-semibold">{i + 1}</span>
                <h3 className="mt-5 text-base font-semibold">{step.title}</h3>
                <p className="mt-1.5 text-sm leading-relaxed text-muted">{step.body}</p>
              </li>
            ))}
          </ol>
        </section>

        <section className={`${section} pb-16 lg:pb-20`}>
          <h2 className={heading}>What GateOS takes care of</h2>
          <dl className="mt-7 grid gap-3.5 sm:grid-cols-2">
            {guarantees.map((item) => (
              <div key={item.term} className="ds-panel p-6!">
                <dt className="text-base font-semibold">{item.term}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-muted">{item.body}</dd>
              </div>
            ))}
          </dl>
        </section>

        <section className={`${section} pb-16 lg:pb-20`}>
          <Panel title="Security details" className="sm:p-6!">
            <dl className="grid gap-1.5 sm:grid-cols-2 lg:grid-cols-4">
              {securityFacts.map((fact) => (
                <div key={fact.term} className="rounded-xl bg-card px-4 py-3.5">
                  <dt className="text-sm font-medium">{fact.term}</dt>
                  <dd className="mt-1 text-[13px] text-muted">{fact.body}</dd>
                </div>
              ))}
            </dl>
          </Panel>
        </section>

        <section className={`${section} flex flex-col items-start gap-5 pb-20 sm:flex-row sm:items-center sm:justify-between`}>
          <p className="max-w-[36ch] text-xl font-semibold tracking-tight">
            Your servers already speak MCP. Put one gate in front of them.
          </p>
          <Button asChild size="lg" variant="primary">
            <Link href="/login">Sign in</Link>
          </Button>
        </section>
      </main>

      <footer className={`${section} flex flex-wrap items-center justify-between gap-3 py-6 text-[13px] text-subtle`}>
        <span className="flex items-center gap-2.5">
          <Wordmark size="sm" className="text-fg" />
          v0.1.0
        </span>
        <Link href="/docs/mol" className="ds-link">
          Read the manual
        </Link>
      </footer>
    </div>
  );
}

/** What a user ends up with: the client configuration and the tools behind it. */
async function GatewayPreview() {
  // Request-time read: keeps the prerendered shell free of a baked URL.
  await cookies();
  const baseUrl = process.env.NEXT_PUBLIC_MCP_BASE_URL ?? "http://127.0.0.1:8180";
  const config = JSON.stringify(
    { mcpServers: { gateos: { url: `${baseUrl}/mcp`, headers: { Authorization: "Bearer go_..." } } } },
    null,
    2,
  );
  return (
    <Panel title="mcp.json" description="Example" actions={<Badge tone="ok">Connected</Badge>}>
      <Code>{config}</Code>
      <List className="mt-1.5">
        {heroTools.map((tool) => (
          <Item key={tool} title={<Chip>{tool}</Chip>} end={<Badge tone="ok">Allowed</Badge>} />
        ))}
      </List>
    </Panel>
  );
}
