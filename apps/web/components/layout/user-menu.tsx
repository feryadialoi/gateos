"use client";

import * as DropdownMenuPrimitive from "@radix-ui/react-dropdown-menu";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useQueryClient } from "@tanstack/react-query";
import { LogOut, UserRound } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api/client";
import { useMe } from "@/lib/queries";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
} from "@/components/ui/dropdown-menu";

export function UserMenu() {
  const { data: me } = useMe();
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
      const message = error instanceof ApiError ? error.message : "Sign out failed";
      toast.error(message);
    }
  }

  const initials = (me?.display_name ?? "?")
    .split(/\s+/)
    .map((part) => part[0])
    .filter(Boolean)
    .slice(0, 2)
    .join("")
    .toUpperCase();

  return (
    <DropdownMenu>
      <DropdownMenuPrimitive.Trigger asChild>
        <button
          type="button"
          aria-label="Account menu"
          className="flex size-8 items-center justify-center overflow-hidden rounded-full border border-line bg-raised text-[11px] font-semibold text-muted transition hover:border-fg/20 hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
        >
          <span aria-hidden>{initials || <UserRound className="size-4" />}</span>
        </button>
      </DropdownMenuPrimitive.Trigger>

      <DropdownMenuContent align="end" className="min-w-56">
        <div className="px-2.5 py-2">
          <p className="truncate text-[13px] font-medium text-fg">
            {me?.display_name ?? "Signed in"}
          </p>
          <p className="truncate text-xs text-subtle">{me?.email ?? ""}</p>
        </div>
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link href="/settings">
            <UserRound className="size-4" />
            Account settings
          </Link>
        </DropdownMenuItem>
        <DropdownMenuItem
          destructive
          onSelect={(event) => {
            event.preventDefault();
            void signOut();
          }}
        >
          <LogOut className="size-4" />
          Sign out
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
