# GateOS web — Next.js production image.
FROM node:26-alpine AS builder
WORKDIR /app

COPY apps/web/package.json apps/web/package-lock.json* ./
# DesignOS, the shared UI library, installs from this folder.
COPY apps/web/vendor/ ./vendor/
RUN npm ci --no-audit --no-fund 2>/dev/null || npm install --no-audit --no-fund

COPY apps/web/ ./
# Build-time proxy target for the deploy image (container-network service name).
# Rewrite destinations are resolved when `next build` runs, not at server start.
ARG NEXT_PUBLIC_API_PROXY_HOST=http://server:8080
ENV NEXT_PUBLIC_API_PROXY_HOST=$NEXT_PUBLIC_API_PROXY_HOST
RUN npm run build

FROM node:26-alpine AS runtime
WORKDIR /app
RUN addgroup -S gateos && adduser -S gateos -G gateos
COPY --from=builder --chown=gateos:gateos /app /app
USER gateos
EXPOSE 3000
ENTRYPOINT ["npm", "run", "start"]
