mod compose;
mod config;
mod detect;
mod docker_compat;
mod docker_import;
mod mcp;
mod metrics;
mod services;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};
use config::{
    add_or_update_project, find_project, generate_env_snippet, load_registry, load_settings,
    normalize_domain, remove_project, save_settings, slugify, MailpitConfig, MeilisearchConfig,
    MinioConfig, MysqlConfig, PhpConfig, PhpMyAdminConfig, PostgresConfig, ProjectConfig,
    RedisConfig, WorkerConfig,
};
use serde_json::json;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "litebox",
    version,
    about = "Ultra-lightweight native macOS Docker alternative (PHP, MySQL, PostgreSQL, Redis, Mailpit)"
)]
struct Cli {
    /// Emit machine-readable JSON output
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Args)]
struct AddArgs {
    #[arg(long)]
    name: String,
    #[arg(long)]
    path: String,
    #[arg(long, default_value = "")]
    id: String,
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    php: bool,
    #[arg(long, default_value = "auto")]
    php_version: String,
    #[arg(long, default_value_t = 8000)]
    php_port: u16,
    #[arg(long, default_value = "128M")]
    php_memory: String,
    #[arg(long)]
    docroot: Option<String>,
    #[arg(long)]
    domain: Option<String>,
    #[arg(long, default_value_t = false, action = clap::ArgAction::Set)]
    php_xdebug: bool,
    #[arg(long)]
    php_custom_ini: Option<String>,
    #[arg(long)]
    workers_json: Option<String>,
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    mysql: bool,
    #[arg(long, default_value_t = 3306)]
    mysql_port: u16,
    #[arg(long, default_value = "64M")]
    mysql_buffer_pool: String,
    #[arg(long, default_value = "app")]
    mysql_db: String,
    #[arg(long, default_value_t = false, action = clap::ArgAction::Set)]
    postgres: bool,
    #[arg(long, default_value_t = 5432)]
    postgres_port: u16,
    #[arg(long, default_value = "32MB")]
    postgres_shared_buffers: String,
    #[arg(long, default_value = "app")]
    postgres_db: String,
    #[arg(long, default_value = "postgres")]
    postgres_user: String,
    #[arg(long)]
    postgres_version: Option<String>,
    #[arg(long)]
    postgres_password: Option<String>,
    #[arg(long, default_value_t = false, action = clap::ArgAction::Set)]
    redis: bool,
    #[arg(long, default_value_t = 6379)]
    redis_port: u16,
    #[arg(long, default_value = "32mb")]
    redis_maxmemory: String,
    #[arg(long, default_value_t = false, action = clap::ArgAction::Set)]
    mailpit: bool,
    #[arg(long, default_value_t = 1025)]
    mailpit_smtp_port: u16,
    #[arg(long, default_value_t = 8025)]
    mailpit_ui_port: u16,
    #[arg(long, default_value_t = false, action = clap::ArgAction::Set)]
    phpmyadmin: bool,
    #[arg(long, default_value_t = 8080)]
    phpmyadmin_port: u16,
    #[arg(long, default_value_t = false, action = clap::ArgAction::Set)]
    minio: bool,
    #[arg(long, default_value_t = 9000)]
    minio_port: u16,
    #[arg(long, default_value_t = 9001)]
    minio_console_port: u16,
    #[arg(long, default_value = "minioadmin")]
    minio_access_key: String,
    #[arg(long, default_value = "minioadmin")]
    minio_secret_key: String,
    #[arg(long, default_value_t = false, action = clap::ArgAction::Set)]
    meilisearch: bool,
    #[arg(long, default_value_t = 7700)]
    meilisearch_port: u16,
    #[arg(long)]
    meilisearch_master_key: Option<String>,
    #[arg(long, default_value_t = 0)]
    auto_sleep: u32,
}

#[derive(Subcommand)]
enum Commands {
    /// Detect installed Homebrew binaries (PHP versions, MySQL, PostgreSQL, Redis, Mailpit)
    Detect,

    /// Install a missing service via Homebrew
    Install { formula: String },

    /// List all projects with live RAM, SSD, and Docker/OrbStack VM usage
    Status {
        /// Optional project id or name
        project: Option<String>,
    },

    /// Import a project directly from docker-compose.yml / compose.yaml
    ImportCompose {
        /// Path to project directory or docker-compose.yml file
        path: String,
    },

    /// Scan running Docker Desktop / OrbStack containers for 1-click migration
    ScanDocker {
        #[arg(long, default_value_t = false)]
        all: bool,
    },

    /// Migrate selected Docker / OrbStack containers into LiteBox and optionally quit Docker/OrbStack
    MigrateDocker {
        /// Comma-separated candidate IDs (empty = migrate all compatible)
        #[arg(long, default_value = "")]
        ids: String,
        #[arg(long, default_value_t = false)]
        all: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        migrate_db: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        stop_vm: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        start_after: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        update_env: bool,
    },

