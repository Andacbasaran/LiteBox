# Changelog

All notable changes to **LiteBox** will be documented in this file.

## [0.7.4] - 2026-12-13

### Added
- **Configurable Window Close Behavior (`×`) & Dock Hiding:** Choose what happens when closing the LiteBox window in **Settings → General**: **Hide to menu bar** (default — removes the Dock icon & indicator dot via `.accessory` activation policy while keeping the menu bar & Auto-Sleep alive), **Quit application**, or **Keep in Dock**, with automatic safeguards when the menu bar icon is disabled.
- **Start Hidden in Menu Bar (`startInBackground`):** Optional silent launch setting in **Settings → General** so LiteBox starts directly in the menu bar without opening the main window on login/launch.
- **Automatic Background Update Checker & Release Notes Popup:** Periodic background update checks (configurable `1h / 4h / 12h / Daily`, plus automatic wake checks) with a floating native macOS update popup displaying Markdown release notes, live install progress, **Install & Relaunch**, **Remind Me Later (24h)**, and **Skip This Version**.
- **Dock Context Menu & Menu Bar Settings Shortcut:** Right-click the Dock icon for quick project switching, **New Project…**, and **Stop All Services**, plus a direct Settings gear button in the Menu Bar popover.

### Improved
- **Full EN/TR Localization Coverage:** Localized all remaining hardcoded strings across `MenuBarView`, `SettingsView` (Updates & About tabs), and `UpdateManager`, and added a dynamic Quit tooltip warning when *Stop services on quit* will stop running projects.

## [0.7.3] - 2026-12-10

### Fixed
- **Keep Menu Bar App Running on Window Close:** Added `LiteBoxAppDelegate` (`applicationShouldTerminateAfterLastWindowClosed = false` and `applicationShouldHandleReopen`) so closing the main window with the red close button keeps `LiteBox.app` alive in the macOS menu bar with its live RAM indicator instead of terminating the app.

## [0.7.2] - 2026-12-10

### Fixed
- **macOS Menu Bar Live RAM Display:** Isolated the `MenuBarExtra` label into a dedicated `@ObservedObject` view (`MenuBarLabel`) and rendered the icon + live RAM readout (`0 MB` when idle) as a cached Retina template `NSImage`, ensuring macOS reliably displays the live memory usage in the top menu bar even when the main window is closed and running in the background.

## [0.7.1] - 2026-12-05

### Added
- **Global RAM Profiles (`eco` / `balanced` / `performance`):** Choose between Ultra-Low RAM (`eco`), Balanced (`balanced`, default), and Performance (`performance`) in **Settings → General → Power & Memory** or via `litebox settings --ram-profile <profile>`.
- **Default-Enabled MCP Auto-Installer (`litebox mcp install|uninstall|status`):** Automatically registers LiteBox's zero-idle-RAM stdio MCP server in detected AI coding clients (Claude Code, Claude Desktop, Cursor, Antigravity) on first launch, with a live toggle and connected-client summary in **Settings → Network & Docker**.

### Improved & Fixed
- **Deep Service RAM Optimization:** Tuned PHP workers (`2`/`4`/`8` by profile) + OPcache memory caps (`32M`/`64M`/`128M`), disabled OPcache for phpMyAdmin, added MySQL 8/9 low-RAM tuning (`table_definition_cache`, `temptable_max_ram`, `thread_cache_size`, MariaDB-safe), capped PostgreSQL background workers, applied Go `GOMEMLIMIT`/`GOGC` limits to MinIO & Mailpit, capped Meilisearch `--max-indexing-memory`, and reduced HTTP/TLS proxy thread stack size to `256 KB`.
- **Log Cleanup Fix:** Included `minio` and `meilisearch` in `litebox clear-logs --service all`.

## [0.7.0] - 2026-12-05

