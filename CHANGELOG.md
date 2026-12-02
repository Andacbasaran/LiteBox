# Changelog

All notable changes to **LiteBox** will be documented in this file.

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
