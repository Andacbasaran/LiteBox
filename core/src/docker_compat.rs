use crate::compose;
use crate::config::{
    add_or_update_project, collect_registered_ports, ensure_project_dirs, find_free_port,
    litebox_home, load_registry, project_dirs_readonly, slugify, MailpitConfig, MysqlConfig,
    PhpConfig, PhpMyAdminConfig, PostgresConfig, ProjectConfig, RedisConfig,
};
use crate::detect::{
    detect_all, find_mysql_client, find_mysqldump, find_postgres_bin_dir, homebrew_prefix,
    resolve_php_binary,
};
use crate::services::{self, ProjectStatus, ServiceStatus};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const PATH_BLOCK_BEGIN: &str = "# >>> LiteBox Docker CLI";
const PATH_BLOCK_END: &str = "# <<< LiteBox Docker CLI";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerCompatStatus {
    pub installed: bool,
    pub bin_dir: String,
    pub in_path: bool,
}

pub fn shim_bin_dir() -> Result<PathBuf> {
    Ok(litebox_home()?.join("bin"))
}

pub fn is_docker_compat_installed() -> bool {
    let Ok(dir) = shim_bin_dir() else {
        return false;
    };
    dir.join("docker").exists() && dir.join("docker-compose").exists()
}

pub fn docker_compat_status() -> Result<DockerCompatStatus> {
    let dir = shim_bin_dir()?;
    let dir_str = dir.to_string_lossy().to_string();
    let in_path = std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|p| p == dir_str);
    Ok(DockerCompatStatus {
        installed: is_docker_compat_installed(),
        bin_dir: dir_str,
        in_path,
    })
}

fn update_shell_profile(profile_path: &Path, add: bool) -> Result<()> {
    if !add && !profile_path.exists() {
        return Ok(());
    }
    let existing = fs::read_to_string(profile_path).unwrap_or_default();
    let mut kept: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in existing.lines() {
        if line.trim() == PATH_BLOCK_BEGIN {
            inside = true;
            continue;
        }
        if line.trim() == PATH_BLOCK_END {
            inside = false;
            continue;
        }
        if !inside {
            kept.push(line);
        }
    }
    let mut next = kept.join("\n").trim_end().to_string();
    if !next.is_empty() {
        next.push('\n');
    }
    if add {
        next.push('\n');
        next.push_str(PATH_BLOCK_BEGIN);
        next.push('\n');
        next.push_str("export PATH=\"$HOME/.litebox/bin:$PATH\"\n");
        next.push_str(PATH_BLOCK_END);
        next.push('\n');
    }
    if existing != next {
        fs::write(profile_path, next)?;
    }
    Ok(())
}

pub fn install_docker_compat() -> Result<DockerCompatStatus> {
    let self_bin = std::env::current_exe().context("Could not locate litebox binary")?;
    let bin_dir = shim_bin_dir()?;
    fs::create_dir_all(&bin_dir)?;

    for name in ["docker", "docker-compose"] {
        let link_path = bin_dir.join(name);
        if link_path.exists() || link_path.symlink_metadata().is_ok() {
            let _ = fs::remove_file(&link_path);
        }
        symlink(&self_bin, &link_path)
            .with_context(|| format!("Failed to create symlink {}", link_path.display()))?;
    }

    if let Some(home) = dirs::home_dir() {
        let zshrc = home.join(".zshrc");
        let _ = update_shell_profile(&zshrc, true);
        let bash_profile = home.join(".bash_profile");
        if bash_profile.exists() {
            let _ = update_shell_profile(&bash_profile, true);
        }
    }

    docker_compat_status()
}

pub fn uninstall_docker_compat() -> Result<DockerCompatStatus> {
    let bin_dir = shim_bin_dir()?;
    for name in ["docker", "docker-compose"] {
        let link_path = bin_dir.join(name);
        if link_path.exists() || link_path.symlink_metadata().is_ok() {
            let _ = fs::remove_file(&link_path);
        }
    }
    if let Some(home) = dirs::home_dir() {
        let _ = update_shell_profile(&home.join(".zshrc"), false);
        let _ = update_shell_profile(&home.join(".bash_profile"), false);
    }
    docker_compat_status()
}

