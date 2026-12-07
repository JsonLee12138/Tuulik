# Tuulik: build, lint, test, and CI entry points.

CARGO ?= cargo
APPS ?= $(HOME)/Applications
CHANNEL ?= stable

.PHONY: help build icons bundle install release-bundle dev-app lint test ci fmt check-core clean

help:
	@echo "Tuulik"
	@echo
	@echo "  make build       compile workspace (debug)"
	@echo "  make icons       regenerate desktop icons from apps/web/public/favicon.svg"
	@echo "  make bundle          macOS: build target/bundle/Tuulik Dev.app (--channel dev)"
	@echo "  make install         macOS: build and install Tuulik Dev.app into $(APPS)"
	@echo "  make release-bundle  macOS: build release bundle (CHANNEL=stable|beta)"
	@echo "  make dev-app         macOS: build and launch target/dev-bundle/Tuulik Dev.app (HMR)"
	@echo "  make lint        rustfmt --check and clippy -D warnings"
	@echo "  make test        run full Rust workspace unit tests"
	@echo "  make check-core  verify cross-platform core feature matrix"
	@echo "  make ci          run full lint, test, and feature matrix gates"
	@echo "  make fmt         format workspace in place"
	@echo "  make clean       cargo clean"

build:
	$(CARGO) build --workspace

icons:
	$(CARGO) xtask icons

bundle:
	TUULIK_RELEASE_CHANNEL=dev $(CARGO) xtask bundle --channel dev

install:
	TUULIK_RELEASE_CHANNEL=dev TUULIK_BUNDLE_APP_DIR="$(APPS)" $(CARGO) xtask bundle --channel dev --install

release-bundle:
	@case "$(CHANNEL)" in \
	  stable|beta) ;; \
	  *) echo "error: CHANNEL must be stable or beta (got '$(CHANNEL)')" >&2; exit 1 ;; \
	esac
	TUULIK_RELEASE_CHANNEL=$(CHANNEL) $(CARGO) xtask bundle --channel $(CHANNEL)

dev-app:
	$(CARGO) xtask dev-app

lint:
	$(CARGO) xtask lint

test:
	$(CARGO) xtask test

check-core:
	$(CARGO) xtask check-core

ci:
	$(CARGO) xtask ci

fmt:
	$(CARGO) xtask fmt-fix

clean:
	$(CARGO) clean
