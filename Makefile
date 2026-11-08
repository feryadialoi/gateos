.PHONY: dev db up down fmt lint test backend frontend tui migrate help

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
	cd apps/server && cargo test

tui:           ## run the terminal UI (signs in through the browser first if needed)
	cd apps/cli && cargo run --release -- tui

check-web:     ## frontend checks
	cd apps/web && npm run typecheck && npm run lint && npm run build

help:
	@grep -E '^#|^[a-z-]+:' Makefile | sed 's/##//' | column -t -s':' 2>/dev/null | sed 's/^/ /'