/// Normalize a Docker service name (e.g. "app", "web", "db", "mariadb", "cache")
/// into a LiteBox service kind.
pub fn normalize_service_alias(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.starts_with("worker:") {
        return lower;
    }
    if matches!(
        lower.as_str(),
        "php" | "app" | "web" | "fpm" | "php-fpm" | "nginx" | "apache" | "httpd" | "laravel.test" | "backend"
    ) || lower.contains("php")
    {
        return "php".to_string();
    }
    if matches!(lower.as_str(), "mysql" | "db" | "database" | "mariadb")
        || lower.contains("mysql")
        || lower.contains("mariadb")
    {
        return "mysql".to_string();
    }
    if matches!(lower.as_str(), "postgres" | "postgresql" | "pgsql" | "pg")
        || lower.contains("postgres")
    {
        return "postgres".to_string();
    }
    if matches!(lower.as_str(), "redis" | "cache" | "valkey") || lower.contains("redis") {
        return "redis".to_string();
    }
    if matches!(lower.as_str(), "mailpit" | "mailhog" | "mail" | "smtp")
        || lower.contains("mail")
    {
        return "mailpit".to_string();
    }
    if matches!(lower.as_str(), "phpmyadmin" | "pma") || lower.contains("phpmyadmin") {
        return "phpmyadmin".to_string();
    }
    if matches!(lower.as_str(), "node" | "vite" | "npm" | "frontend" | "yarn" | "pnpm") {
        return "node".to_string();
    }
    lower
}

fn find_or_auto_register_project(
    project_override: Option<&str>,
    file_override: Option<&str>,
    dir_override: Option<&str>,
) -> Result<ProjectConfig> {
    let reg = load_registry()?;
    if let Some(name) = project_override {
        if let Ok(found) = crate::config::find_project(&reg, name) {
            return Ok(found.clone());
        }
    }

    let base_dir = if let Some(d) = dir_override {
        PathBuf::from(d)
    } else if let Some(f) = file_override {
        PathBuf::from(f)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    };

    let canonical_cwd = base_dir.canonicalize().unwrap_or_else(|_| base_dir.clone());

    // Exact or parent directory match in existing LiteBox registry
    for p in &reg.projects {
        let ppath = PathBuf::from(&p.path);
        let p_canon = ppath.canonicalize().unwrap_or(ppath);
        if canonical_cwd == p_canon || canonical_cwd.starts_with(&p_canon) {
            return Ok(p.clone());
        }
    }

    // Auto-import from docker-compose.yml / compose.yaml if present
    let compose_target = file_override
        .map(PathBuf::from)
        .unwrap_or_else(|| canonical_cwd.clone());
    if let Ok(parsed) = compose::parse_compose_project(&compose_target) {
        let saved = add_or_update_project(parsed)?;
        let _ = services::sync_proxy_routes();
        eprintln!(
            "[LiteBox] Auto-imported '{}' from compose file (Zero-VM Native Engine)",
            saved.name
        );
        return Ok(saved);
    }

    // Auto-register PHP/Web directory if it contains standard markers
    if canonical_cwd.join("composer.json").exists()
        || canonical_cwd.join("artisan").exists()
        || canonical_cwd.join("index.php").exists()
        || canonical_cwd.join("public/index.php").exists()
    {
        let reserved = collect_registered_ports(&reg, None);
        let name = canonical_cwd
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("app")
            .to_string();
        let cfg = ProjectConfig {
            id: slugify(&name),
            name,
            path: canonical_cwd.to_string_lossy().to_string(),
            domain: None,
            auto_sleep_minutes: 0,
            php: PhpConfig {
                enabled: true,
                port: find_free_port(8000, &reserved),
                ..PhpConfig::default()
            },
            mysql: MysqlConfig {
                enabled: false,
                ..MysqlConfig::default()
            },
            postgres: PostgresConfig::default(),
            redis: RedisConfig::default(),
            mailpit: MailpitConfig::default(),
            phpmyadmin: PhpMyAdminConfig::default(),
            workers: Vec::new(),
        };
        let saved = add_or_update_project(cfg)?;
        let _ = services::sync_proxy_routes();
        return Ok(saved);
    }

    bail!(
        "No LiteBox project or docker-compose.yml found in '{}'. Run `litebox add` or `cd` into a project directory.",
        canonical_cwd.display()
    )
}

