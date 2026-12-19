# Tuulik: build, lint, test, and CI entry points.

CARGO ?= cargo
APPS ?= $(HOME)/Applications
CHANNEL ?=
VERSION ?=

define RUN_BUNDLE
	@ch=""; ver_val=""; raw_ch="$(CHANNEL)"; raw_ver="$(VERSION)"; \
	case "$$raw_ch" in \
	  "") ;; \
	  dev|DEV) ch="dev" ;; \
	  stable|STABLE|beta|BETA|release|RELEASE) ch="stable" ;; \
	  *) echo "error: invalid CHANNEL '$$raw_ch' (expected dev, stable, beta, or release)" >&2; exit 1 ;; \
	esac; \
	case "$$raw_ver" in \
	  "") ;; \
	  dev|DEV) \
	    if [ -n "$$ch" ] && [ "$$ch" != "dev" ]; then \
	      echo "error: VERSION=$$raw_ver conflicts with CHANNEL=$$raw_ch" >&2; exit 1; \
	    fi; \
	    ch="dev" ;; \
	  stable|STABLE|beta|BETA|release|RELEASE) \
	    if [ -n "$$ch" ] && [ "$$ch" = "dev" ]; then \
	      echo "error: VERSION=$$raw_ver conflicts with CHANNEL=$$raw_ch" >&2; exit 1; \
	    fi; \
	    ch="stable" ;; \
	  *) \
	    ver_val="$${raw_ver#v}"; \
	    if [ -z "$$ver_val" ]; then \
	      echo "error: empty VERSION" >&2; exit 1; \
	    fi; \
	    if [ -z "$$ch" ]; then ch="stable"; fi ;; \
	esac; \
	if [ -z "$$ch" ]; then ch="dev"; fi; \
	set -- --channel "$$ch"; \
	if [ -n "$$ver_val" ]; then set -- "$$@" --version "$$ver_val"; fi; \
	if [ -n "$(BUNDLE_INSTALL_FLAG)" ]; then set -- "$$@" $(BUNDLE_INSTALL_FLAG); fi; \
	TUULIK_RELEASE_CHANNEL="$$ch" TUULIK_BUNDLE_APP_DIR="$(APPS)" $(CARGO) xtask bundle "$$@"
endef

.PHONY: help build icons bundle install release-bundle dev-app lint test ci fmt check-core machete clean

help:
	@echo "Tuulik"
	@echo
	@echo "  make build           compile workspace (debug)"
	@echo "  make icons           regenerate desktop icons from apps/web/public/favicon.svg"
	@echo "  make bundle          macOS: build app bundle (defaults to dev; supports VERSION=dev|stable|beta|<semver>, CHANNEL=dev|stable)"
	@echo "  make install         macOS: build and install app into $(APPS) (defaults to dev -> Tuulik Dev.app; e.g. VERSION=stable or VERSION=0.1.0-beta.1)"
	@echo "  make release-bundle  macOS: build production Tuulik.app bundle (defaults to stable; optional VERSION=<semver>)"
	@echo "  make dev-app         macOS: build and launch target/dev-bundle/Tuulik Dev.app (HMR)"
	@echo "  make lint            rustfmt --check and clippy -D warnings"
	@echo "  make test            run full Rust workspace unit tests"
	@echo "  make check-core      verify cross-platform core feature matrix"
	@echo "  make machete         check for unused Rust dependencies (requires cargo-machete)"
	@echo "  make ci              run full lint, test, and feature matrix gates"
	@echo "  make fmt             format workspace in place"
	@echo "  make clean           cargo clean"

build:
	$(CARGO) build --workspace

icons:
	$(CARGO) xtask icons

bundle: BUNDLE_INSTALL_FLAG =
bundle:
	$(RUN_BUNDLE)

install: BUNDLE_INSTALL_FLAG = --install
install:
	$(RUN_BUNDLE)

release-bundle:
	@raw_ch="$(CHANNEL)"; raw_ver="$(VERSION)"; ver_val=""; \
	case "$$raw_ch" in \
	  ""|stable|STABLE|beta|BETA|release|RELEASE) ;; \
	  *) echo "error: release-bundle CHANNEL must be stable, beta, or release (got '$$raw_ch')" >&2; exit 1 ;; \
	esac; \
	case "$$raw_ver" in \
	  ""|stable|STABLE|beta|BETA|release|RELEASE) ;; \
	  dev|DEV) echo "error: release-bundle does not allow VERSION=dev" >&2; exit 1 ;; \
	  *) ver_val="$${raw_ver#v}" ;; \
	esac; \
	set -- --channel stable; \
	if [ -n "$$ver_val" ]; then set -- "$$@" --version "$$ver_val"; fi; \
	TUULIK_RELEASE_CHANNEL=stable $(CARGO) xtask bundle "$$@"

dev-app:
	$(CARGO) xtask dev-app

lint:
	$(CARGO) xtask lint

test:
	$(CARGO) xtask test

check-core:
	$(CARGO) xtask check-core

machete:
	$(CARGO) xtask machete

ci:
	$(CARGO) xtask ci

fmt:
	$(CARGO) xtask fmt-fix

clean:
	$(CARGO) clean