### Added
- **Zero-Password Wildcard `*.test` DNS (`litebox dns install`):** Built-in lightweight Rust UDP DNS responder (`127.0.0.1:15353`) paired with `/etc/resolver/test` + macOS LaunchDaemon so all `*.test` domains and subdomains resolve automatically with zero `/etc/hosts` editing or password prompts.
- **Automatic Subdomain & Worker Web Routing:** Automatically routes `mail.<domain>`, `pma.<domain>`, `s3.<domain>`, `search.<domain>`, and custom worker web domains over HTTP & HTTPS (including `*.<domain>` wildcard TLS SANs).
- **Native MinIO (S3) & Meilisearch Support:** Run isolated per-project MinIO S3 storage and Meilisearch full-text search engines natively via Homebrew, complete with `docker-compose.yml` import, `.env` snippets, port auto-fix, and macOS UI configuration.
- **Instant Database Snapshots (`litebox snapshot`):** Create, list, restore, and delete compressed `.sql.gz` database restore points per project directly from the CLI or macOS UI.
- **1-Click Public Share Tunnels (`litebox share`):** Expose any local project over a temporary public HTTPS URL via Cloudflare Quick Tunnel (`cloudflared`) with 1-click Start/Stop and Copy URL in the macOS UI.
- **Built-in Local MCP Server (`litebox mcp`):** Stdio JSON-RPC 2.0 MCP server giving AI coding agents (Cursor, Claude Code, Antigravity) native tools for project status, start/stop/restart, logs, port auto-fix, snapshots, share tunnels, and project-scoped PHP command execution.
- **Automatic CLI PHP Version Switcher (`litebox shell-init` / `litebox which-php`):** Zsh/Bash `chpwd` hook that automatically prepends the active project's configured Homebrew PHP version to `PATH`.
- **Command Palette (`⌘K`):** Native SwiftUI Command Palette in `LiteBox.app` for instant keyboard-driven navigation, project toggling, terminal/browser launch, and DB snapshots.
- **Optional CI Notarization Hook:** Added conditional `notarytool` signing/notarization support in `.github/workflows/release.yml` when Apple Developer secrets are configured.

### Improved & Fixed
- **Bilingual EN/TR Consistency & Docs Sync:** Localized remaining hardcoded Turkish UI strings and Rust proxy error messages, and updated `README.md` / `README.tr.md` architecture and CLI documentation.

## [0.6.8] - 2026-12-05

### Added
- **Local HTTPS / TLS (`.test` on Port 443):** Built-in `rustls` SNI/Host-aware TLS reverse proxy (`litebox tls status|install|uninstall`), automatic `mkcert` or local OpenSSL Root CA + Keychain trust setup, and 1-click Settings toggle.
- **Bilingual English & Turkish UI (EN / TR):** Added `Localization.swift` with automatic system language detection and a live Language picker in Settings → General.
- **Dual-Database Backup/Restore Selection (`--engine mysql|postgres`):** Choose between MySQL and PostgreSQL when dumping or importing `.sql` / `.sql.gz` files on projects running both engines.
- **Multi-Version Database Detection & PostgreSQL Config:** Lists all installed MySQL/MariaDB and PostgreSQL versions in Runtimes, plus PostgreSQL version & password support.
- **Real-Time Log Watching (`kqueue`):** Replaced 3-second polling in live log tailing with `DispatchSourceFileSystemObject` file watching.
- **Swift Unit Tests (`LiteBoxAppTests`) & Expanded CI/Release Matrix:** Added XCTest coverage for `UpdateManager` & JSON models, enforced `cargo clippy -- -D warnings` + `swift test` in CI, and added `x86_64` + `arm64` matrix builds with combined `SHA256SUMS.txt` in Releases.
- **Detailed Benchmark & Docker Capability Matrix:** Updated `README.md`, `README.tr.md`, and `website/index.html` with full Apple Silicon benchmarks and a transparent "What LiteBox Can vs. Cannot Do" guide.