fn resolve_container_target(container: &str) -> Result<(ProjectConfig, String)> {
    let reg = load_registry()?;
    let lower = container.trim().to_ascii_lowercase();

    // 1. Exact "<project-id>-<service>" or "<project-id>_<service>"
    for p in &reg.projects {
        for sep in ['-', '_'] {
            let prefix = format!("{}{}", p.id, sep);
            if let Some(rest) = lower.strip_prefix(&prefix) {
                return Ok((p.clone(), normalize_service_alias(rest)));
            }
        }
    }

    // 2. Match by project id alone (defaults to php)
    if let Ok(p) = crate::config::find_project(&reg, &lower) {
        return Ok((p.clone(), "php".to_string()));
    }

    // 3. Match by service alias in current directory's project
    if let Ok(p) = find_or_auto_register_project(None, None, None) {
        return Ok((p, normalize_service_alias(&lower)));
    }

    bail!("Container '{}' not found in LiteBox.", container)
}

fn short_container_id(project_id: &str, service: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in format!("{}:{}", project_id, service).bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:012x}", hash & 0xffff_ffff_ffff)
}

fn service_image_label(project: &ProjectConfig, svc: &ServiceStatus) -> String {
    match svc.name.as_str() {
        "php" => format!("litebox/php:{}", project.php.version),
        "mysql" => "litebox/mysql:native".to_string(),
        "postgres" => "litebox/postgres:native".to_string(),
        "redis" => "litebox/redis:native".to_string(),
        "mailpit" => "litebox/mailpit:native".to_string(),
        "phpmyadmin" => "litebox/phpmyadmin:native".to_string(),
        other => format!("litebox/{}", other.replace(':', "-")),
    }
}

fn service_ports_label(svc: &ServiceStatus) -> String {
    if svc.port == 0 {
        String::new()
    } else {
        format!("127.0.0.1:{}->{}/tcp", svc.port, svc.port)
    }
}

fn print_ps_table(projects: &[ProjectStatus], show_all: bool, quiet: bool, json_mode: bool) {
    if !quiet && !json_mode {
        println!(
            "{:<14} {:<24} {:<16} {:<24} NAMES",
            "CONTAINER ID", "IMAGE", "STATUS", "PORTS"
        );
    }
    for p in projects {
        for s in &p.services {
            if !s.enabled && !s.metrics.running {
                continue;
            }
            if !show_all && !s.metrics.running {
                continue;
            }
            let cid = short_container_id(&p.config.id, &s.name);
            let cname = format!("{}-{}", p.config.id, s.name.replace(':', "-"));
            let image = service_image_label(&p.config, s);
            let state = if s.metrics.running {
                format!("Up {}", s.metrics.uptime)
            } else {
                "Exited (0)".to_string()
            };
            let ports = service_ports_label(s);

            if quiet {
                println!("{}", cid);
            } else if json_mode {
                println!(
                    "{}",
                    json!({
                        "ID": cid,
                        "Name": cname,
                        "Service": s.name,
                        "Project": p.config.id,
                        "Image": image,
                        "State": if s.metrics.running { "running" } else { "exited" },
                        "Status": state,
                        "Ports": ports,
                    })
                );
            } else {
                println!(
                    "{:<14} {:<24} {:<16} {:<24} {}",
                    cid, image, state, ports, cname
                );
            }
        }
    }
}

