import type { NextConfig } from "next";

const proxyHost = process.env.NEXT_PUBLIC_API_PROXY_HOST ?? "http://localhost:8080";

const devProxy = () => {
  // Only proxy to the backend during development so production builds keep
  // every env reference safe and never require a backend at build time.
  if (process.env.NODE_ENV !== "development") return [];
  return [
    { source: "/api/v1/:path*", destination: `${proxyHost}/api/v1/:path*` },
    { source: "/auth/:path*", destination: `${proxyHost}/auth/:path*` },
  ];
};

const nextConfig: NextConfig = {
  cacheComponents: true,
  partialPrefetching: true,
  async rewrites() {
    const rules = devProxy();
    return {
      beforeFiles: [],
      afterFiles: rules,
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