### Improved & Fixed
- **Mandatory SHA256 & Rollback-Safe Auto-Updater:** Enforced `SHA256SUMS.txt` verification (fail-closed), streaming SHA256 hashing, architecture-matched `.zip` selection, and rollback-safe app swapping.
- **Command Timeouts & Overlap Guard:** Added configurable timeouts to `CoreBridge` and an in-flight guard on `AppState.refreshStatus()`.
- **Safe Default Network Binding:** Defaulted `allow_lan_access` to `false` (`127.0.0.1` only) and respected `bind_host()` in Port 80 / Port 443 LaunchDaemons.
- **Automatic Version Sync & Modular Core:** Derived `Info.plist` version directly from `Cargo.toml` / `$VERSION` in `build-app.sh` and split `core/src/services.rs` into `services/{mod,runtime,proxy,db_io}.rs`.

## [0.6.7] - 2026-12-05

### Changed
- **Zero-Config Team Onboarding Defaults:** Enabled Docker & Docker Compose CLI Compatibility Mode automatically on first launch and defaulted LAN network binding (`0.0.0.0`) to enabled (both remain toggleable in Settings `⌘,`).
- **1-Click `mysql@8.0` & `mysql@8.4` Install Links:** Added quick install links in Runtimes under Databases alongside PHP versions.

## [0.6.6] - 2026-12-05

### Added
- **Full Native Docker CLI Coverage:** Added native `docker run` (detached services & one-shot CLI tools), `rm`/`rmi`, `cp`, `stats`, `top`, `port`, `system df/prune`, `volume inspect`, and `compose config/rm` — plus `/usr/local/bin/docker` symlink support with automatic backup/restore so Finder `.command` (`#!/bin/bash`) scripts work seamlessly.
- **MySQL Bind-Mount Datadir & Multi-Version Support (`8.0` / `8.4` / `9.x` / MariaDB):** Automatically parses `docker-compose.yml` MySQL versions, host bind-mount data directories, and `MYSQL_ROOT_PASSWORD` / `PMA_PASSWORD` credentials.

### Improved & Fixed
- **3x–5x Faster PHP & MySQL:** Enabled PHP OPcache for CLI server (`opcache.enable_cli=1`, `revalidate_freq=0`), increased PHP concurrency to 8 workers, added MySQL `skip-name-resolve` (eliminating 5-second LAN reverse-DNS delays), and raised `max_connections` to 100.
- **phpMyAdmin & Backup Credential Sync:** Propagates `MYSQL_ROOT_PASSWORD` / `PMA_PASSWORD` automatically to phpMyAdmin, `db-dump`, and `db-import`.
- **Atomic Config Persistence:** Uses atomic temp-file + `rename` writes for `registry.json` and `settings.json` to prevent corruption under concurrent CLI/GUI writes.

## [0.6.5] - 2026-12-05

### Added
- **Native Docker & Docker Compose CLI Compatibility Mode (`docker-compat`):** One-click Settings toggle (`litebox docker-compat install`) makes `docker compose up/down/start/stop/restart/ps/logs/exec/run` and `docker ps/start/stop/restart/logs/exec/inspect/images/volume/network/version/info` run directly on LiteBox's Zero-VM native engine — built for AI coding agents (Cursor, Claude Code, Antigravity) and vibecoding workflows with zero Docker Desktop or OrbStack dependency.
- **System Diagnostics (`litebox doctor`) & Port Owner Detection:** Displays the exact process holding a conflicting port (e.g. `mysqld (PID 1234)`) right inside the macOS UI, plus a CLI health check for Homebrew, runtimes, Port 80 bridge, and Docker CLI compatibility.
- **Stop All Services on Quit Option:** Optional toggle in Settings (`⌘,`) to stop running services when quitting `LiteBox.app`.

### Fixed & Optimized
- **Eliminated Pipe Deadlock & Swift 6 Warnings in `CoreBridge`:** Reads `stdout` and `stderr` concurrently via a Sendable-safe locked buffer so large command outputs can never deadlock the macOS app.
- **PID Process-Name Verification:** Verifies that a recorded PID still belongs to its expected service binary (`php`, `mysqld`, `postgres`, `redis-server`, `mailpit`) before signaling, preventing stale-PID issues after reboots or crashes.
- **Port 80 Bridge Upgrade Detection:** Automatically detects outdated Port 80 LaunchDaemon configs missing `.test` routing support and offers a 1-click upgrade in Settings.
- **SSD Longevity & Battery Optimization:** Disabled MySQL binary logs (`skip-log-bin`), set `innodb_flush_log_at_trx_commit=2`, tuned Redis snapshots (`save 300 10`), cached `routes.json` by `mtime`, moved disk-size cache to `/tmp` (5-min TTL), and switched background UI polling to battery-friendly 20–45s intervals.