fn build_native_path(project: &ProjectConfig) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(php_bin) = resolve_php_binary(&project.php.version) {
        if let Some(dir) = php_bin.parent() {
            parts.push(dir.to_string_lossy().to_string());
        }
    }
    if let Some(pg_dir) = find_postgres_bin_dir() {
        parts.push(pg_dir.to_string_lossy().to_string());
    }
    let prefix = homebrew_prefix();
    parts.push(format!("{}/bin", prefix.display()));
    parts.push(format!("{}/sbin", prefix.display()));
    parts.push("/usr/local/bin".to_string());
    if let Ok(existing) = std::env::var("PATH") {
        parts.push(existing);
    }
    parts.join(":")
}

fn exec_in_service(
    project: &ProjectConfig,
    service_raw: &str,
    extra_env: &HashMap<String, String>,
    workdir: Option<&str>,
    cmd_args: &[String],
) -> Result<i32> {
    if cmd_args.is_empty() {
        bail!("No command specified for exec.");
    }
    let service = normalize_service_alias(service_raw);
    let dirs = ensure_project_dirs(&project.id)?;
    let native_path = build_native_path(project);
    let cwd = workdir
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from(&project.path));

    let program = cmd_args[0].as_str();
    let rest = &cmd_args[1..];

    let mut cmd = match service.as_str() {
        "mysql" if matches!(program, "mysql" | "mariadb") => {
            let bin = find_mysql_client()
                .ok_or_else(|| anyhow::anyhow!("mysql client not found (brew install mysql)"))?;
            let mut c = Command::new(bin);
            let sock = dirs.mysql_dir.join("mysql.sock");
            if sock.exists() {
                c.arg(format!("--socket={}", sock.display()));
            } else {
                c.args(["-h", "127.0.0.1", "-P", &project.mysql.port.to_string()]);
            }
            c.args(rest);
            c
        }
        "mysql" if matches!(program, "mysqldump" | "mariadb-dump") => {
            let bin = find_mysqldump()
                .ok_or_else(|| anyhow::anyhow!("mysqldump not found (brew install mysql)"))?;
            let mut c = Command::new(bin);
            let sock = dirs.mysql_dir.join("mysql.sock");
            if sock.exists() {
                c.arg(format!("--socket={}", sock.display()));
            } else {
                c.args(["-h", "127.0.0.1", "-P", &project.mysql.port.to_string()]);
            }
            c.args(rest);
            c
        }
        "redis" if program == "redis-cli" => {
            let mut c = Command::new("redis-cli");
            c.args(["-h", "127.0.0.1", "-p", &project.redis.port.to_string()]);
            c.args(rest);
            c
        }
        _ => {
            let mut c = Command::new(program);
            c.args(rest);
            c
        }
    };

    cmd.current_dir(&cwd)
        .env("PATH", &native_path)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());

    if project.mysql.enabled {
        cmd.env("DB_HOST", "127.0.0.1")
            .env("DB_PORT", project.mysql.port.to_string())
            .env("DB_DATABASE", &project.mysql.database)
            .env("MYSQL_TCP_PORT", project.mysql.port.to_string())
            .env(
                "MYSQL_UNIX_PORT",
                dirs.mysql_dir.join("mysql.sock").to_string_lossy().to_string(),
            );
    }
    if project.postgres.enabled {
        cmd.env("PGHOST", "127.0.0.1")
            .env("PGPORT", project.postgres.port.to_string())
            .env("PGUSER", &project.postgres.user)
            .env("PGDATABASE", &project.postgres.database);
    }
    if project.redis.enabled {
        cmd.env("REDIS_HOST", "127.0.0.1")
            .env("REDIS_PORT", project.redis.port.to_string());
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }

    let status = cmd
        .status()
        .with_context(|| format!("Failed to execute '{}' in LiteBox service '{}'", program, service))?;
    Ok(status.code().unwrap_or(1))
}

