"use client";

import { QueryCache, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useEffect } from "react";
import { toast, Toaster } from "sonner";
import { ApiError } from "@/lib/api/client";
import { qk } from "@/lib/queries";
import { followSystemTheme, useTheme } from "@/lib/theme";

const queryCache = new QueryCache({
  onError: (error, query) => {
    const status = error instanceof ApiError ? error.status : null;
    if (status === 401) {
      // The session ended. Checking `me` again makes the shell go to the sign-in page.
      if (query.queryKey[0] !== qk.me[0]) void queryClient.invalidateQueries({ queryKey: qk.me });
      return;
    }
    // Pages show the error when they have no data (first load), when the item is
    // gone (404), and for "Show older". The rest keep their data and need a notice.
    if (query.state.data === undefined || status === 404 || query.state.fetchMeta?.fetchMore) return;
    toast.error("Could not refresh. You see the data from the last time it loaded.", { id: "refresh-failed" });
  },
});

const queryClient: QueryClient = new QueryClient({
  queryCache,
  defaultOptions: {
    queries: {
      staleTime: 5 * 60 * 1000,
      // Do not burn retries on 401 (session expired) or 404 (gone/not owned);
      // the shell redirects on 401 instead.
      retry: (failureCount, error) => {
        if (error instanceof Error && "status" in error) {
          const status = (error as { status?: number }).status;
          if (status === 401 || status === 404) return false;
        }
        return failureCount < 3;
      },
      refetchOnWindowFocus: false,
    },
    mutations: {
      retry: false,
    },
  },
});

/** Follows system theme changes and keeps toasts in sync with the page theme. */
function ThemeSync() {
  const theme = useTheme();

  useEffect(() => followSystemTheme(), []);

  return (
    <Toaster
      theme={theme}
      position="bottom-right"
      closeButton
      // On small screens the rail is a bar at the bottom; toasts sit above it.
      mobileOffset={{ bottom: 80 }}
      style={
        {
          "--normal-bg": "var(--ds-card)",
          "--normal-text": "var(--ds-fg)",
          "--normal-border": "var(--ds-line-strong)",
          "--border-radius": "14px",
          fontFamily: "var(--ds-font)",
        } as React.CSSProperties
      }
    />
  );
}

export function Providers({ children }: { children: React.ReactNode }) {
  return (
    <QueryClientProvider client={queryClient}>
      {children}
      <ThemeSync />
    </QueryClientProvider>
  );
}