## [0.6.4] - 2026-12-05

### Added
- **Multi-Project `.test` Domains & Host-Aware Reverse Proxy:** Assign custom local domains (e.g. `shop.test`, `api.test`) per project, sync `/etc/hosts` in one click (`litebox sync-hosts`), and route multiple projects over Port 80 simultaneously via `~/.litebox/routes.json`.
- **Per-Project Background Workers:** Run and monitor custom background commands (Vite `npm run dev`, Laravel `queue:work`, schedulers, etc.) right inside LiteBox with live RAM telemetry and per-worker logs.
- **PHP Xdebug Toggle, Custom `php.ini` Overrides & Loaded Extensions View:** Enable/disable `xdebug.mode=debug` per project, supply custom `-d` INI directives, and inspect loaded PHP extensions in Runtimes.
- **Framework Quick Actions:** 1-click actions in Project Detail for Laravel (`Migrate`, `Cache Clear`, `Tinker`), CodeIgniter (`Spark Migrate`, `Cache Clear`), WordPress (`WP Admin`), and Symfony (`Cache Clear`).
- **Streaming `.sql` & Compressed `.sql.gz` Backup/Restore:** Streams `mysqldump`/`pg_dump` directly to disk (or through `gzip`) with zero RAM buffering, and supports importing `.sql.gz` archives.
- **Network Security Toggle (`127.0.0.1` Default + Optional LAN Access):** Binds PHP, MySQL, and Redis to `127.0.0.1` by default (with Redis `protected-mode yes`) for safe use on shared Wi-Fi, with an optional Settings toggle (`litebox settings --allow-lan true`) for LAN access.
- **Auto-Updater SHA256 Verification:** Verifies downloaded GitHub Release `.zip` packages against `SHA256SUMS.txt` using CryptoKit before swapping `LiteBox.app`.

### Improved
- **Accurate Multi-Worker RAM Telemetry:** `ProcessSnapshot` now aggregates RSS and CPU across parent PIDs and all forked child processes (such as `PHP_CLI_SERVER_WORKERS=4` workers).
- **Log Rotation & Memory-Safe Tail:** Automatically rotates logs exceeding 10 MB and reads only the trailing 64 KB when tailing logs.
- **True Idle Auto-Sleep:** Measures inactivity from the latest log modification time rather than process start time.
- **CI/CD & Test Coverage:** Added unit tests for compose parsing, HTTP Host routing, log tailing, and child-process RAM aggregation; enabled `cargo test` & `cargo clippy` in CI and tag-triggered releases.

## [0.6.3] - 2026-12-05

### Added
- **Passwordless Port 80 Mode (`com.abasaran.litebox.port80`):** Installs a tiny one-time macOS LaunchDaemon bridge (`/usr/local/libexec/litebox-proxy`) on first Port 80 launch (or via Settings `⌘,` / `litebox port80-helper install`). After that single approval, starting, stopping, and restarting Port 80 projects never prompts for your macOS password again.

## [0.6.2] - 2026-12-05

### Added
- **Live Interactive Migration Progress UI:** Streams real-time progress events from the Rust migration engine (`PROGRESS|step` & `PROGRESS|detail`) into the macOS Migration Sheet with a 4-step checklist, linear progress bar, live elapsed timer, and auto-scrolling activity feed showing database dump sizes, port-release checks, and service startup status.

## [0.6.1] - 2026-12-05

