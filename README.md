# LiteBox

**Zero-VM, ultra-low-RAM native macOS alternative to Docker Desktop & OrbStack for PHP, MySQL, PostgreSQL, Redis, Mailpit, and phpMyAdmin.**

[Türkçe Dokümantasyon](README.tr.md) · [Live Website](https://litebox.andacbasaran.com/) · [Download macOS (.dmg)](https://github.com/Andacbasaran/LiteBox/releases/latest) · [Changelog](CHANGELOG.md)

<p align="center">
  <img src="assets/ui-dashboard-en.svg" alt="LiteBox macOS Native SwiftUI Dashboard" width="100%" />
</p>

---

## Why LiteBox?

On macOS, Docker Desktop runs a persistent Linux virtual machine that routinely reserves **2–6 GB of RAM** even when idle. If your daily stack is **PHP, MySQL, PostgreSQL, Redis, Mailpit, and phpMyAdmin**, you don't need a Linux VM eating your Mac's memory and battery.

**LiteBox** combines a tiny **Rust core engine** (`litebox` CLI) with a **Native SwiftUI macOS App + Menu Bar** to run Homebrew binaries in **per-project SSD-isolated directories** (`~/.litebox/projects/<project>`) — leaving **zero extra files** (`litebox.toml`, backups, etc.) in your project's git repository:

| Metric | Docker Desktop (macOS) | OrbStack | LiteBox (Native Rust + SwiftUI) |
|---|---|---|---|
| **Idle RAM (stopped)** | 2,000 – 4,000+ MB (VM) | 300 – 800 MB | **0 MB** |
| **PHP + MySQL active** | 3,000 – 6,000+ MB | 800 – 1,500 MB | **~150 – 220 MB** |
| **Startup time** | 15 – 40s (VM boot) | 2 – 4s | **< 1 second** |
| **Data isolation** | Virtual disk image (`.raw`) | Linux VM volume | **Per-project SSD folders** (`~/.litebox`) |
| **UI overhead** | Electron (~250 MB) | Native | **Native SwiftUI (~20 MB)** |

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

- **Native SwiftUI App & Menu Bar:** Overview dashboard, sidebar project search with quick Start/Stop hover buttons, live Swift Charts memory graph, tabbed project detail view, and clickable Menu Bar controls.
- **High-Performance Rust Core (`litebox`):** Single-pass `/bin/ps` telemetry, 30-second cached SSD size tracking, instant `TcpListener` port conflict checks, and graceful `SIGTERM` shutdown.
- **Multi-Worker PHP & PECL Extensions:** Runs PHP with `PHP_CLI_SERVER_WORKERS=4`, an Nginx-compatible `router.php`, and preserves Homebrew's `php.ini` + PECL extensions (`redis`, `imagick`, etc.).
- **1-Click SQL Backup/Restore & Auto-Fix Ports:** Dump or import `.sql` files for MySQL/PostgreSQL (`litebox db-dump` / `litebox db-import`) and resolve port conflicts (`litebox fix-ports`) from the GUI or CLI.
- **Live Log Search & Auto-Refresh:** Filter service logs by keyword, toggle live tailing, or copy logs in one click.

---

## Quick Start

### Install via Homebrew (Recommended)

```bash
brew install --cask andacbasaran/tap/litebox
```

This installs both **`LiteBox.app`** (in `/Applications`) and the **`litebox`** CLI in your `PATH`, with no macOS Gatekeeper warning.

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
│       ├── detect.rs      # Homebrew binary discovery & 1-click install
│       ├── services.rs    # PHP (4-worker), MySQL, Postgres, Redis, Mailpit, phpMyAdmin
│       └── metrics.rs     # Single-pass RSS/CPU/VM telemetry & cached SSD metrics
├── macos/                 # Native SwiftUI macOS App + Menu Bar
├── assets/                # UI & migration architecture visuals
├── scripts/build-app.sh   # Packages & strips dist/LiteBox.app
└── website/               # Modern flat landing page (Cloudflare Worker)
```

---

## License

MIT © 2026 [Andaç Başaran](https://github.com/Andacbasaran)
