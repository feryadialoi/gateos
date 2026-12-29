import type { NextConfig } from "next";

const proxyHost = process.env.NEXT_PUBLIC_API_PROXY_HOST ?? "http://localhost:8180";

const proxyRoutes = () => {
  // Always on: the browser-session cookie and the OAuth callbacks are
  // same-origin through the web app. The target is a runtime env (docker
  // compose / reverse proxy decides where the backend lives); running
  // `next build` never requires the backend.
  return [
    { source: "/api/v1/:path*", destination: `${proxyHost}/api/v1/:path*` },
    { source: "/auth/:path*", destination: `${proxyHost}/auth/:path*` },
  ];
};

/** `GATEOS_WEB_EXPORT=1`: plain files for the standalone binary, which serves the API on the same address. */
const exported = process.env.GATEOS_WEB_EXPORT === "1";

const nextConfig: NextConfig = {
  ...(exported ? { output: "export" as const, distDir: "out" } : {}),
  // Next cannot combine these two with an export.
  cacheComponents: !exported,
  // `make check` runs the type check beside the build, so the build does not repeat it.
  typescript: { ignoreBuildErrors: process.env.GATEOS_TYPES_CHECKED === "1" },
  partialPrefetching: !exported,
  ...(exported
    ? {}
    : {
        async rewrites() {
          return { beforeFiles: [], afterFiles: proxyRoutes(), fallback: [] };
        },
      }),
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
};

export default nextConfig;
