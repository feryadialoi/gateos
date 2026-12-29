"use client";

import { Button, Detail, Details, ErrorAlert, Item, List, Note, PageHeader, Panel, Segmented, Skeleton } from "designos";
import { useQueryClient } from "@tanstack/react-query";
import { Laptop, Moon, ShieldAlert, ShieldCheck, Sun } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { toast } from "sonner";
import { api } from "@/lib/api/client";
import { errorMessage, formatDateTime } from "@/lib/format";
import { useMe, useStandalone } from "@/lib/queries";
import { saveTheme, useTheme, type Theme } from "@/lib/theme";

export function SettingsPage() {
  if (useStandalone()) {
    return (
      <>
        <PageHeader title="Settings" description="This GateOS and this browser." />
        <div className="grid items-start gap-3.5 lg:grid-cols-2">
          <StandalonePanel />
          <ThemePanel />
        </div>
      </>
    );
  }
  return (
    <>
      <PageHeader title="Settings" description="Your account and this browser." />
      <div className="grid items-start gap-3.5 lg:grid-cols-2">
        <AccountPanel />
        <ThemePanel />
        <SessionsPanel />
      </div>
    </>
  );
}

function StandalonePanel() {
  return (
    <Panel title="Runs on this computer">
      <p className="text-[13px] text-muted">
        There is no account and nothing to sign in to. Your connections, their secrets and the activity log are saved in the
        data folder on this computer. GateOS prints where it is when it starts.
      </p>
      <Note className="mt-3" icon={<ShieldAlert aria-hidden />}>
        Every program on this computer can use the tools you connect. Other computers and websites cannot.
      </Note>
    </Panel>
  );
}

function AccountPanel() {
  const me = useMe();
  return (
    <Panel title="Account" className="lg:col-span-2">
      {me.isLoadingError ? (
        <ErrorAlert
          title="Could not load your account"
          message={errorMessage(me.error)}
          onRetry={() => void me.refetch()}
          retrying={me.isRefetching}
        />
      ) : me.isPending ? (
        <Skeleton className="h-16" />
      ) : (
        <Details>
          <Detail label="Name">{me.data.display_name}</Detail>
          <Detail label="Email">{me.data.email}</Detail>
          <Detail label="Account created">{formatDateTime(me.data.created_at)}</Detail>
          <Detail label="User ID">
            <span className="font-mono text-xs">{me.data.id}</span>
          </Detail>
        </Details>
      )}
      <Note className="mt-3">
        Accounts cannot be deleted here yet. To remove your data, delete your connections and revoke your credentials.
      </Note>
    </Panel>
  );
}

function ThemePanel() {
  const theme = useTheme();
  return (
    <Panel title="Theme" description="Follows your system until you pick one here">
      <Segmented<Theme>
        label="Theme"
        value={theme}
        onChange={saveTheme}
        options={[
          { value: "dark", label: "Dark", icon: Moon },
          { value: "light", label: "Light", icon: Sun },
        ]}
      />
    </Panel>
  );
}

function SessionsPanel() {
  const router = useRouter();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);

  async function signOutEverywhere() {
    setBusy(true);
    try {
      await api.revokeAllSessions();
      // As in the account menu: a cached `me` would send /login straight back here.
      queryClient.clear();
      toast.success("Signed out on all devices");
      router.push("/login");
    } catch (error) {
      toast.error(errorMessage(error));
      setBusy(false);
    }
  }

  return (
    <Panel title="Sessions">
      <List>
        <Item
          media={<Laptop className="size-4 text-subtle" aria-hidden />}
          title="This browser"
          description="Signed in now"
          end={
            <Button size="sm" disabled={busy} onClick={() => void signOutEverywhere()}>
              {busy ? "Signing out…" : "Sign out everywhere"}
            </Button>
          }
        />
      </List>
      <Note className="mt-3" icon={<ShieldCheck aria-hidden />}>
        Signs you out in every browser, this one included, and in the gateos CLI. MCP clients keep their access.
      </Note>
    </Panel>
  );
}
