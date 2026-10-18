# Stein-Gate web — Next.js production image.
FROM node:26-alpine AS builder
WORKDIR /app

COPY apps/web/package.json apps/web/package-lock.json* ./
RUN npm ci --no-audit --no-fund 2>/dev/null || npm install --no-audit --no-fund

COPY apps/web/ ./
# next.config.ts reads this at build time for the API proxy target.
ENV NEXT_PUBLIC_API_PROXY_HOST=http://localhost:8080
RUN npm run build

FROM node:26-alpine AS runtime
WORKDIR /app
RUN addgroup -S stein && adduser -S stein -G stein
COPY --from=builder --chown=stein:stein /app /app
USER stein
EXPOSE 3000
ENTRYPOINT ["npm", "run", "start"]
