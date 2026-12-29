.PHONY: dev db up down fmt lint test check check-server check-web check-ui check-cli backend frontend tui standalone install-standalone web-export migrate help

# Local development shortcuts
up:            ## start postgres
	docker compose up -d postgres

down:          ## stop postgres
	docker compose down

backend:       ## run backend dev server
	cd apps/server && cargo run

frontend:      ## run frontend dev server
	cd apps/web && npm run dev

fmt:           ## format backend
	cd apps/server && cargo fmt

lint:          ## backend lint
	cd apps/server && cargo clippy --all-targets --all-features -- -D warnings

test:          ## backend tests
	cd apps/server && cargo nextest run

# The web UI as files, for the `gateos` program. Made again only when apps/web changed.
# The two empty settings keep a developer's .env.local out of it.
WEB_EXPORT := apps/web/out/dashboard.html
$(WEB_EXPORT): $(shell find apps/web \( -name node_modules -o -name .next -o -name out \) -prune -o -type f ! -name '*.tsbuildinfo' ! -name next-env.d.ts -print)
	cd apps/web && { [ -d node_modules ] || npm ci; } && GATEOS_WEB_EXPORT=1 NEXT_PUBLIC_MCP_BASE_URL= NEXT_PUBLIC_USE_MOCKS= npm run -s build
	@touch $@

web-export: $(WEB_EXPORT) ## build the web UI that goes into the gateos program

standalone: web-export ## run GateOS on this computer: no sign-in, no Docker, no .env
	cd apps/cli && cargo run --release -- standalone --open

install-standalone: web-export ## install the gateos program, then run `gateos standalone`
	cargo install --locked --path apps/cli

tui: web-export ## run the terminal UI (signs in through the browser first if needed)
	cd apps/cli && cargo run --release -- tui

check-web:     ## frontend checks
	cd apps/web && { npm run -s typecheck & t=$$!; npm run -s lint & l=$$!; GATEOS_TYPES_CHECKED=1 npm run -s build; b=$$?; wait $$t && wait $$l && exit $$b; }

check-server:  ## backend format, lint and tests
	cd apps/server && cargo fmt --check && cargo clippy --all-targets --all-features -- -D warnings && cargo nextest run && env -u GATEOS_TEST_DATABASE_URL cargo nextest run --features standalone

check-cli:     ## gateos program: format, lint and tests
	cd apps/cli && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test

check-ui:      ## browser tests with a fake API; the web app must run on :4300
	cd e2e && npx playwright test --project=ui

check:         ## everything that needs no running app, side by side
	$(MAKE) -j2 check-server check-web

help:
	@grep -E '^#|^[a-z-]+:' Makefile | sed 's/##//' | column -t -s':' 2>/dev/null | sed 's/^/ /'