fn stream_logs(project_id: &str, service: &str, lines: usize, follow: bool) -> Result<i32> {
    let initial = services::read_logs(project_id, service, lines)?;
    if !initial.is_empty() {
        println!("{}", initial);
    }
    if !follow {
        return Ok(0);
    }
    let mut last_len = initial.len();
    let mut last_tail = initial;
    loop {
        thread::sleep(Duration::from_millis(500));
        let current = services::read_logs(project_id, service, lines)?;
        if current != last_tail {
            if current.len() > last_len && current.starts_with(&last_tail) {
                print!("{}", &current[last_len..]);
            } else if !current.is_empty() {
                println!("{}", current);
            }
            last_len = current.len();
            last_tail = current;
        }
    }
}

fn handle_compose(args: &[String]) -> Result<i32> {
    let mut i = 0;
    let mut project_override: Option<String> = None;
    let mut file_override: Option<String> = None;
    let mut dir_override: Option<String> = None;

    while i < args.len() {
        match args[i].as_str() {
            "-f" | "--file" => {
                if i + 1 < args.len() {
                    file_override = Some(args[i + 1].clone());
                    i += 2;
                    continue;
                }
            }
            "-p" | "--project-name" => {
                if i + 1 < args.len() {
                    project_override = Some(args[i + 1].clone());
                    i += 2;
                    continue;
                }
            }
            "--project-directory" => {
                if i + 1 < args.len() {
                    dir_override = Some(args[i + 1].clone());
                    i += 2;
                    continue;
                }
            }
            "--version" | "-v" | "version" => {
                println!("Docker Compose version v2.29.0-litebox");
                return Ok(0);
            }
            s if s.starts_with('-') => {
                i += 1;
                continue;
            }
            _ => break,
        }
        i += 1;
    }

    if i >= args.len() {
        println!("LiteBox Docker Compose Compatibility Layer (Zero-VM Native Engine)");
        println!("Supported: up, down, start, stop, restart, ps, logs, exec, run, build, pull, version");
        return Ok(0);
    }

    let sub = args[i].as_str();
    let rest = &args[i + 1..];

    match sub {
        "version" => {
            println!("Docker Compose version v2.29.0-litebox");
            Ok(0)
        }
        "build" | "pull" => {
            println!(
                "[LiteBox] Native macOS Homebrew runtimes are used directly — no container {} required.",
                sub
            );
            Ok(0)
        }
        "up" | "start" => {
            let proj = find_or_auto_register_project(
                project_override.as_deref(),
                file_override.as_deref(),
                dir_override.as_deref(),
            )?;
            let mut target_services: Vec<String> = Vec::new();
            let mut j = 0;
            while j < rest.len() {
                let a = rest[j].as_str();
                if matches!(a, "--scale" | "--timeout" | "-t") {
                    j += 2;
                    continue;
                }
                if !a.starts_with('-') {
                    target_services.push(normalize_service_alias(a));
                }
                j += 1;
            }

            if target_services.is_empty() {
                let st = services::start_project(&proj)?;
                for s in &st.services {
                    if s.metrics.running {
                        println!(
                            " ✔ Container {}-{}  Started ({})",
                            proj.id,
                            s.name.replace(':', "-"),
                            s.endpoint
                        );
                    }
                }
            } else {
                for svc in target_services {
                    services::start_service(&proj, &svc)?;
                    println!(" ✔ Container {}-{}  Started", proj.id, svc);
                }
            }
            Ok(0)
        }
        "down" | "stop" => {
            let proj = find_or_auto_register_project(
                project_override.as_deref(),
                file_override.as_deref(),
                dir_override.as_deref(),
            )?;
            let target_services: Vec<String> = rest
                .iter()
                .filter(|a| !a.starts_with('-'))
                .map(|a| normalize_service_alias(a))
                .collect();

            if target_services.is_empty() {
                services::stop_project(&proj)?;
                println!(" ✔ Project {}  Stopped (0 MB RAM)", proj.id);
            } else {
                for svc in target_services {
                    services::stop_service(&proj.id, &svc)?;
                    println!(" ✔ Container {}-{}  Stopped", proj.id, svc);
                }
            }
            Ok(0)
        }
        "restart" => {
            let proj = find_or_auto_register_project(
                project_override.as_deref(),
                file_override.as_deref(),
                dir_override.as_deref(),
            )?;
            let target_services: Vec<String> = rest
                .iter()
                .filter(|a| !a.starts_with('-'))
                .map(|a| normalize_service_alias(a))
                .collect();

            if target_services.is_empty() {
                services::stop_project(&proj)?;
                services::start_project(&proj)?;
                println!(" ✔ Project {}  Restarted", proj.id);
            } else {
                for svc in target_services {
                    services::stop_service(&proj.id, &svc)?;
                    services::start_service(&proj, &svc)?;
                    println!(" ✔ Container {}-{}  Restarted", proj.id, svc);
                }
            }
            Ok(0)
        }
        "ps" => {
            let proj = find_or_auto_register_project(
                project_override.as_deref(),
                file_override.as_deref(),
                dir_override.as_deref(),
            )?;
            let st = services::project_status(&proj)?;
            let show_all = rest.iter().any(|a| a == "-a" || a == "--all");
            let quiet = rest.iter().any(|a| a == "-q" || a == "--quiet");
            let json_mode = rest
                .windows(2)
                .any(|w| w[0] == "--format" && w[1].contains("json"))
                || rest.iter().any(|a| a == "--format=json");
            print_ps_table(&[st], show_all, quiet, json_mode);
            Ok(0)
        }
        "logs" => {
            let proj = find_or_auto_register_project(
                project_override.as_deref(),
                file_override.as_deref(),
                dir_override.as_deref(),
            )?;
            let mut follow = false;
            let mut lines = 120usize;
            let mut service = "all".to_string();
            let mut j = 0;
            while j < rest.len() {
                match rest[j].as_str() {
                    "-f" | "--follow" => follow = true,
                    "-n" | "--tail" => {
                        if j + 1 < rest.len() {
                            lines = rest[j + 1].parse().unwrap_or(120);
                            j += 1;
                        }
                    }
                    s if s.starts_with("--tail=") => {
                        lines = s.trim_start_matches("--tail=").parse().unwrap_or(120);
                    }
                    s if !s.starts_with('-') => {
                        service = normalize_service_alias(s);
                    }
                    _ => {}
                }
                j += 1;
            }
            stream_logs(&proj.id, &service, lines, follow)
        }
        "exec" | "run" => {
            let proj = find_or_auto_register_project(
                project_override.as_deref(),
                file_override.as_deref(),
                dir_override.as_deref(),
            )?;
            let mut extra_env: HashMap<String, String> = HashMap::new();
            let mut workdir: Option<String> = None;
            let mut j = 0;
            while j < rest.len() {
                let a = rest[j].as_str();
                if matches!(a, "-e" | "--env") && j + 1 < rest.len() {
                    if let Some((k, v)) = rest[j + 1].split_once('=') {
                        extra_env.insert(k.to_string(), v.to_string());
                    }
                    j += 2;
                    continue;
                }
                if matches!(a, "-w" | "--workdir") && j + 1 < rest.len() {
                    workdir = Some(rest[j + 1].clone());
                    j += 2;
                    continue;
                }
                if matches!(a, "-u" | "--user" | "--index" | "--name" | "--entrypoint")
                    && j + 1 < rest.len()
                {
                    j += 2;
                    continue;
                }
                if a.starts_with('-') {
                    j += 1;
                    continue;
                }
                break;
            }
            if j >= rest.len() {
                bail!("Usage: docker compose {} <service> <command...>", sub);
            }
            let svc = &rest[j];
            let cmd_args = &rest[j + 1..];
            exec_in_service(&proj, svc, &extra_env, workdir.as_deref(), cmd_args)
        }
        other => {
            bail!(
                "docker compose '{}' is not supported by LiteBox Native Engine. Supported: up, down, start, stop, restart, ps, logs, exec, run, build, pull.",
                other
            )
        }
    }
}