### Fixed
- **Privileged Port (<1024) macOS TCC Fix (`litebox proxy`):** Runs PHP as the normal user on an unprivileged internal port behind a tiny built-in Rust TCP forwarder, eliminating macOS `Operation not permitted` errors on `~/Desktop` and `~/Documents`.
- **Clean Multi-Worker Process Group Shutdown:** Sends `SIGTERM` / `SIGKILL` to the entire process group so `PHP_CLI_SERVER_WORKERS=4` worker children release ports immediately on stop/restart.
- **Docker/OrbStack-Compatible Network Binding & MySQL Defaults:** Binds PHP, MySQL, and Redis on `0.0.0.0`, syncs `MYSQL_ROOT_PASSWORD` to `'root'@'%'` & `'root'@'127.0.0.1'` while connecting phpMyAdmin passwordlessly over the local Unix socket, and sets `sql_mode=NO_ENGINE_SUBSTITUTION` for MySQL 9.x compatibility.
- **Full User-Database Migration:** Queries `SHOW DATABASES` (excluding `mysql`, `information_schema`, `performance_schema`, `sys`) with Bitnami & MariaDB fallbacks so all user databases migrate cleanly without overwriting MySQL 9.x system tables.
- **Automatic Linux Container Writable-Path Compatibility:** Detects hardcoded Linux `/var/log/...` or `/tmp/...` `$writableDirectory` paths in PHP framework configs (such as CodeIgniter 4 `app/Config/Paths.php`) and provisions them automatically on macOS.

## [0.6.0] - 2026-12-05

### Added
- **1-Click SQL Backup & Restore (`db-dump` / `db-import`):** Export and import `.sql` backups for MySQL and PostgreSQL directly from the macOS app or CLI.
- **Auto-Fix Port Conflicts (`fix-ports`):** Automatically detects and resolves conflicting ports for stopped services in one click.
- **Overview Dashboard (`Genel Bakış`):** Dedicated workspace overview showing total RAM, SSD usage, live Swift Charts memory area graph, VM status, and all active ports at a glance.
- **Live Log Search & Auto-Refresh:** Filter logs by keyword, toggle live tail auto-refresh, and copy filtered logs in one click.
- **Automatic Framework Detection:** Detects Laravel, WordPress, Symfony, and Composer projects and displays clean flat badges.

### Changed
- **Single-Pass Process Telemetry (`ProcessSnapshot`):** Replaced per-service `/bin/ps` spawning with a single `/bin/ps` pass for all projects and host VM metrics, plus instant `TcpListener` port conflict checks.
- **Multi-Worker PHP Server (`PHP_CLI_SERVER_WORKERS=4`):** Enables concurrent request handling for static assets and AJAX/API calls, plus subdirectory index support in `router.php` and privileged-port `SIGKILL` fallback.
- **Modern Flat macOS UI Redesign:** Crisp flat cards with 1px hairline borders, sidebar project search with hover Start/Stop buttons, tabbed project detail view, and clickable Menu Bar rows with quick browser launch.
- **Modern Flat Website Redesign:** High-contrast flat UI with interactive live-RAM macOS preview, accessible workflow tabs, responsive comparison table, 2-state light/dark theme toggle, and full TR/EN localization.

## [0.5.3] - 2026-12-03

### Fixed
- **Preserve PHP Extensions (`-d` instead of `-c`):** Stopped overriding Homebrew's `php.ini` with `-c` so PECL extensions (`redis`, `imagick`, `xdebug`, etc.) always stay loaded.
- **Nginx-Compatible PHP Router (`router.php`):** Automatically generates a clean front-controller router (`try_files $uri $uri/ /index.php`) when `index.php` exists.
- **Homebrew 5 Non-Interactive Installs:** Passes `HOMEBREW_NO_ASK=1` and `--yes` to `brew install` so 1-click installs never hang on `[y/n]`.
- **Auto-Install Missing Redis on Migration:** Automatically installs `redis` via Homebrew if a migrated Docker/OrbStack project requires it.

## [0.5.0] - 2026-12-02

### Added
- **Live Docker Desktop & OrbStack Migration (`scan-docker` / `migrate-docker`):** Scans all running containers from Docker or OrbStack, detects host paths, PHP/MySQL/PostgreSQL/Redis/Mailpit services and ports (auto-remapping privileged `<1024` ports), optionally dumps & imports live MySQL/PostgreSQL databases (`mysqldump`/`pg_dump`), gracefully quits Docker Desktop / OrbStack to free RAM & ports, and launches everything natively in LiteBox.

