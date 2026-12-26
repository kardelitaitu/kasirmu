# syntax=docker/dockerfile:1
# Dockerfile — kasir.mu License Server (PocketBase + Custom Go Hooks)
# ADR #9 Phase 3: Northflank deployment artifact
#
# Build:  docker build -t oz-pos/license-server apps/license-server
# Run:    docker run -p 8080:8080 -v pb_data:/pb/pb_data \
#           -e OZ_LICENSE_PRIVATE_KEY="$(cat crates/kasirmu-core/oz-license-private.pem)" \
#           oz-pos/license-server
#
# Multi-stage build: compile the custom Go binary, then copy into a
# minimal runtime image. CGO is required by PocketBase's SQLite driver.

# ── Stage 1: Build ────────────────────────────────────────────────────
# Uses golang:1.27-alpine: go.mod requires go >= 1.26 (x/net v0.64.0), and
# 1.27.5 clears the stdlib CVE set fixed in 1.27.5.
# DOCKER-02: base images pinned to immutable digests (refreshed 2026-12-26
# from golang:1.25-alpine for the Wave 4 allowlist burn-down).
FROM golang:1.27-alpine@sha256:8a75a689dd0c842764e6df05ff6d8a06fd2c2824f3668352f747bef28e6b39fa AS builder

RUN apk add --no-cache gcc musl-dev

WORKDIR /src

# Cache dependencies first.
COPY go.mod go.sum ./
RUN go mod download

# Copy all source files (.dockerignore excludes test files).
COPY . .

RUN --mount=type=cache,target=/go/pkg/mod \
    --mount=type=cache,target=/root/.cache/go-build \
    CGO_ENABLED=1 go build -o /pb/pocketbase -ldflags="-s -w" .
# P8-4: Build standalone healthcheck binary (no curl dependency in runtime).
RUN --mount=type=cache,target=/go/pkg/mod \
    --mount=type=cache,target=/root/.cache/go-build \
    CGO_ENABLED=0 go build -o /pb/healthcheck -ldflags="-s -w" healthcheck.go

# ── Stage 2: Runtime ──────────────────────────────────────────────────
# alpine:3.22 multi-arch index digest; refreshed 2026-12-24 per DOCKER-02.
FROM alpine:3.22@sha256:49340b346798875b5592e5d420241f2f9cfba5f47e62ebb1446a1b34734e898f

# DOCKER-01: non-root runtime. su-exec is Alpine's gosu equivalent and is
# used by the entrypoint to drop from root (which only fixes volume
# ownership for pre-existing root-owned volumes) to the `pb` user before
# PocketBase serves HTTP — the same pattern ops/docker/Dockerfile.server uses with gosu.
# apk upgrade first: the pinned alpine:3.22 base ships busybox/libcrypto3
# builds with HIGH CVEs whose fixes are in the 3.22 repo but not yet in a
# rebuilt base image (Wave 4 Trivy re-audit, 2026-12-26).
# skipcq: DOK-DL3018 -- deliberate unpinned apk upgrade, see CVE rationale above; base image digest-pinned (DOCKER-02)
RUN apk upgrade --no-cache && apk add --no-cache ca-certificates tzdata su-exec

RUN addgroup -S pb && adduser -S -G pb -h /pb pb

RUN mkdir -p /pb/pb_data && chown -R pb:pb /pb
VOLUME ["/pb/pb_data"]

COPY --from=builder /pb/pocketbase /pb/pocketbase
COPY --from=builder /pb/healthcheck /pb/healthcheck
COPY docker-entrypoint.sh /pb/docker-entrypoint.sh
RUN chmod +x /pb/docker-entrypoint.sh

EXPOSE 8080

# P8-4: Use Go healthcheck binary instead of curl. Pings /api/health with
# 5s interval, 5s timeout, 3 retries before marking container unhealthy.
HEALTHCHECK --interval=5s --timeout=5s --retries=3 \
    CMD /pb/healthcheck http://localhost:8080/api/health || exit 1

# Explicit HTTP keeps the E2E healthcheck on plain http://localhost:8080.
# A positional value is treated as an AutoTLS domain by PocketBase v0.39.6.
# The entrypoint drops privileges to `pb` before starting PocketBase
# (DOCKER-01) so the server never serves HTTP as root.
ENTRYPOINT ["/pb/docker-entrypoint.sh"]
CMD ["/pb/pocketbase", "serve", "--http=0.0.0.0:8080"]
