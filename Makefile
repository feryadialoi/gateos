.PHONY: dev db up down fmt lint test check check-server check-web check-ui backend frontend tui migrate help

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

tui:           ## run the terminal UI (signs in through the browser first if needed)
	cd apps/cli && cargo run --release -- tui

check-web:     ## frontend checks
	cd apps/web && { npm run -s typecheck & t=$$!; npm run -s lint & l=$$!; GATEOS_TYPES_CHECKED=1 npm run -s build; b=$$?; wait $$t && wait $$l && exit $$b; }

check-server:  ## backend format, lint and tests
	cd apps/server && cargo fmt --check && cargo clippy --all-targets --all-features -- -D warnings && cargo nextest run

check-ui:      ## browser tests with a fake API; the web app must run on :4300
	cd e2e && npx playwright test --project=ui

check:         ## everything that needs no running app, side by side
	$(MAKE) -j2 check-server check-web

help:
	@grep -E '^#|^[a-z-]+:' Makefile | sed 's/##//' | column -t -s':' 2>/dev/null | sed 's/^/ /'
