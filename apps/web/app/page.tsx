import { Suspense } from "react";
import { cookies } from "next/headers";
import { ArrowUpRight, ShieldCheck } from "lucide-react";
import { Wordmark } from "@/components/layout/wordmark";
import { LinkButton } from "@/components/ui/button";
import { SignedInRedirect } from "./session-redirect";

const steps = [
  {
    title: "Connect an upstream",
    body: "Register any MCP server with its own credentials. They are sealed with AES-256-GCM before they ever touch the database.",
  },
  {
    title: "Mint a gateway credential",
    body: "Issue a token per person or per app. Shown once, stored as a SHA-256 verifier, revocable in one click.",
  },
  {
    title: "Point your client at the gate",
    body: "Tools arrive namespaced as connection__tool — nothing collides, and every call lands in the audit trail.",
  },
];

const capabilities = [
  {
    term: "Per-user isolation",
    body: "Connections and credentials belong to one account. Sessions are bound to users and the gate enforces it per request, not by convention.",
  },
  {
    term: "Hardened egress",
    body: "Every upstream connection passes a scheme and port policy plus a DNS-level SSRF filter before it leaves the building.",
  },
  {
    term: "Full audit trail",
    body: "Sign-ins, credential issues, tool calls — the activity feed records who did what, and when.",
  },
  {
    term: "Any MCP client",
    body: "Claude, Cursor, or your own code. The gate speaks MCP over Streamable HTTP; there is nothing client-side to install.",
  },
];

const securityFacts = [
  { term: "AES-256-GCM", body: "Envelope encryption with an external master key." },
  { term: "256-bit tokens", body: "CSPRNG-issued, stored as SHA-256 verifiers, shown once." },
  { term: "Rate limited", body: "Per-token limits and a 1 MiB body cap on /mcp." },
  { term: "Origin checked", body: "Origin validation and session binding on the endpoint." },
];

const heroTools = [
  "github__create_issue",
  "github__list_pull_requests",
  "notion__search",
  "grafana__query",
];

