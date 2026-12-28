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

const nextConfig: NextConfig = {
  cacheComponents: true,
  // `make check` runs the type check beside the build, so the build does not repeat it.
  typescript: { ignoreBuildErrors: process.env.GATEOS_TYPES_CHECKED === "1" },
  partialPrefetching: true,
  async rewrites() {
    const routes = proxyRoutes();
    return {
      beforeFiles: [],
      afterFiles: routes,
      fallback: [],
    };
  },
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
