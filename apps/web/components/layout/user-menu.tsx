"use client";

import { Menu, MenuHeader, MenuItem, MenuSeparator } from "designos";
import { useQueryClient } from "@tanstack/react-query";
import { BookOpen, LogOut, UserRound } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { toast } from "sonner";
import { api } from "@/lib/api/client";
import { errorMessage, initials } from "@/lib/format";
import { useMe, useStandalone } from "@/lib/queries";

export function UserMenu() {
  const { data: me } = useMe();
  const standalone = useStandalone();
  const router = useRouter();
  const queryClient = useQueryClient();

  async function signOut() {
    try {
      await api.logout();
      // Drop every cached query from the dead session; otherwise the still-
      // cached `me` on /login bounces the user straight back into the app.
      queryClient.clear();
      router.push("/login");
      router.refresh();
    } catch (error) {
      toast.error(errorMessage(error));
    }
  }

  return (
    <Menu
      trigger={
        <button type="button" aria-label="Account menu" className="ds-avatar">
          {initials(me?.display_name) || <UserRound className="size-4" aria-hidden />}
        </button>
      }
    >
      <MenuHeader>
        <p className="font-medium">{me?.display_name ?? "Signed in"}</p>
        <p className="text-xs text-subtle [overflow-wrap:anywhere]">{standalone ? "On this computer, no sign-in" : me?.email}</p>
      </MenuHeader>
      <MenuSeparator />
      <MenuItem asChild>
        <Link href="/settings">
          <UserRound aria-hidden />
          {standalone ? "Settings" : "Account settings"}
        </Link>
      </MenuItem>
      <MenuItem asChild>
        <Link href="/docs/mol">
          <BookOpen aria-hidden />
          Manual
        </Link>
      </MenuItem>
      {standalone ? null : (
        <>
          <MenuSeparator />
          <MenuItem onSelect={() => void signOut()}>
            <LogOut aria-hidden />
            Sign out
          </MenuItem>
        </>
      )}
    </Menu>
  );
}
