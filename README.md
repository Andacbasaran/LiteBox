# LiteBox

**Zero-VM, ultra-low-RAM native macOS alternative to Docker Desktop for PHP, MySQL, and Redis.**

[Türkçe Dokümantasyon](README.tr.md) · [Live Website](https://litebox.andacbasaran.com/) · [Download macOS (.dmg)](https://github.com/Andacbasaran/LiteBox/releases/latest) · [Changelog](CHANGELOG.md)

---

## Why LiteBox?

On macOS, Docker Desktop runs a persistent Linux virtual machine that routinely reserves **2–6 GB of RAM** even when idle. If your daily stack is **PHP, MySQL, and Redis**, you don't need a Linux VM eating your Mac's memory and battery.

**LiteBox** combines a tiny **Rust core engine** (`litebox` CLI) with a **Native SwiftUI macOS App + Menu Bar** to run Homebrew binaries in **per-project SSD-isolated directories** (`~/.litebox/projects/<project>`) with aggressive low-RAM dev tuning:

| Metric | Docker Desktop (macOS) | LiteBox (Native Rust + SwiftUI) |
|---|---|---|
| **Idle RAM (stopped)** | 2,000 – 4,000+ MB (VM) | **0 MB** |
| **PHP + MySQL active** | 3,000 – 6,000+ MB | **~150 – 220 MB** |
| **Startup time** | 15 – 40s (VM boot) | **< 1 second** |
| **Data isolation** | Virtual disk image (`.raw`) | **Per-project SSD folders** (`~/.litebox`) |
| **UI overhead** | Electron (~250 MB) | **Native SwiftUI (~20 MB)** |

---

## Features

- **Native macOS App & Menu Bar:** Live RAM indicator in the menu bar, instant Start/Stop per project, per-service controls, connection string copy, and live log viewer.
- **Rust Core Engine (`litebox`):** Zero-daemon CLI with `--json` output, live RSS RAM / CPU / SSD telemetry, and clean graceful shutdown (`SIGTERM` so MySQL & Redis flush safely to SSD).
- **Per-Project SSD Isolation:** Every project gets its own `my.cnf`, MySQL `datadir`, Redis `dump.rdb`, `php.ini`, `pids/`, and `logs/` — projects never collide.
- **Ultra-Low-RAM MySQL Tuning:** Automatically disables `performance_schema` and `mysqlx` (`mysqlx=0`) and caps `innodb_buffer_pool_size` (32M / 64M / 128M), saving hundreds of MBs per instance.
- **Multi-Version PHP & 1-Click Homebrew Installer:** Automatically discovers installed `php` and `php@8.x` Homebrew versions, and lets you install missing services (like Redis) with one click.

---

## Quick Start

### Install via Homebrew (Recommended)

```bash
brew install --cask --no-quarantine andacbasaran/tap/litebox
```

This installs both **`LiteBox.app`** (in `/Applications`) and the **`litebox`** CLI in your `PATH`, with no macOS Gatekeeper warning.

### Requirements (Build from Source)
- macOS 14+ (Apple Silicon or Intel)
- [Homebrew](https://brew.sh) (`php`, `mysql`, `redis` — LiteBox can install missing ones for you)
- Rust (`cargo`) & Xcode Command Line Tools (`swift`) to build from source

### Build & Run `LiteBox.app`

```bash
git clone https://github.com/Andacbasaran/LiteBox.git
cd LiteBox
chmod +x scripts/build-app.sh
./scripts/build-app.sh
open dist/LiteBox.app
```

### CLI Usage (Optional)

LiteBox also works directly from the terminal, just like `docker compose`:

```bash
# Detect installed PHP versions, MySQL, and Redis
./core/target/release/litebox detect

# Register a project
./core/target/release/litebox add \
  --name myapp \
  --path ~/Projects/myapp \
  --php true --php-port 8000 \
  --mysql true --mysql-port 3306 --mysql-buffer-pool 64M \
  --redis true --redis-port 6379 --redis-maxmemory 32mb

# Start / inspect / stop
./core/target/release/litebox up myapp
./core/target/release/litebox status
./core/target/release/litebox logs myapp --service mysql
./core/target/release/litebox down myapp
```

---

## Architecture

```text
LiteBox/
├── core/                  # Rust engine & CLI (`litebox`)
│   └── src/
│       ├── main.rs        # CLI + JSON API
│       ├── config.rs      # Registry (~/.litebox/registry.json) & litebox.toml
│       ├── detect.rs      # Homebrew binary discovery & 1-click install
│       ├── services.rs    # PHP, low-RAM MySQL, and Redis lifecycle
│       └── metrics.rs     # Live RSS RAM, CPU %, and SSD disk usage
├── macos/                 # Native SwiftUI macOS App + Menu Bar
├── scripts/build-app.sh   # Packages dist/LiteBox.app
└── website/               # Landing page (GitHub Pages)
```

---

## License

MIT © 2026 [Andaç Başaran](https://github.com/Andacbasaran)