    /// Register or update a project
    Add(Box<AddArgs>),

    /// Remove a project from LiteBox
    Remove {
        project: String,
        #[arg(long)]
        delete_data: bool,
    },

    /// Start all enabled services (or one service) for a project
    Up {
        project: String,
        #[arg(long)]
        service: Option<String>,
    },

    /// Stop all services (or one service) for a project
    Down {
        project: String,
        #[arg(long)]
        service: Option<String>,
    },

    /// Stop all running services across all projects
    DownAll,

    /// Restart a project or a single service
    Restart {
        project: String,
        #[arg(long)]
        service: Option<String>,
    },

    /// Check auto-sleep timers and stop idle projects
    SleepCheck,

    /// Print ready-to-paste .env snippet for a project
    Env { project: String },

    /// Show recent logs for a project
    Logs {
        project: String,
        #[arg(long, default_value = "all")]
        service: String,
        #[arg(long, default_value_t = 120)]
        lines: usize,
    },

    /// Clear logs for a project
    ClearLogs {
        project: String,
        #[arg(long, default_value = "all")]
        service: String,
    },

    /// Export project database (MySQL or PostgreSQL) to a .sql file
    DbDump {
        project: String,
        #[arg(long)]
        out: String,
        #[arg(long)]
        engine: Option<String>,
    },

    /// Import a .sql file into the project's database (MySQL or PostgreSQL)
    DbImport {
        project: String,
        #[arg(long)]
        file: String,
        #[arg(long)]
        engine: Option<String>,
    },

    /// Automatically resolve conflicting ports for stopped services in a project
    FixPorts { project: String },

    /// Manage one-time macOS LaunchDaemon for passwordless Port 80
    Port80Helper {
        /// Action: status, install, or uninstall
        action: String,
    },

    /// Manage local HTTPS / TLS (Port 443) certificates and LaunchDaemon for .test domains
    Tls {
        /// Action: status, install, or uninstall
        action: String,
    },

    /// Manage zero-password wildcard *.test DNS resolver (/etc/resolver/test + LaunchDaemon)
    Dns {
        /// Action: status, install, or uninstall
        action: String,
    },

    /// Internal UDP DNS responder for *.test domains
    #[command(hide = true)]
    DnsServer {
        #[arg(long, default_value = "127.0.0.1:15353")]
        listen: String,
    },

    /// Manage compressed database snapshots (list, create, restore, delete)
    Snapshot {
        /// Action: list, create, restore, or delete
        action: String,
        project: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        engine: Option<String>,
        #[arg(long)]
        id: Option<String>,
    },

    /// Share a project over a temporary public HTTPS tunnel (Cloudflare Quick Tunnel)
    Share {
        /// Action: status, start, or stop
        action: String,
        project: String,
    },

    /// Resolve the PHP binary directory for the LiteBox project containing a directory
    WhichPhp {
        #[arg(long)]
        dir: Option<String>,
    },

    /// Output a shell hook (zsh/bash) that auto-switches PHP version when cd'ing into a LiteBox project
    ShellInit {
        #[arg(long, default_value = "zsh")]
        shell: String,
    },

    /// Run a local stdio MCP server or manage auto-configuration for AI coding agents (install|uninstall|status)
    Mcp {
        /// Optional action: status, install, or uninstall (omit to run stdio MCP server)
        action: Option<String>,
    },

    /// Get or update global LiteBox security, network & memory settings
    Settings {
        #[arg(long, action = clap::ArgAction::Set)]
        allow_lan: Option<bool>,
        /// Memory profile: eco, balanced, or performance
        #[arg(long)]
        ram_profile: Option<String>,
    },

    /// Sync configured .test project domains to /etc/hosts and reverse-proxy routes
    SyncHosts,

    /// Manage native Docker & Docker Compose CLI compatibility shim (~/.litebox/bin/docker)
    DockerCompat {
        /// Action: status, install, or uninstall
        action: String,
    },

    /// Run system health diagnostics (Homebrew, runtimes, Port 80 bridge, Docker CLI shim)
    Doctor,

