# LiteBox

**Zero-VM, ultra-low-RAM native macOS alternative to Docker Desktop & OrbStack for PHP, MySQL, PostgreSQL, Redis, Mailpit, and phpMyAdmin.**

[Türkçe Dokümantasyon](README.tr.md) · [Live Website](https://litebox.andacbasaran.com/) · [GitHub Releases](https://github.com/Andacbasaran/LiteBox/releases/latest) · [Changelog](CHANGELOG.md)

<p align="center">
  <img src="assets/ui-dashboard-en.svg" alt="LiteBox macOS Native SwiftUI Dashboard" width="100%" />
</p>

---

## Why LiteBox?

On macOS, Docker Desktop runs a persistent Linux virtual machine that routinely reserves **2–6 GB of RAM** even when idle. If your daily stack is **PHP, MySQL, PostgreSQL, Redis, Mailpit, and phpMyAdmin**, you don't need a Linux VM eating your Mac's memory and battery.

**LiteBox** combines a tiny **Rust core engine** (`litebox` CLI) with a **Native SwiftUI macOS App + Menu Bar** to run Homebrew binaries in **per-project SSD-isolated directories** (`~/.litebox/projects/<project>`) — leaving **zero extra files** (`litebox.toml`, backups, etc.) in your project's git repository:

| Metric (Apple Silicon M-series, macOS 14/15) | Docker Desktop (macOS) | OrbStack | LiteBox (Native Rust + SwiftUI) |
|---|---|---|---|
| **Idle RAM (all projects stopped)** | 2,000 – 4,000+ MB (Linux VM) | 300 – 800 MB | **0 MB** |
| **Active RAM (PHP + MySQL 8 + Redis)** | 3,000 – 6,000+ MB | 800 – 1,500 MB | **~150 – 220 MB** |
| **Cold start (from stopped)** | 15 – 40s (VM boot) | 2 – 4s | **< 1 second** |
| **Warm project restart** | 4 – 10s | 1.5 – 3s | **~0.4 seconds** |
| **File I/O (Laravel/Composer bind mount)** | Slow (VirtioFS / gRPC-FUSE overhead) | Fast (custom FS) | **Native APFS (0% overhead)** |
| **PHP Concurrency & Caching** | Container-dependent | Container-dependent | **8-worker PHP + OPcache CLI** |
| **Local `.test` HTTP & HTTPS (TLS)** | Manual Traefik/Nginx + certs | Built-in | **Built-in Port 80 + Port 443 (`rustls` + `mkcert`/CA)** |
| **Data isolation** | Virtual disk image (`.raw`) | Linux VM volume | **Per-project SSD folders** (`~/.litebox`) |
| **App size & UI overhead** | ~600 MB (Electron ~250 MB RAM) | ~180 MB (Native) | **~3 MB (Native SwiftUI ~20 MB RAM)** |

---

## LiteBox vs. Full Docker: What Can & Cannot Be Done?

LiteBox is **not** a Linux VM or OCI container runtime — it is a purpose-built native macOS engine for web & database stacks. Here is an honest breakdown so you know when LiteBox replaces Docker completely and when you still need Docker/OrbStack:

### ✅ What LiteBox CAN Do (Zero VM)
- **Web & Database Stacks:** Run **PHP (8.1–8.4)**, **MySQL (8.0 / 8.4 / 9.x / MariaDB)**, **PostgreSQL (14–17)**, **Redis**, **Mailpit**, **phpMyAdmin**, **MinIO (S3)**, and **Meilisearch** natively via Homebrew with per-project data & port isolation.
- **Zero-Password Wildcard `*.test` DNS & Subdomain HTTPS:** Built-in UDP DNS responder (`/etc/resolver/test`) + `rustls` SNI/Host-aware TLS reverse proxy (`https://myapp.test`, `https://mail.myapp.test`, `https://pma.myapp.test`, `https://s3.myapp.test`, `https://search.myapp.test`, and custom worker domains).
- **AI Coding Agents (MCP Server + Docker CLI Compat):** Run `litebox mcp` as a local stdio MCP server for Cursor, Claude Code, and Antigravity, alongside drop-in `~/.litebox/bin/docker` & `docker-compose` shims.
- **Instant DB Snapshots, Public Share Tunnels & Auto CLI PHP Switching:** Create/restore compressed `.sql.gz` snapshots (`litebox snapshot`), share local apps over temporary Cloudflare Quick Tunnel HTTPS URLs (`litebox share start`), and auto-switch CLI PHP versions per project (`eval "$(litebox shell-init)"`).

### ❌ What LiteBox CANNOT Do (Requires Docker Desktop / OrbStack / Colima)
- **Custom `Dockerfile` Builds & Image Publishing:** `docker build`, `docker push`, multi-stage Linux image builds, and OCI registry workflows.
- **Arbitrary Linux Containers & Non-Web Services:** Running Linux-only binaries or containerized services not natively managed by LiteBox (e.g., Kafka, Elasticsearch, MongoDB, RabbitMQ, Go/Rust/Python Linux containers, GPU/CUDA workloads).
- **Linux Kernel Isolation & Emulation:** Linux namespaces, cgroups, `iptables`/custom overlay networks, or `linux/amd64` emulation via Rosetta/QEMU.
- **Orchestration:** Kubernetes (`kind`, `k3d`, `minikube`), Docker Swarm, or production container parity testing against a specific Linux distro (e.g., Alpine/Debian `musl`/`glibc` quirks).

> **Rule of thumb:** If your daily work is **PHP / Laravel / CodeIgniter / WordPress / Symfony + MySQL / PostgreSQL / Redis + Node/Vite workers**, LiteBox replaces Docker Desktop at ~5% of the RAM. If you build/ship Linux container images or run custom Linux microservices, keep OrbStack or Colima alongside LiteBox.

---

## Zero-Friction Docker / OrbStack Migration

Switch from Docker Desktop or OrbStack without port collisions, broken `.env` hostnames, or manual SQL dumps:

<p align="center">
  <img src="assets/migration-architecture-en.svg" alt="Docker and OrbStack to LiteBox 4-Step Migration Pipeline" width="100%" />
</p>

<p align="center">
  <img src="assets/ui-migration-wizard-en.svg" alt="LiteBox Live Docker and OrbStack Migration Wizard" width="100%" />
</p>

- **Exact Port Preservation & Collision Prevention:** Correctly pairs `nginx` + `php-fpm` containers without overwriting host ports (including port `80`), reserves existing LiteBox ports, and only remaps genuine conflicts.
- **Port-Release Polling:** After shutting down Docker / OrbStack, LiteBox actively waits until all required TCP ports are genuinely free on `127.0.0.1` before starting native services.
- **Automatic `.env` Rewrite + Credential Sync:** Rewrites container DNS names (`DB_HOST=mysql`, `REDIS_HOST=redis`, `MAIL_HOST=mailpit`) to `127.0.0.1` with the migrated ports (backing up the original under `~/.litebox/projects/<id>/env.docker.bak`), and syncs `MYSQL_USER` / `MYSQL_PASSWORD` directly into LiteBox MySQL.
- **Zero Repo Pollution:** Never creates `litebox.toml` or `.litebox` files inside your project directories.

---

## Features

- **Native SwiftUI App & Menu Bar (EN / TR):** Overview dashboard, sidebar project search with quick Start/Stop hover buttons, live Swift Charts memory graph, tabbed project detail view, bilingual English/Turkish UI, and optional Menu Bar icon.
- **High-Performance Rust Core (`litebox`):** Single-pass `/bin/ps` telemetry, 30-second cached SSD size tracking, instant `TcpListener` port conflict checks, `kqueue` real-time log watching, and graceful `SIGTERM` shutdown.
- **8-Worker PHP + OPcache & PECL Extensions:** Runs PHP with `PHP_CLI_SERVER_WORKERS=8`, `opcache.enable_cli=1`, an Nginx-compatible `router.php`, and preserves Homebrew's `php.ini` + PECL extensions (`redis`, `imagick`, `xdebug`, etc.).
- **Local HTTPS / TLS (`.test` on Port 443):** Built-in `rustls` SNI/Host-aware TLS reverse proxy (`litebox tls install`) with `mkcert` or automatic local OpenSSL CA generation.
- **1-Click SQL Backup/Restore & Auto-Fix Ports:** Streaming `.sql` / `.sql.gz` dump & import for MySQL/PostgreSQL (`litebox db-dump --engine mysql|postgres`) and 1-click port conflict resolution (`litebox fix-ports`).
- **Safe Network Defaults:** Services bind to `127.0.0.1` by default (safe on public Wi-Fi), with an optional LAN (`0.0.0.0`) toggle in Settings.

---

## Quick Start

### Install via Homebrew (Recommended)

```bash
brew install --cask andacbasaran/tap/litebox
```

This installs both **`LiteBox.app`** (in `/Applications`) and the **`litebox`** CLI in your `PATH`.

> **Note on macOS Gatekeeper:** LiteBox is currently open-source and ad-hoc signed. If macOS displays a Gatekeeper warning on first launch, run:
> ```bash
> xattr -dr com.apple.quarantine /Applications/LiteBox.app
> ```

### CLI Usage

```bash
# Scan and migrate live Docker / OrbStack containers
litebox scan-docker
litebox migrate-docker --migrate-db true --update-env true --stop-vm true --start-after true

# Or import an existing docker-compose.yml project
litebox import-compose ~/Projects/myapp

# Start, inspect, backup DB, and stop
litebox up myapp
litebox status
litebox db-dump myapp --out backup.sql
litebox db-import myapp --file backup.sql
litebox fix-ports myapp
litebox down myapp
```

### Build from Source

- macOS 14+ (Apple Silicon or Intel), [Homebrew](https://brew.sh), Rust (`cargo`), and Xcode Command Line Tools (`swift`).

```bash
git clone https://github.com/Andacbasaran/LiteBox.git
cd LiteBox
chmod +x scripts/build-app.sh
./scripts/build-app.sh
open dist/LiteBox.app
```

---

## Architecture

```text
LiteBox/
├── core/                  # Rust engine & CLI (`litebox`)
│   └── src/
│       ├── main.rs        # CLI + JSON API
│       ├── config.rs      # Central registry (~/.litebox/registry.json)
│       ├── compose.rs     # docker-compose.yml parser
│       ├── docker_import.rs # Live Docker / OrbStack migration & .env sync
│       ├── docker_compat.rs # Native docker & docker-compose CLI shim
│       ├── mcp.rs         # Local stdio MCP server (`litebox mcp`)
│       ├── detect.rs      # Homebrew binary discovery & 1-click install
│       ├── metrics.rs     # Single-pass RSS/CPU/VM telemetry & cached SSD metrics
│       └── services/
│           ├── mod.rs     # Lifecycle, status, auto-sleep, port auto-fix, logs
│           ├── runtime.rs # PHP (8-worker), MySQL, Postgres, Redis, Mailpit, phpMyAdmin, MinIO, Meilisearch
│           ├── proxy.rs   # Port 80/443 Host-aware HTTP & rustls TLS reverse proxy
│           ├── dns.rs     # Zero-password wildcard *.test UDP DNS responder
│           ├── db_io.rs   # Streaming .sql / .sql.gz dump & import
│           ├── snapshots.rs # Instant compressed DB snapshots
│           └── share.rs   # 1-click Cloudflare Quick Tunnel sharing
├── macos/                 # Native SwiftUI macOS App + Menu Bar
├── assets/                # UI & migration architecture visuals
├── scripts/build-app.sh   # Packages & strips dist/LiteBox.app
└── website/               # Modern flat landing page (Cloudflare Worker)
```

---

## License

MIT © 2026 [Andaç Başaran](https://github.com/Andacbasaran)