## [0.4.0] - 2026-12-02

### Added
- **In-App Auto-Updater (`UpdateManager`):** Automatically checks GitHub Releases for newer versions on launch (configurable in Settings `⌘,`) or manually via `LiteBox → Güncellemeleri Denetle…`. Downloads the new macOS bundle, swaps `LiteBox.app` safely, and relaunches in one click.
- **Homebrew Cask Support:** Official tap at `andacbasaran/tap/litebox` installing both `LiteBox.app` and the global `litebox` CLI.

## [0.3.0] - 2026-12-02

### Changed
- **Apple macOS HIG Redesign:** Unified toolbar, System Settings–style grouped forms, rounded SF Symbol icon tiles, native macOS circular `Gauge` metrics, live `Charts` memory timeline, HUD toast banners, and native `Settings` (`⌘,`) window with Launch at Login (`SMAppService`).
- **Custom macOS App Icon:** Added squircle emerald + isometric cube `AppIcon.icns` following the macOS icon grid.
- **Apple-style Bilingual Website:** Adaptive light & dark mode (`color-scheme: light dark`), frosted-glass sticky navigation, interactive macOS window showcase, Bento Grid feature cards, and Docker Desktop / OrbStack / LiteBox comparison table.

## [0.2.0] - 2026-12-02

### Added
- **1-Click `docker-compose.yml` Importer:** Parses `docker-compose.yml` / `compose.yaml` to automatically configure PHP, MySQL, PostgreSQL, Redis, and Mailpit with automatic port-conflict resolution.
- **PostgreSQL & Mailpit Support:** Low-RAM PostgreSQL (`shared_buffers=32MB`) with isolated SSD datadir + Mailpit local SMTP/Web UI catcher.
- **Auto-Database Creation:** Automatically runs `CREATE DATABASE IF NOT EXISTS` on MySQL and `createdb` on PostgreSQL when starting a project.
- **Live Docker Desktop / OrbStack RAM Monitor:** Measures real-time RAM used by running VM runtimes on macOS right inside LiteBox.
- **Auto-Sleep (Scale-to-Zero):** Automatically stops idle projects after 15/30/60 minutes to drop RAM back to 0 MB.
- **Developer Comforts:** Edit existing projects, Port Conflict Guard, 1-click `.env` snippet copy, and 1-click Terminal launchers (Project Shell, MySQL CLI, PostgreSQL `psql`, Redis CLI).

## [0.1.0] - 2026-12-02

### Added
- **Rust Core Engine (`litebox` CLI):**
  - Per-project SSD-isolated storage (`~/.litebox/projects/<id>`) for MySQL datadir, Redis RDB, PHP config, PIDs, and logs.
  - Ultra-low-RAM MySQL tuning (`performance_schema=OFF`, `mysqlx=0`, configurable `innodb_buffer_pool_size`).
  - Redis configuration with `maxmemory` caps and automatic SSD `dump.rdb` persistence.
  - Multi-version Homebrew PHP detection (`php`, `php@8.4`, `php@8.3`, `php@8.2`, etc.) and one-click `brew install`.
  - Live RSS RAM, CPU %, uptime, and SSD disk usage telemetry.
  - JSON output mode (`--json`) for desktop/GUI integration.
- **Native SwiftUI macOS App (`LiteBox.app`):**
  - macOS Menu Bar app with live RAM badge and instant Start/Stop per project.
  - Main dashboard with live RAM/SSD cards, per-service controls, connection string copy, and live log viewer.
  - Homebrew Runtimes manager with one-click installation for missing services.
- **Build & Packaging:**
  - Single-command `.app` bundle builder (`scripts/build-app.sh`).
- **Website & CI:**
  - Bilingual (TR/EN) landing page deployed via GitHub Pages.
  - GitHub Actions CI for Rust + SwiftUI verification.