    /// Run a Docker CLI command directly via LiteBox Native Engine
    Docker {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    /// Run a Docker Compose command directly via LiteBox Native Engine
    Compose {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    /// Internal lightweight Host-aware TCP/HTTP(S) reverse proxy for privileged ports (< 1024)
    #[command(hide = true)]
    Proxy {
        #[arg(long)]
        listen: String,
        #[arg(long)]
        target: String,
        #[arg(long)]
        routes: Option<String>,
        #[arg(long)]
        tls_cert: Option<String>,
        #[arg(long)]
        tls_key: Option<String>,
    },
}

fn main() {
    let raw_args: Vec<String> = std::env::args().collect();
    if let Some(exe_name) = raw_args
        .first()
        .and_then(|s| std::path::Path::new(s).file_name())
        .and_then(|s| s.to_str())
    {
        if exe_name == "docker" || exe_name == "docker-compose" {
            let as_compose = exe_name == "docker-compose";
            match docker_compat::handle_docker_cli(as_compose, &raw_args[1..]) {
                Ok(code) => std::process::exit(code),
                Err(err) => {
                    eprintln!("Error: {}", err);
                    std::process::exit(1);
                }
            }
        }
    }

    let cli = Cli::parse();
    let json_mode = cli.json;

    if let Err(err) = run(cli) {
        if json_mode {
            println!("{}", json!({ "ok": false, "error": err.to_string() }));
        } else {
            eprintln!("Error: {}", err);
        }
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::Detect => {
            let report = detect::detect_all();
            if cli.json {
                println!("{}", serde_json::to_string(&report)?);
            } else {
                println!(
                    "Homebrew: {}",
                    report.brew_path.as_deref().unwrap_or("Not installed")
                );
                for php in &report.php_versions {
                    println!(
                        "  PHP        : {} ({})",
                        php.name,
                        if php.installed { &php.path } else { "missing" }
                    );
                }
                for item in [
                    &report.mysql,
                    &report.postgres,
                    &report.redis,
                    &report.mailpit,
                    &report.phpmyadmin,
                    &report.minio,
                    &report.meilisearch,
                    &report.cloudflared,
                ] {
                    println!(
                        "  {:<12} : {} ({})",
                        item.name,
                        item.version,
                        if item.installed { &item.path } else { "missing" }
                    );
                }
            }
        }
        Commands::Install { formula } => {
            let out = detect::install_formula(&formula)?;
            if cli.json {
                println!("{}", json!({ "ok": true, "formula": formula, "output": out }));
            } else {
                println!("Installed {}:\n{}", formula, out);
            }
        }
        Commands::ImportCompose { path } => {
            let parsed = compose::parse_compose_project(&PathBuf::from(&path))?;
            let saved = add_or_update_project(parsed)?;
            if cli.json {
                println!("{}", serde_json::to_string(&saved)?);
            } else {
                println!("Imported '{}' from docker-compose ({})", saved.name, saved.id);
            }
        }
        Commands::ScanDocker { all } => {
            let report = docker_import::scan_docker(all)?;
            if cli.json {
                println!("{}", serde_json::to_string(&report)?);
            } else {
                println!(
                    "Docker CLI: {} | Runtime: {} ({:.1} MB)",
                    if report.docker_available { "ready" } else { "unavailable" },
                    if report.runtime_name.is_empty() { "none" } else { &report.runtime_name },
                    report.runtime_ram_mb
                );
                for c in &report.candidates {
                    let svcs: Vec<String> = c
                        .containers
                        .iter()
                        .map(|x| format!("{}:{}", x.service_kind, x.host_port.unwrap_or(0)))
                        .collect();
                    println!("  [{}] {} -> {} ({})", c.id, c.name, svcs.join(", "), c.config.path);
                }
                if !report.skipped.is_empty() {
                    println!("Skipped:");
                    for s in &report.skipped {
                        println!("  - {} ({}): {}", s.name, s.image, s.reason);
                    }
                }
            }
        }
        Commands::MigrateDocker {
            ids,
            all,
            migrate_db,
            stop_vm,
            start_after,
            update_env,
        } => {
            let selected: Vec<String> = ids
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let res = docker_import::migrate_from_docker(
                &selected,
                all,
                migrate_db,
                stop_vm,
                start_after,
                update_env,
            )?;
            if cli.json {
                println!("{}", serde_json::to_string(&res)?);
            } else {
                println!(
                    "Migrated {} project(s), started {}, DB imported: {}, stopped VM: {}",
                    res.migrated_ids.len(),
                    res.started_ids.len(),
                    res.db_imported.len(),
                    res.stopped_vm
                );
                for w in &res.warnings {
                    println!("  Warning: {}", w);
                }
            }
        }
        Commands::Status { project } => {
            if let Some(proj_key) = project {
                let reg = load_registry()?;
                let proj = find_project(&reg, &proj_key)?;
                let st = services::project_status(proj)?;
                if cli.json {
                    println!("{}", serde_json::to_string(&st)?);
                } else {
                    print_project_status(&st);
                }
            } else {
                let global = services::global_status()?;
                if cli.json {
                    println!("{}", serde_json::to_string(&global)?);
                } else {
                    println!(
                        "LiteBox — {} active project(s) | Total RAM: {:.1} MB | SSD: {:.1} MB",
                        global.running_projects, global.total_ram_mb, global.total_disk_mb
                    );
                    if global.host_vm.running {
                        println!(
                            "Detected VM Runtime: {} using {:.1} MB RAM ({} proc)",
                            global.host_vm.runtime_name,
                            global.host_vm.rss_mb,
                            global.host_vm.process_count
                        );
                    }
                    println!();
                    for p in &global.projects {
                        print_project_status(p);
                    }
                }
            }
        }
        Commands::Add(args) => {
            let AddArgs {
                name,
                path,
                id,
                php,
                php_version,
                php_port,
                php_memory,
                docroot,
                domain,
                php_xdebug,
                php_custom_ini,
                workers_json,
                mysql,
                mysql_port,
                mysql_buffer_pool,
                mysql_db,
                postgres,
                postgres_port,
                postgres_shared_buffers,
                postgres_db,
                postgres_user,
                postgres_version,
                postgres_password,
                redis,
                redis_port,
                redis_maxmemory,
                mailpit,
                mailpit_smtp_port,
                mailpit_ui_port,
                phpmyadmin,
                phpmyadmin_port,
                minio,
                minio_port,
                minio_console_port,
                minio_access_key,
                minio_secret_key,
                meilisearch,
                meilisearch_port,
                meilisearch_master_key,
                auto_sleep,
            } = *args;
            let project_id = if id.trim().is_empty() {
                slugify(&name)
            } else {
                slugify(&id)
            };
            let existing_proj = load_registry()
                .ok()
                .and_then(|r| r.projects.into_iter().find(|p| p.id == project_id));
            let existing_workers = existing_proj
                .as_ref()
                .map(|p| p.workers.clone())
                .unwrap_or_default();
            let existing_mysql_datadir = existing_proj
                .as_ref()
                .and_then(|p| p.mysql.datadir.clone());
            let existing_mysql_version = existing_proj
                .as_ref()
                .and_then(|p| p.mysql.version.clone());
            let existing_mysql_password = existing_proj
                .as_ref()
                .and_then(|p| p.mysql.root_password.clone());
            let existing_pg_version = existing_proj
                .as_ref()
                .and_then(|p| p.postgres.version.clone());
            let existing_pg_password = existing_proj
                .as_ref()
                .and_then(|p| p.postgres.password.clone());
            let workers: Vec<WorkerConfig> = if let Some(ref raw_w) = workers_json {
                serde_json::from_str(raw_w).unwrap_or(existing_workers)
            } else {
                existing_workers
            };
            let normalized_domain = domain.as_deref().and_then(normalize_domain);
            let cfg = ProjectConfig {
                id: project_id,
                name,
                path,
                domain: normalized_domain,
                auto_sleep_minutes: auto_sleep,
                php: PhpConfig {
                    enabled: php,
                    version: php_version,
                    port: php_port,
                    memory_limit: php_memory,
                    docroot,
                    xdebug: php_xdebug,
                    custom_ini: php_custom_ini.filter(|s| !s.trim().is_empty()),
                },
                mysql: MysqlConfig {
                    enabled: mysql,
                    port: mysql_port,
                    buffer_pool_size: mysql_buffer_pool,
                    database: mysql_db,
                    datadir: existing_mysql_datadir,
                    version: existing_mysql_version,
                    root_password: existing_mysql_password,
                },
                postgres: PostgresConfig {
                    enabled: postgres,
                    port: postgres_port,
                    shared_buffers: postgres_shared_buffers,
                    database: postgres_db,
                    user: postgres_user,
                    version: postgres_version
                        .filter(|s| !s.trim().is_empty())
                        .or(existing_pg_version),
                    password: postgres_password
                        .filter(|s| !s.trim().is_empty())
                        .or(existing_pg_password),
                },
                redis: RedisConfig {
                    enabled: redis,
                    port: redis_port,
                    maxmemory: redis_maxmemory,
                },
                mailpit: MailpitConfig {
                    enabled: mailpit,
                    smtp_port: mailpit_smtp_port,
                    ui_port: mailpit_ui_port,
                },
                phpmyadmin: PhpMyAdminConfig {
                    enabled: phpmyadmin,
                    port: phpmyadmin_port,
                },
                minio: MinioConfig {
                    enabled: minio,
                    port: minio_port,
                    console_port: minio_console_port,
                    access_key: minio_access_key,
                    secret_key: minio_secret_key,
                },
                meilisearch: MeilisearchConfig {
                    enabled: meilisearch,
                    port: meilisearch_port,
                    master_key: meilisearch_master_key.filter(|s| !s.trim().is_empty()),
                },
                workers,
            };
            let saved = add_or_update_project(cfg)?;
            let _ = services::sync_proxy_routes();
            if cli.json {
                println!("{}", serde_json::to_string(&saved)?);
            } else {
                println!("Saved project '{}' ({})", saved.name, saved.id);
            }
        }
        Commands::Remove {
            project,
            delete_data,
        } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?.clone();
            let _ = services::stop_project(&proj);
            remove_project(&proj.id, delete_data)?;
            if cli.json {
                println!("{}", json!({ "ok": true, "removed": proj.id }));
            } else {
                println!("Removed project '{}'", proj.name);
            }
        }
        Commands::Up { project, service } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            if let Some(svc) = service {
                services::start_service(proj, &svc)?;
                let st = services::project_status(proj)?;
                if cli.json {
                    println!("{}", serde_json::to_string(&st)?);
                } else {
                    println!("Started {} for '{}'", svc, proj.name);
                }
            } else {
                let st = services::start_project(proj)?;
                if cli.json {
                    println!("{}", serde_json::to_string(&st)?);
                } else {
                    print_project_status(&st);
                }
            }
        }
        Commands::Down { project, service } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            if let Some(svc) = service {
                services::stop_service(&proj.id, &svc)?;
                let st = services::project_status(proj)?;
                if cli.json {
                    println!("{}", serde_json::to_string(&st)?);
                } else {
                    println!("Stopped {} for '{}'", svc, proj.name);
                }
            } else {
                let st = services::stop_project(proj)?;
                if cli.json {
                    println!("{}", serde_json::to_string(&st)?);
                } else {
                    print_project_status(&st);
                }
            }
        }
        Commands::DownAll => {
            services::stop_all_projects()?;
            if cli.json {
                println!("{}", json!({ "ok": true }));
            } else {
                println!("Stopped all LiteBox services.");
            }
        }
        Commands::Restart { project, service } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            if let Some(svc) = service {
                services::stop_service(&proj.id, &svc)?;
                services::start_service(proj, &svc)?;
            } else {
                services::stop_project(proj)?;
                services::start_project(proj)?;
            }
            let st = services::project_status(proj)?;
            if cli.json {
                println!("{}", serde_json::to_string(&st)?);
            } else {
                print_project_status(&st);
            }
        }
        Commands::SleepCheck => {
            let slept = services::check_auto_sleep()?;
            if cli.json {
                println!("{}", json!({ "ok": true, "slept": slept }));
            } else if !slept.is_empty() {
                println!("Auto-slept projects: {}", slept.join(", "));
            }
        }
        Commands::Env { project } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            let snippet = generate_env_snippet(proj);
            if cli.json {
                println!("{}", json!({ "ok": true, "env": snippet }));
            } else {
                println!("{}", snippet);
            }
        }
        Commands::Logs {
            project,
            service,
            lines,
        } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            let text = services::read_logs(&proj.id, &service, lines)?;
            if cli.json {
                println!("{}", json!({ "ok": true, "logs": text }));
            } else {
                println!("{}", text);
            }
        }
        Commands::ClearLogs { project, service } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            services::clear_logs(&proj.id, &service)?;
            if cli.json {
                println!("{}", json!({ "ok": true }));
            } else {
                println!("Cleared logs for '{}'", proj.name);
            }
        }
        Commands::DbDump { project, out, engine } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            let msg = services::db_dump(proj, &PathBuf::from(&out), engine.as_deref())?;
            if cli.json {
                println!("{}", json!({ "ok": true, "message": msg, "out": out }));
            } else {
                println!("{}", msg);
            }
        }
        Commands::DbImport { project, file, engine } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            let msg = services::db_import(proj, &PathBuf::from(&file), engine.as_deref())?;
            if cli.json {
                println!("{}", json!({ "ok": true, "message": msg, "file": file }));
            } else {
                println!("{}", msg);
            }
        }
        Commands::FixPorts { project } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            let saved = services::auto_fix_ports(proj)?;
            if cli.json {
                println!("{}", serde_json::to_string(&saved)?);
            } else {
                println!("Updated ports for '{}'", saved.name);
            }
        }
        Commands::Port80Helper { action } => {
            match action.as_str() {
                "status" => {
                    let installed = services::is_port80_helper_installed();
                    let outdated = installed && services::is_port80_helper_outdated();
                    if cli.json {
                        println!("{}", json!({ "ok": true, "installed": installed, "outdated": outdated }));
                    } else {
                        println!(
                            "Port 80 helper: {}{}",
                            if installed { "installed" } else { "not installed" },
                            if outdated { " (outdated — run install to upgrade)" } else { "" }
                        );
                    }
                }
                "install" => {
                    services::install_port80_helper()?;
                    if cli.json {
                        println!("{}", json!({ "ok": true, "installed": true }));
                    } else {
                        println!("Installed passwordless Port 80 helper.");
                    }
                }
                "uninstall" => {
                    services::uninstall_port80_helper()?;
                    if cli.json {
                        println!("{}", json!({ "ok": true, "installed": false }));
                    } else {
                        println!("Removed passwordless Port 80 helper.");
                    }
                }
                other => anyhow::bail!("Unknown action '{}'. Expected status, install, or uninstall.", other),
            }
        }
        Commands::Tls { action } => {
            let st = match action.as_str() {
                "status" => services::tls_status()?,
                "install" => services::install_tls_helper()?,
                "uninstall" => services::uninstall_tls_helper()?,
                other => anyhow::bail!("Unknown action '{}'. Expected status, install, or uninstall.", other),
            };
            if cli.json {
                println!("{}", serde_json::to_string(&st)?);
            } else {
                println!(
                    "Local HTTPS (Port 443): {} (cert: {}, mkcert: {})",
                    if st.installed { "installed" } else { "not installed" },
                    if st.cert_exists { &st.cert_path } else { "none" },
                    if st.mkcert_available { "available" } else { "using local OpenSSL CA" }
                );
            }
        }
        Commands::Dns { action } => {
            let st = match action.as_str() {
                "status" => services::dns_status(),
                "install" => services::install_dns_helper()?,
                "uninstall" => services::uninstall_dns_helper()?,
                other => anyhow::bail!("Unknown action '{}'. Expected status, install, or uninstall.", other),
            };
            if cli.json {
                println!("{}", serde_json::to_string(&st)?);
            } else {
                println!(
                    "Wildcard *.test DNS: {} ({})",
                    if st.installed { "installed" } else { "not installed" },
                    st.listen_addr
                );
            }
        }
        Commands::DnsServer { listen } => {
            services::run_dns_server(&listen)?;
        }
        Commands::Snapshot {
            action,
            project,
            label,
            engine,
            id,
        } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            match action.as_str() {
                "list" => {
                    let list = services::list_snapshots(proj)?;
                    if cli.json {
                        println!("{}", serde_json::to_string(&list)?);
                    } else if list.is_empty() {
                        println!("No snapshots saved for '{}'.", proj.name);
                    } else {
                        for s in &list {
                            println!(
                                "  {}  [{}]  {:.1} KB  ({})",
                                s.id,
                                s.engine,
                                s.size_bytes as f64 / 1024.0,
                                s.label
                            );
                        }
                    }
                }
                "create" => {
                    let info = services::create_snapshot(proj, label.as_deref(), engine.as_deref())?;
                    if cli.json {
                        println!("{}", serde_json::to_string(&info)?);
                    } else {
                        println!(
                            "Created snapshot {} ({:.1} KB)",
                            info.filename,
                            info.size_bytes as f64 / 1024.0
                        );
                    }
                }
                "restore" => {
                    let snap_id = id
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("Missing --id <snapshot_filename>"))?;
                    services::restore_snapshot(proj, snap_id)?;
                    if cli.json {
                        println!("{}", json!({ "ok": true, "project": proj.id, "restored": snap_id }));
                    } else {
                        println!("Restored snapshot '{}' into '{}'.", snap_id, proj.name);
                    }
                }
                "delete" => {
                    let snap_id = id
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("Missing --id <snapshot_filename>"))?;
                    services::delete_snapshot(proj, snap_id)?;
                    if cli.json {
                        println!("{}", json!({ "ok": true, "project": proj.id, "deleted": snap_id }));
                    } else {
                        println!("Deleted snapshot '{}'.", snap_id);
                    }
                }
                other => anyhow::bail!("Unknown snapshot action '{}'. Expected list, create, restore, or delete.", other),
            }
        }
        Commands::Share { action, project } => {
            let reg = load_registry()?;
            let proj = find_project(&reg, &project)?;
            let st = match action.as_str() {
                "status" => services::share_status(proj)?,
                "start" => services::start_share(proj)?,
                "stop" => services::stop_share(proj)?,
                other => anyhow::bail!("Unknown share action '{}'. Expected status, start, or stop.", other),
            };
            if cli.json {
                println!("{}", serde_json::to_string(&st)?);
            } else if st.active {
                println!(
                    "Share tunnel active for '{}': {}",
                    proj.name,
                    st.url.as_deref().unwrap_or("(starting...)")
                );
            } else {
                println!("Share tunnel is not active for '{}'.", proj.name);
            }
        }
        Commands::WhichPhp { dir } => {
            let target_dir = dir
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let canonical = target_dir.canonicalize().unwrap_or(target_dir);
            let reg = load_registry().unwrap_or_default();
            let matched = reg.projects.iter().find(|p| {
                let pp = PathBuf::from(&p.path);
                let canon_p = pp.canonicalize().unwrap_or(pp);
                canonical == canon_p || canonical.starts_with(&canon_p)
            });
            let bin_dir = matched.and_then(|p| {
                detect::resolve_php_binary(&p.php.version)
                    .and_then(|b| b.parent().map(|d| d.to_string_lossy().to_string()))
            });
            if cli.json {
                println!(
                    "{}",
                    json!({
                        "project": matched.map(|p| &p.id),
                        "php_version": matched.map(|p| &p.php.version),
                        "bin_dir": bin_dir,
                    })
                );
            } else if let Some(d) = bin_dir {
                println!("{}", d);
            }
        }
        Commands::ShellInit { shell } => {
            let snippet = match shell.to_ascii_lowercase().as_str() {
                "bash" => r#"# LiteBox automatic PHP version switcher for Bash
# Add to ~/.bashrc: eval "$(litebox shell-init --shell bash)"
_litebox_auto_php() {
  local php_dir
  php_dir="$(command litebox which-php --dir "$PWD" 2>/dev/null)"
  if [ -n "${_LITEBOX_PHP_DIR:-}" ]; then
    PATH="${PATH//${_LITEBOX_PHP_DIR}:/}"
    unset _LITEBOX_PHP_DIR
  fi
  if [ -n "$php_dir" ] && [ -d "$php_dir" ]; then
    export _LITEBOX_PHP_DIR="$php_dir"
    export PATH="${php_dir}:${PATH}"
  fi
}
PROMPT_COMMAND="_litebox_auto_php;${PROMPT_COMMAND:-}"
"#,
                _ => r#"# LiteBox automatic PHP version switcher for Zsh
# Add to ~/.zshrc: eval "$(litebox shell-init)"
_litebox_auto_php() {
  local php_dir
  php_dir="$(command litebox which-php --dir "$PWD" 2>/dev/null)"
  if [[ -n "${_LITEBOX_PHP_DIR:-}" ]]; then
    path=(${path:#${_LITEBOX_PHP_DIR}})
    unset _LITEBOX_PHP_DIR
  fi
  if [[ -n "$php_dir" && -d "$php_dir" ]]; then
    export _LITEBOX_PHP_DIR="$php_dir"
    path=("$php_dir" $path)
  fi
}
autoload -Uz add-zsh-hook
add-zsh-hook chpwd _litebox_auto_php
_litebox_auto_php
"#,
            };
            if cli.json {
                println!("{}", json!({ "shell": shell, "script": snippet }));
            } else {
                print!("{}", snippet);
            }
        }
        Commands::Mcp { action } => match action.as_deref() {
            None | Some("serve") => {
                mcp::run_mcp_server()?;
            }
            Some("status") => {
                let st = mcp::mcp_install_status();
                if cli.json {
                    println!("{}", serde_json::to_string(&st)?);
                } else {
                    println!(
                        "MCP Auto-Config: {}/{} detected AI client(s) configured ({})",
                        st.installed_count, st.detected_count, st.command
                    );
                    for c in &st.clients {
                        if c.detected || c.installed {
                            println!(
                                "  - {}: {} ({})",
                                c.name,
                                if c.installed { "enabled" } else { "not configured" },
                                c.config_path
                            );
                        }
                    }
                }
            }
            Some("install") => {
                let st = mcp::install_mcp_clients()?;
                if cli.json {
                    println!("{}", serde_json::to_string(&st)?);
                } else {
                    println!(
                        "Configured LiteBox MCP in {}/{} detected AI client(s).",
                        st.installed_count, st.detected_count
                    );
                }
            }
            Some("uninstall") => {
                let st = mcp::uninstall_mcp_clients()?;
                if cli.json {
                    println!("{}", serde_json::to_string(&st)?);
                } else {
                    println!("Removed LiteBox MCP from AI client configs.");
                }
            }
            Some(other) => {
                anyhow::bail!(
                    "Unknown mcp action '{}'. Expected status, install, uninstall, or omit to run stdio server.",
                    other
                );
            }
        },
        Commands::Settings {
            allow_lan,
            ram_profile,
        } => {
            let mut settings = load_settings();
            let mut changed = false;
            if let Some(val) = allow_lan {
                settings.allow_lan_access = val;
                changed = true;
            }
            if let Some(profile) = ram_profile {
                settings.ram_profile = config::normalize_ram_profile(&profile).to_string();
                changed = true;
            }
            if changed {
                save_settings(&settings)?;
            }
            if cli.json {
                println!("{}", serde_json::to_string(&settings)?);
            } else {
                println!(
                    "LAN Access (0.0.0.0): {}",
                    if settings.allow_lan_access {
                        "enabled"
                    } else {
                        "disabled (127.0.0.1 only)"
                    }
                );
                println!("RAM Profile: {}", settings.ram_profile);
            }
        }
        Commands::SyncHosts => {
            services::sync_proxy_routes()?;
            let domains = services::sync_hosts_file()?;
            if cli.json {
                println!("{}", json!({ "ok": true, "domains": domains }));
            } else {
                println!("Synced {} domain(s) to /etc/hosts.", domains.len());
            }
        }
        Commands::DockerCompat { action } => {
            let st = match action.as_str() {
                "status" => docker_compat::docker_compat_status()?,
                "install" => docker_compat::install_docker_compat()?,
                "uninstall" => docker_compat::uninstall_docker_compat()?,
                other => anyhow::bail!("Unknown action '{}'. Expected status, install, or uninstall.", other),
            };
            if cli.json {
                println!("{}", serde_json::to_string(&st)?);
            } else {
                println!(
                    "Docker CLI Compatibility: {} ({})",
                    if st.installed { "installed" } else { "not installed" },
                    st.bin_dir
                );
            }
        }
        Commands::Doctor => {
            let runtimes = detect::detect_all();
            let port80_installed = services::is_port80_helper_installed();
            let port80_outdated = port80_installed && services::is_port80_helper_outdated();
            let tls_installed = services::tls_status().map(|s| s.installed).unwrap_or(false);
            let dns_installed = services::is_dns_helper_installed();
            let docker_compat = docker_compat::docker_compat_status()?;
            let host_vm = metrics::detect_host_vm_usage();
            if cli.json {
                println!(
                    "{}",
                    json!({
                        "ok": true,
                        "brew_installed": runtimes.brew_installed,
                        "php_count": runtimes.php_versions.iter().filter(|v| v.installed).count(),
                        "mysql_installed": runtimes.mysql.installed,
                        "postgres_installed": runtimes.postgres.installed,
                        "redis_installed": runtimes.redis.installed,
                        "minio_installed": runtimes.minio.installed,
                        "meilisearch_installed": runtimes.meilisearch.installed,
                        "cloudflared_installed": runtimes.cloudflared.installed,
                        "port80_installed": port80_installed,
                        "port80_outdated": port80_outdated,
                        "tls_installed": tls_installed,
                        "dns_installed": dns_installed,
                        "docker_compat_installed": docker_compat.installed,
                        "docker_compat_in_path": docker_compat.in_path,
                        "host_vm_running": host_vm.running,
                        "host_vm_ram_mb": host_vm.rss_mb,
                    })
                );
            } else {
                println!("LiteBox Doctor");
                println!("  Homebrew           : {}", if runtimes.brew_installed { "OK" } else { "MISSING" });
                println!("  PHP                : {} version(s)", runtimes.php_versions.iter().filter(|v| v.installed).count());
                println!("  MySQL / PostgreSQL : {} / {}", if runtimes.mysql.installed { "OK" } else { "missing" }, if runtimes.postgres.installed { "OK" } else { "missing" });
                println!("  Redis / Mailpit    : {} / {}", if runtimes.redis.installed { "OK" } else { "missing" }, if runtimes.mailpit.installed { "OK" } else { "missing" });
                println!("  MinIO / Meilisearch: {} / {}", if runtimes.minio.installed { "OK" } else { "missing" }, if runtimes.meilisearch.installed { "OK" } else { "missing" });
                println!("  Cloudflared Tunnel : {}", if runtimes.cloudflared.installed { "OK" } else { "missing" });
                println!("  Port 80 / 443 TLS  : {}{} / {}", if port80_installed { "installed" } else { "not installed" }, if port80_outdated { " (OUTDATED)" } else { "" }, if tls_installed { "installed" } else { "not installed" });
                println!("  Wildcard *.test DNS: {}", if dns_installed { "installed" } else { "not installed" });
                println!("  Docker CLI Compat  : {}", if docker_compat.installed { "enabled" } else { "disabled" });
                if host_vm.running {
                    println!("  External VM Active : {} ({:.0} MB RAM)", host_vm.runtime_name, host_vm.rss_mb);
                }
            }
        }
        Commands::Docker { args } => {
            let code = docker_compat::handle_docker_cli(false, &args)?;
            if code != 0 {
                std::process::exit(code);
            }
        }
        Commands::Compose { args } => {
            let code = docker_compat::handle_docker_cli(true, &args)?;
            if code != 0 {
                std::process::exit(code);
            }
        }
        Commands::Proxy {
            listen,
            target,
            routes,
            tls_cert,
            tls_key,
        } => {
            if let (Some(cert), Some(key)) = (tls_cert.as_deref(), tls_key.as_deref()) {
                services::run_tls_proxy(
                    &listen,
                    &target,
                    routes.as_deref(),
                    &PathBuf::from(cert),
                    &PathBuf::from(key),
                )?;
            } else {
                services::run_tcp_proxy(&listen, &target, routes.as_deref())?;
            }
        }
    }
    Ok(())
}

fn print_project_status(p: &services::ProjectStatus) {
    println!(
        "[{}] {} — RAM: {:.1} MB | SSD: {:.1} MB",
        p.config.id, p.config.name, p.total_ram_mb, p.disk_mb
    );
    for s in &p.services {
        if !s.enabled && !s.metrics.running {
            continue;
        }
        let state = if s.metrics.running {
            "UP  "
        } else if s.port_conflict {
            "BUSY"
        } else {
            "DOWN"
        };
        println!(
            "  {} {:<8} port:{:<5} RAM:{:>5.1} MB  {}",
            state, s.name, s.port, s.metrics.rss_mb, s.endpoint
        );
    }
}
