"use client";

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useEffect } from "react";
import { Toaster } from "sonner";
import { followSystemTheme, useTheme } from "@/lib/theme";

const queryClient = new QueryClient({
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