export default function LandingPage() {
  return (
    <div className="flex min-h-dvh flex-col">
      <Suspense fallback={null}>
        <SignedInRedirect />
      </Suspense>

      <header className="border-b border-line">
        <div className="mx-auto flex h-14 w-full max-w-5xl items-center justify-between px-4 lg:px-8">
          <Wordmark size="sm" />
          <LinkButton href="/login" size="sm">
            Sign in
          </LinkButton>
        </div>
      </header>

      <main className="flex-1">
        {/* Hero */}
        <section className="mx-auto w-full max-w-5xl px-4 pb-16 pt-14 sm:pt-20 lg:px-8 lg:pb-24">
          <div className="grid items-center gap-12 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.05fr)]">
            <div>
              <h1 className="max-w-[20ch] text-4xl font-semibold leading-[1.06] tracking-tight sm:text-5xl">
                One gate in front of every MCP server.
              </h1>
              <p className="mt-5 max-w-[52ch] text-[15px] leading-relaxed text-muted">
                GateOS is a self-hosted gateway between your MCP clients and
                the servers they use. Connect Notion, GitHub, or anything that
                speaks MCP once — then hand each person a scoped credential
                instead of the keys.
              </p>
              <div className="mt-8 flex flex-wrap items-center gap-3">
                <LinkButton href="/login" size="lg">
                  Sign in
                </LinkButton>
                <LinkButton href="#how" variant="secondary" size="lg">
                  See how it works
                </LinkButton>
              </div>
            </div>

            <Suspense fallback={null}>
              <GatewayPanel />
            </Suspense>
          </div>
        </section>

        {/* How it works */}
        <section id="how" className="scroll-mt-8 border-t border-line">
          <div className="mx-auto w-full max-w-5xl px-4 py-14 lg:px-8 lg:py-20">
            <h2 className="text-2xl font-semibold tracking-tight sm:text-3xl">
              How it works
            </h2>
            <ol className="mt-10 grid gap-8 sm:grid-cols-3 sm:gap-6">
              {steps.map((step, i) => (
                <li key={step.title} className="border-t border-line pt-5">
                  <span className="tnum font-mono text-xs text-accent">
                    {i + 1}
                  </span>
                  <h3 className="mt-2 text-[15px] font-medium">{step.title}</h3>
                  <p className="mt-2 max-w-[42ch] text-[13.5px] leading-relaxed text-muted">
                    {step.body}
                  </p>
                </li>
              ))}
            </ol>
          </div>
        </section>

        {/* Capabilities */}
        <section className="border-t border-line">
          <div className="mx-auto w-full max-w-5xl px-4 py-14 lg:px-8 lg:py-20">
            <h2 className="text-2xl font-semibold tracking-tight sm:text-3xl">
              What the gate enforces
            </h2>
            <dl className="mt-10 grid gap-x-12 gap-y-8 sm:grid-cols-2">
              {capabilities.map((cap) => (
                <div key={cap.term} className="border-t border-line pt-5">
                  <dt className="text-[15px] font-medium">{cap.term}</dt>
                  <dd className="mt-2 max-w-[52ch] text-[13.5px] leading-relaxed text-muted">
                    {cap.body}
                  </dd>
                </div>
              ))}
            </dl>
          </div>
        </section>

        {/* Security facts */}
        <section className="border-t border-line">
          <div className="mx-auto w-full max-w-5xl px-4 py-14 lg:px-8 lg:py-20">
            <div className="rounded-xl border border-line bg-surface p-6 sm:p-8">
              <h2 className="flex items-center gap-2 text-sm font-medium">
                <ShieldCheck className="size-4 text-accent" aria-hidden />
                Under the hood
              </h2>
              <div className="mt-6 grid gap-x-10 gap-y-6 sm:grid-cols-2 lg:grid-cols-4">
                {securityFacts.map((fact) => (
                  <div key={fact.term}>
                    <p className="font-mono text-[12.5px] text-fg">
                      {fact.term}
                    </p>
                    <p className="mt-1.5 text-xs leading-relaxed text-muted">
                      {fact.body}
                    </p>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </section>

        {/* Closing CTA */}
        <section className="border-t border-line">
          <div className="mx-auto flex w-full max-w-5xl flex-col items-start gap-5 px-4 py-14 sm:flex-row sm:items-center sm:justify-between lg:px-8 lg:py-16">
            <p className="max-w-[36ch] text-lg font-medium tracking-tight">
              Your servers are already speaking MCP. Put a gate in front of
              them.
            </p>
            <LinkButton href="/login" size="lg">
              Sign in
            </LinkButton>
          </div>
        </section>
      </main>

      <footer className="border-t border-line">
        <div className="mx-auto flex w-full max-w-5xl flex-wrap items-center justify-between gap-3 px-4 py-6 lg:px-8">
          <div className="flex items-center gap-2.5">
            <Wordmark size="sm" />
            <span className="text-xs text-subtle">v0.1.0</span>
          </div>
          <div className="flex items-center gap-4 text-xs text-subtle">
            <a
              href="/login"
              className="rounded transition hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
            >
              Sign in
            </a>
            <a
              href="/docs/mol"
              className="inline-flex items-center gap-0.5 rounded transition hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
            >
              Manual of operation
              <ArrowUpRight className="size-3" aria-hidden />
            </a>
          </div>
        </div>
      </footer>

      <style>{`
        @media (prefers-reduced-motion: no-preference) {
          @keyframes gate-rise {
            from { opacity: 0; transform: translateY(6px); }
            to { opacity: 1; transform: none; }
          }
          .gate-rise {
            animation: gate-rise 0.5s ease-out both;
          }
          .gate-row {
            animation: gate-rise 0.4s ease-out both;
          }
        }
      `}</style>
    </div>
  );
}

/* --- The one bold element: a faithful gateway window --------------------- */

type Tone = "p" | "k" | "a";
type Token = [Tone, string];

function snippetLines(): Token[][] {
  const mcpBaseUrl =
    process.env.NEXT_PUBLIC_MCP_BASE_URL ?? "http://127.0.0.1:8180";
  return [
    [["p", "{"]],
    [["p", '  "'], ["k", "mcpServers"], ["p", '": {']],
    [["p", '    "'], ["k", "gateos"], ["p", '": {']],
    [["p", '      "'], ["k", "url"], ["p", '": '], ["a", `"${mcpBaseUrl}/mcp"`], ["p", ","]],
    [["p", '      "'], ["k", "headers"], ["p", '": {']],
    [["p", '        "'], ["k", "Authorization"], ["p", '": '], ["a", '"Bearer go_••••••••"']],
    [["p", "      }"]],
    [["p", "    }"]],
    [["p", "  }"]],
    [["p", "}"]],
  ];
}

const toneClass: Record<Tone, string> = {
  p: "text-subtle",
  k: "text-muted",
  a: "text-accent",
};

async function GatewayPanel() {
  // Request-time read: keeps the prerendered shell free of a baked URL.
  await cookies();
  const jsonLines = snippetLines();
  return (
    <div
      className="gate-rise overflow-hidden rounded-xl border border-line bg-surface"
      style={{ animationDelay: "0.1s" }}
    >
      <div className="flex items-center justify-between border-b border-line px-4 py-2.5">
        <span className="font-mono text-[11px] text-subtle">mcp.json</span>
        <span className="flex items-center gap-1.5 text-[11px] text-success">
          <span className="size-1.5 rounded-full bg-success" aria-hidden />
          connected
        </span>
      </div>

      <pre className="overflow-x-auto px-4 py-4 font-mono text-[12px] leading-[1.75]">
        <code>
          {jsonLines.map((line, i) => (
            <span key={i}>
              {i > 0 && "\n"}
              {line.map(([tone, text], j) => (
                <span key={j} className={toneClass[tone]}>
                  {text}
                </span>
              ))}
            </span>
          ))}
        </code>
      </pre>

      <div className="border-t border-line px-4 py-3">
        <p className="text-[11px] text-subtle">14 tools through the gate</p>
        <ul className="mt-2.5 space-y-2">
          {heroTools.map((tool, i) => (
            <li
              key={tool}
              className="gate-row flex items-center justify-between font-mono text-[12px]"
              style={{ animationDelay: `${0.45 + i * 0.07}s` }}
            >
              <span className="truncate">{tool}</span>
              <span className="ml-3 flex items-center gap-1.5 text-[11px] text-success">
                <span className="size-1.5 rounded-full bg-success" aria-hidden />
                allowed
              </span>
            </li>
          ))}
        </ul>
        <p className="mt-3 border-t border-line pt-2.5 text-[11px] text-subtle">
          and 10 more, namespaced per connection
        </p>
      </div>
    </div>
  );
}