pub fn handle_docker_cli(invoked_as_compose: bool, args: &[String]) -> Result<i32> {
    if invoked_as_compose {
        return handle_compose(args);
    }

    if args.is_empty() {
        println!("LiteBox Native Docker CLI (Zero-VM Engine)");
        println!("Supported: compose, ps, start, stop, restart, logs, exec, inspect, images, network, volume, version, info");
        return Ok(0);
    }

    match args[0].as_str() {
        "compose" => handle_compose(&args[1..]),
        "--version" | "-v" | "version" => {
            println!("Docker version 27.0.0-litebox, build native (LiteBox Zero-VM Engine)");
            Ok(0)
        }
        "info" => {
            let st = services::global_status()?;
            println!("Server: LiteBox Native Engine (Zero-VM macOS)");
            println!(" Containers Running: {}", st.running_projects);
            println!(" Total Memory: {:.1} MiB", st.total_ram_mb);
            println!(" Operating System: macOS (Native Homebrew Runtimes)");
            Ok(0)
        }
        "ps" => {
            let rest = &args[1..];
            let show_all = rest.iter().any(|a| a == "-a" || a == "--all");
            let quiet = rest.iter().any(|a| a == "-q" || a == "--quiet");
            let json_mode = rest
                .windows(2)
                .any(|w| w[0] == "--format" && w[1].contains("json"))
                || rest.iter().any(|a| a == "--format=json");
            let global = services::global_status()?;
            print_ps_table(&global.projects, show_all, quiet, json_mode);
            Ok(0)
        }
        "start" => {
            for target in args[1..].iter().filter(|a| !a.starts_with('-')) {
                let (proj, svc) = resolve_container_target(target)?;
                services::start_service(&proj, &svc)?;
                println!("{}", target);
            }
            Ok(0)
        }
        "stop" | "kill" => {
            for target in args[1..].iter().filter(|a| !a.starts_with('-')) {
                let (proj, svc) = resolve_container_target(target)?;
                services::stop_service(&proj.id, &svc)?;
                println!("{}", target);
            }
            Ok(0)
        }
        "restart" => {
            for target in args[1..].iter().filter(|a| !a.starts_with('-')) {
                let (proj, svc) = resolve_container_target(target)?;
                services::stop_service(&proj.id, &svc)?;
                services::start_service(&proj, &svc)?;
                println!("{}", target);
            }
            Ok(0)
        }
        "logs" => {
            let rest = &args[1..];
            let mut follow = false;
            let mut lines = 120usize;
            let mut target: Option<String> = None;
            let mut j = 0;
            while j < rest.len() {
                match rest[j].as_str() {
                    "-f" | "--follow" => follow = true,
                    "-n" | "--tail" => {
                        if j + 1 < rest.len() {
                            lines = rest[j + 1].parse().unwrap_or(120);
                            j += 1;
                        }
                    }
                    s if s.starts_with("--tail=") => {
                        lines = s.trim_start_matches("--tail=").parse().unwrap_or(120);
                    }
                    s if !s.starts_with('-') => target = Some(s.to_string()),
                    _ => {}
                }
                j += 1;
            }
            let t = target.ok_or_else(|| anyhow::anyhow!("Usage: docker logs <container>"))?;
            let (proj, svc) = resolve_container_target(&t)?;
            stream_logs(&proj.id, &svc, lines, follow)
        }
        "exec" => {
            let rest = &args[1..];
            let mut extra_env: HashMap<String, String> = HashMap::new();
            let mut workdir: Option<String> = None;
            let mut j = 0;
            while j < rest.len() {
                let a = rest[j].as_str();
                if matches!(a, "-e" | "--env") && j + 1 < rest.len() {
                    if let Some((k, v)) = rest[j + 1].split_once('=') {
                        extra_env.insert(k.to_string(), v.to_string());
                    }
                    j += 2;
                    continue;
                }
                if matches!(a, "-w" | "--workdir") && j + 1 < rest.len() {
                    workdir = Some(rest[j + 1].clone());
                    j += 2;
                    continue;
                }
                if matches!(a, "-u" | "--user") && j + 1 < rest.len() {
                    j += 2;
                    continue;
                }
                if a.starts_with('-') {
                    j += 1;
                    continue;
                }
                break;
            }
            if j >= rest.len() {
                bail!("Usage: docker exec <container> <command...>");
            }
            let (proj, svc) = resolve_container_target(&rest[j])?;
            let cmd_args = &rest[j + 1..];
            exec_in_service(&proj, &svc, &extra_env, workdir.as_deref(), cmd_args)
        }
        "inspect" => {
            let target = args[1..]
                .iter()
                .find(|a| !a.starts_with('-'))
                .ok_or_else(|| anyhow::anyhow!("Usage: docker inspect <container>"))?;
            let (proj, svc) = resolve_container_target(target)?;
            let st = services::project_status(&proj)?;
            let svc_st = st.services.iter().find(|s| s.name == svc);
            println!("{}", serde_json::to_string_pretty(&json!([svc_st]))?);
            Ok(0)
        }
        "images" => {
            let report = detect_all();
            println!("{:<22} {:<16} PATH", "REPOSITORY", "TAG");
            for php in &report.php_versions {
                if php.installed {
                    println!("{:<22} {:<16} {}", "litebox/php", php.name.replace("php ", ""), php.path);
                }
            }
            for item in [&report.mysql, &report.postgres, &report.redis, &report.mailpit] {
                if item.installed {
                    println!(
                        "{:<22} {:<16} {}",
                        format!("litebox/{}", item.name.to_ascii_lowercase()),
                        "native",
                        item.path
                    );
                }
            }
            Ok(0)
        }
        "volume" if args.get(1).map(|s| s.as_str()) == Some("ls") => {
            let reg = load_registry()?;
            println!("{:<12} {:<24} MOUNTPOINT", "DRIVER", "VOLUME NAME");
            for p in &reg.projects {
                if let Ok(dirs) = project_dirs_readonly(&p.id) {
                    println!("{:<12} {:<24} {}", "local-ssd", format!("{}_data", p.id), dirs.base.display());
                }
            }
            Ok(0)
        }
        "network" if args.get(1).map(|s| s.as_str()) == Some("ls") => {
            println!("{:<14} {:<22} {:<10} SCOPE", "NETWORK ID", "NAME", "DRIVER");
            println!("{:<14} {:<22} {:<10} local", "litebox00001", "litebox_native", "host");
            Ok(0)
        }
        "build" | "pull" => {
            println!(
                "[LiteBox] Native macOS Homebrew runtimes are used directly — no container {} required.",
                args[0]
            );
            Ok(0)
        }
        other => {
            bail!(
                "docker '{}' is not supported by LiteBox Native Engine. Use `docker compose up/down/ps/logs/exec` or `docker ps/exec/logs/start/stop`.",
                other
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_service_alias() {
        assert_eq!(normalize_service_alias("app"), "php");
        assert_eq!(normalize_service_alias("laravel.test"), "php");
        assert_eq!(normalize_service_alias("db"), "mysql");
        assert_eq!(normalize_service_alias("mariadb"), "mysql");
        assert_eq!(normalize_service_alias("pgsql"), "postgres");
        assert_eq!(normalize_service_alias("cache"), "redis");
        assert_eq!(normalize_service_alias("pma"), "phpmyadmin");
    }
}
