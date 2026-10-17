"use client";

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { Toaster } from "sonner";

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

type Theme = "dark" | "light";

export type { Theme };

/** Keeps the persisted theme in sync with the rest of the UI (toasts). */
function ThemeSync() {
  // Dark is the default; the inline script in layout already applied any
  // saved light preference to <html> before this mounted.
  const [theme, setTheme] = useState<Theme>("dark");

  useEffect(() => {
    const handler = (event: Event) => {
      const detail = (event as CustomEvent<Theme>).detail;
      if (detail !== "dark" && detail !== "light") return;
      setTheme(detail);
    };
    window.addEventListener("stein-gate:theme", handler);
    return () => window.removeEventListener("stein-gate:theme", handler);
  }, []);

  return <Toaster theme={theme} position="bottom-right" />;
}

export function Providers({ children }: { children: React.ReactNode }) {
  return (
    <QueryClientProvider client={queryClient}>
      {children}
      <ThemeSync />
    </QueryClientProvider>
  );
}
