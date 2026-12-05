use crate::compose;
use crate::config::{
    add_or_update_project, collect_registered_ports, ensure_project_dirs, find_free_port,
    litebox_home, load_registry, project_dirs_readonly, remove_project, slugify, MailpitConfig,
    MysqlConfig, PhpConfig, PhpMyAdminConfig, PostgresConfig, ProjectConfig, RedisConfig,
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
        for profile in [".zshrc", ".zprofile", ".bash_profile", ".bashrc"] {
            let p = home.join(profile);
            if profile == ".zshrc" || profile == ".zprofile" || p.exists() {
                let _ = update_shell_profile(&p, true);
            }
        }
    }

    // Also link /usr/local/bin/docker & docker-compose so #!/bin/bash .command scripts
    // (which ignore ~/.zshrc) resolve to LiteBox instead of a stopped OrbStack/Docker VM.
    // Back up any previous symlink targets so uninstall restores them cleanly.
    let docker_shim = bin_dir.join("docker");
    let compose_shim = bin_dir.join("docker-compose");
    let backup_file = bin_dir.join("usr_local_backup.json");
    let mut backups: HashMap<String, String> = fs::read_to_string(&backup_file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut need_admin = false;
    for (sys_path, shim_target) in [
        ("/usr/local/bin/docker", &docker_shim),
        ("/usr/local/bin/docker-compose", &compose_shim),
    ] {
        let p = Path::new(sys_path);
        if let Ok(existing_target) = fs::read_link(p) {
            if existing_target != *shim_target && !backups.contains_key(sys_path) {
                backups.insert(
                    sys_path.to_string(),
                    existing_target.to_string_lossy().to_string(),
                );
            }
        }
        if fs::read_link(p).ok().as_deref() != Some(shim_target.as_path()) {
            let _ = fs::remove_file(p);
            if symlink(shim_target, p).is_err() {
                need_admin = true;
            }
        }
    }
    if !backups.is_empty() {
        let _ = fs::write(&backup_file, serde_json::to_string_pretty(&backups)?);
    }
    if need_admin {
        let sh_cmd = format!(
            "mkdir -p /usr/local/bin && ln -sfn '{}' /usr/local/bin/docker && ln -sfn '{}' /usr/local/bin/docker-compose",
            docker_shim.display().to_string().replace('\'', "'\\''"),
            compose_shim.display().to_string().replace('\'', "'\\''"),
        );
        let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                &format!("do shell script \"{}\" with administrator privileges", escaped),
            ])
            .output();
    }

    docker_compat_status()
}

pub fn uninstall_docker_compat() -> Result<DockerCompatStatus> {
    let bin_dir = shim_bin_dir()?;
    let backup_file = bin_dir.join("usr_local_backup.json");
    let backups: HashMap<String, String> = fs::read_to_string(&backup_file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut restore_cmds: Vec<String> = Vec::new();
    for name in ["docker", "docker-compose"] {
        let sys_path = format!("/usr/local/bin/{}", name);
        let shim_path = bin_dir.join(name);
        if fs::read_link(&sys_path).ok().as_deref() == Some(shim_path.as_path()) {
            if let Some(orig) = backups.get(&sys_path) {
                let _ = fs::remove_file(&sys_path);
                if symlink(orig, &sys_path).is_err() {
                    restore_cmds.push(format!(
                        "ln -sfn '{}' '{}'",
                        orig.replace('\'', "'\\''"),
                        sys_path
                    ));
                }
            } else if fs::remove_file(&sys_path).is_err() {
                restore_cmds.push(format!("rm -f '{}'", sys_path));
            }
        }
        if shim_path.exists() || shim_path.symlink_metadata().is_ok() {
            let _ = fs::remove_file(&shim_path);
        }
    }
    if !restore_cmds.is_empty() {
        let sh_cmd = restore_cmds.join(" && ");
        let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                &format!("do shell script \"{}\" with administrator privileges", escaped),
            ])
            .output();
    }
    let _ = fs::remove_file(&backup_file);

    if let Some(home) = dirs::home_dir() {
        for profile in [".zshrc", ".zprofile", ".bash_profile", ".bashrc"] {
            let _ = update_shell_profile(&home.join(profile), false);
        }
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
            minio: Default::default(),
            meilisearch: Default::default(),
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
        "config" => {
            let proj = find_or_auto_register_project(
                project_override.as_deref(),
                file_override.as_deref(),
                dir_override.as_deref(),
            )?;
            println!("{}", serde_json::to_string_pretty(&proj)?);
            Ok(0)
        }
        "rm" => {
            let proj = find_or_auto_register_project(
                project_override.as_deref(),
                file_override.as_deref(),
                dir_override.as_deref(),
            )?;
            let _ = services::stop_project(&proj);
            let delete_data = rest.iter().any(|a| a == "-v" || a == "--volumes");
            remove_project(&proj.id, delete_data)?;
            println!(" ✔ Removed project {}", proj.id);
            Ok(0)
        }
        other => {
            bail!(
                "docker compose '{}' is not supported by LiteBox Native Engine. Supported: up, down, start, stop, restart, ps, logs, exec, run, rm, config, build, pull.",
                other
            )
        }
    }
}

#[derive(Debug, Default)]
struct ParsedDockerRun {
    detached: bool,
    remove_after: bool,
    name: Option<String>,
    ports: Vec<(u16, u16)>, // (host_port, container_port)
    volumes: Vec<(String, String)>, // (host_path, container_path)
    env: HashMap<String, String>,
    workdir: Option<String>,
    image: String,
    cmd: Vec<String>,
}

fn parse_port_pair(spec: &str) -> Option<(u16, u16)> {
    let clean = spec.split('/').next().unwrap_or(spec);
    let parts: Vec<&str> = clean.split(':').collect();
    match parts.len() {
        1 => {
            let p = parts[0].parse::<u16>().ok()?;
            Some((p, p))
        }
        2 => Some((parts[0].parse().ok()?, parts[1].parse().ok()?)),
        3 => Some((parts[1].parse().ok()?, parts[2].parse().ok()?)),
        _ => None,
    }
}

fn parse_docker_run_args(args: &[String]) -> Result<ParsedDockerRun> {
    let mut out = ParsedDockerRun::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-d" | "--detach" => out.detached = true,
            "--rm" => out.remove_after = true,
            "-i" | "-t" | "-it" | "-ti" | "--interactive" | "--tty" | "--init" => {}
            "--name" if i + 1 < args.len() => {
                out.name = Some(args[i + 1].clone());
                i += 1;
            }
            s if s.starts_with("--name=") => {
                out.name = Some(s.trim_start_matches("--name=").to_string());
            }
            "-p" | "--publish" if i + 1 < args.len() => {
                if let Some(pair) = parse_port_pair(&args[i + 1]) {
                    out.ports.push(pair);
                }
                i += 1;
            }
            "-v" | "--volume" if i + 1 < args.len() => {
                if let Some((h, c)) = args[i + 1].split_once(':') {
                    let c_clean = c.split(':').next().unwrap_or(c);
                    out.volumes.push((h.to_string(), c_clean.to_string()));
                }
                i += 1;
            }
            "-e" | "--env" if i + 1 < args.len() => {
                if let Some((k, v)) = args[i + 1].split_once('=') {
                    out.env.insert(k.to_string(), v.to_string());
                }
                i += 1;
            }
            "-w" | "--workdir" if i + 1 < args.len() => {
                out.workdir = Some(args[i + 1].clone());
                i += 1;
            }
            "--network" | "--restart" | "--platform" | "--user" | "-u" | "--entrypoint"
            | "--hostname" | "-h" | "--memory" | "-m" | "--cpus" | "--env-file" | "--tmpfs"
            | "--mount" | "--label" | "-l" | "--add-host" | "--cap-add" | "--cap-drop"
            | "--ulimit" | "--log-driver" | "--log-opt" | "--health-cmd" | "--shm-size"
            | "--pid" | "--ipc" | "--pull" | "--stop-signal" | "--stop-timeout"
                if i + 1 < args.len() =>
            {
                i += 1;
            }
            s if s.starts_with('-') => {}
            _ => {
                out.image = a.to_string();
                if i + 1 < args.len() {
                    out.cmd = args[i + 1..].to_vec();
                }
                break;
            }
        }
        i += 1;
    }
    if out.image.is_empty() {
        bail!("Usage: docker run [OPTIONS] IMAGE [COMMAND] [ARG...]");
    }
    Ok(out)
}

fn handle_docker_run(args: &[String]) -> Result<i32> {
    let parsed = parse_docker_run_args(args)?;
    let img = parsed.image.to_ascii_lowercase();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mount_host_dir = parsed
        .volumes
        .first()
        .map(|(h, _)| {
            if h == "." {
                cwd.clone()
            } else {
                PathBuf::from(h)
            }
        })
        .filter(|p| p.exists())
        .unwrap_or_else(|| cwd.clone());

    // 1. One-shot CLI tool containers (composer, node, npm, python, php-cli, etc.)
    if !parsed.detached && !parsed.cmd.is_empty() {
        let prefix = homebrew_prefix();
        let path_env = format!(
            "{}/bin:{}/sbin:/usr/local/bin:{}",
            prefix.display(),
            prefix.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let status = Command::new(&parsed.cmd[0])
            .args(&parsed.cmd[1..])
            .current_dir(&mount_host_dir)
            .env("PATH", path_env)
            .envs(&parsed.env)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .with_context(|| {
                format!(
                    "Failed to run '{}' natively for image '{}'",
                    parsed.cmd[0], parsed.image
                )
            })?;
        return Ok(status.code().unwrap_or(1));
    }

    // 2. Native persistent service containers (mysql, postgres, redis, mailpit, phpmyadmin, php)
    let reg = load_registry().unwrap_or_default();
    let reserved = collect_registered_ports(&reg, None);
    let base_name = parsed
        .name
        .clone()
        .unwrap_or_else(|| {
            img.split('/')
                .next_back()
                .unwrap_or("app")
                .split(':')
                .next()
                .unwrap_or("app")
                .to_string()
        });
    let proj_id = slugify(&base_name);

    let mut php = PhpConfig {
        enabled: false,
        ..PhpConfig::default()
    };
    let mut mysql = MysqlConfig {
        enabled: false,
        ..MysqlConfig::default()
    };
    let mut postgres = PostgresConfig::default();
    let mut redis = RedisConfig::default();
    let mut mailpit = MailpitConfig::default();
    let mut phpmyadmin = PhpMyAdminConfig::default();

    let first_port = parsed.ports.first().map(|(h, _)| *h);
    let mut matched_service = None;

    if img.contains("mysql") || img.contains("mariadb") {
        mysql.enabled = true;
        mysql.port = first_port.unwrap_or_else(|| find_free_port(3306, &reserved));
        if let Some(db) = parsed
            .env
            .get("MYSQL_DATABASE")
            .or_else(|| parsed.env.get("MARIADB_DATABASE"))
        {
            if !db.is_empty() {
                mysql.database = db.clone();
            }
        }
        matched_service = Some("mysql");
    } else if img.contains("postgres") {
        postgres.enabled = true;
        postgres.port = first_port.unwrap_or_else(|| find_free_port(5432, &reserved));
        if let Some(db) = parsed.env.get("POSTGRES_DB") {
            if !db.is_empty() {
                postgres.database = db.clone();
            }
        }
        if let Some(u) = parsed.env.get("POSTGRES_USER") {
            if !u.is_empty() {
                postgres.user = u.clone();
            }
        }
        matched_service = Some("postgres");
    } else if img.contains("redis") || img.contains("valkey") {
        redis.enabled = true;
        redis.port = first_port.unwrap_or_else(|| find_free_port(6379, &reserved));
        matched_service = Some("redis");
    } else if img.contains("mailpit") || img.contains("mailhog") {
        mailpit.enabled = true;
        mailpit.smtp_port = parsed
            .ports
            .iter()
            .find(|(_, c)| *c == 1025)
            .map(|(h, _)| *h)
            .unwrap_or_else(|| find_free_port(1025, &reserved));
        mailpit.ui_port = parsed
            .ports
            .iter()
            .find(|(_, c)| *c == 8025)
            .map(|(h, _)| *h)
            .unwrap_or_else(|| find_free_port(8025, &reserved));
        matched_service = Some("mailpit");
    } else if img.contains("phpmyadmin") {
        phpmyadmin.enabled = true;
        phpmyadmin.port = first_port.unwrap_or_else(|| find_free_port(8080, &reserved));
        matched_service = Some("phpmyadmin");
    } else if img.contains("php")
        || img.contains("nginx")
        || img.contains("apache")
        || img.contains("httpd")
        || mount_host_dir.join("index.php").is_file()
        || mount_host_dir.join("public/index.php").is_file()
        || mount_host_dir.join("composer.json").is_file()
        || mount_host_dir.join("artisan").is_file()
        || mount_host_dir.join("spark").is_file()
        || mount_host_dir.join("wp-config.php").is_file()
        || mount_host_dir.join("app/Config/Paths.php").is_file()
    {
        php.enabled = true;
        php.port = first_port.unwrap_or_else(|| find_free_port(8000, &reserved));
        matched_service = Some("php");
    }

    let Some(svc_kind) = matched_service else {
        bail!(
            "Image '{}' requires a Linux VM or an explicit native command (e.g. `docker run --rm -v $(pwd):/app {} <cmd>`). LiteBox natively runs PHP, MySQL, PostgreSQL, Redis, Mailpit, and phpMyAdmin without a VM.",
            parsed.image,
            parsed.image
        );
    };

    let cfg = ProjectConfig {
        id: proj_id.clone(),
        name: base_name,
        path: mount_host_dir.to_string_lossy().to_string(),
        domain: None,
        auto_sleep_minutes: 0,
        php,
        mysql,
        postgres,
        redis,
        mailpit,
        phpmyadmin,
        minio: Default::default(),
        meilisearch: Default::default(),
        workers: Vec::new(),
    };
    let saved = add_or_update_project(cfg)?;
    services::start_service(&saved, svc_kind)?;
    println!("{}", short_container_id(&saved.id, svc_kind));
    Ok(0)
}

fn resolve_cp_path(spec: &str) -> Result<PathBuf> {
    if let Some((container, inner)) = spec.split_once(':') {
        let (proj, svc) = resolve_container_target(container)?;
        let dirs = project_dirs_readonly(&proj.id)?;
        let trimmed = inner.trim_start_matches('/');
        if svc == "mysql" && trimmed.starts_with("var/lib/mysql") {
            let rel = trimmed.trim_start_matches("var/lib/mysql").trim_start_matches('/');
            return Ok(dirs.mysql_data.join(rel));
        }
        let rel = trimmed
            .trim_start_matches("var/www/html")
            .trim_start_matches("var/www")
            .trim_start_matches("app")
            .trim_start_matches('/');
        return Ok(PathBuf::from(&proj.path).join(rel));
    }
    Ok(PathBuf::from(spec))
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<()> {
    if src.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let target = if dst.is_dir() {
            dst.join(src.file_name().unwrap_or_default())
        } else {
            dst.to_path_buf()
        };
        fs::copy(src, target)?;
    }
    Ok(())
}

pub fn handle_docker_cli(invoked_as_compose: bool, args: &[String]) -> Result<i32> {
    if invoked_as_compose {
        return handle_compose(args);
    }

    if args.is_empty() {
        println!("LiteBox Native Docker CLI (Zero-VM Engine)");
        println!("Supported: compose, run, ps, start, stop, restart, rm, logs, exec, cp, stats, top, port, inspect, images, network, volume, system, version, info");
        return Ok(0);
    }

    match args[0].as_str() {
        "compose" => handle_compose(&args[1..]),
        "run" => handle_docker_run(&args[1..]),
        "rm" => {
            let force = args[1..].iter().any(|a| a == "-f" || a == "--force");
            let delete_vol = args[1..].iter().any(|a| a == "-v" || a == "--volumes");
            for target in args[1..].iter().filter(|a| !a.starts_with('-')) {
                match resolve_container_target(target) {
                    Ok((proj, svc)) => {
                        let _ = services::stop_service(&proj.id, &svc);
                        if target == &proj.id
                            || target == &proj.name
                            || slugify(target) == proj.id
                        {
                            let _ = remove_project(&proj.id, delete_vol);
                        }
                        println!("{}", target);
                    }
                    Err(e) => {
                        if !force {
                            return Err(e);
                        }
                    }
                }
            }
            Ok(0)
        }
        "rmi" => {
            for target in args[1..].iter().filter(|a| !a.starts_with('-')) {
                println!("Untagged: {} (LiteBox native runtime)", target);
            }
            Ok(0)
        }
        "cp" => {
            let positional: Vec<&String> = args[1..].iter().filter(|a| !a.starts_with('-')).collect();
            if positional.len() < 2 {
                bail!("Usage: docker cp <SRC_PATH|CONTAINER:SRC_PATH> <DEST_PATH|CONTAINER:DEST_PATH>");
            }
            let src = resolve_cp_path(positional[0])?;
            let dst = resolve_cp_path(positional[1])?;
            copy_recursive(&src, &dst)?;
            Ok(0)
        }
        "stats" => {
            let global = services::global_status()?;
            println!(
                "{:<14} {:<26} {:<10} {:<16} LIMIT",
                "CONTAINER ID", "NAME", "CPU %", "MEM USAGE"
            );
            for p in &global.projects {
                for s in &p.services {
                    if !s.metrics.running {
                        continue;
                    }
                    println!(
                        "{:<14} {:<26} {:<10} {:<16} {}",
                        short_container_id(&p.config.id, &s.name),
                        format!("{}-{}", p.config.id, s.name.replace(':', "-")),
                        format!("{:.1}%", s.metrics.cpu_percent),
                        format!("{:.1} MiB", s.metrics.rss_mb),
                        s.memory_limit
                    );
                }
            }
            Ok(0)
        }
        "top" => {
            let target = args[1..]
                .iter()
                .find(|a| !a.starts_with('-'))
                .ok_or_else(|| anyhow::anyhow!("Usage: docker top <container>"))?;
            let (proj, svc) = resolve_container_target(target)?;
            let st = services::project_status(&proj)?;
            if let Some(s) = st.services.iter().find(|x| x.name == svc) {
                if let Some(pid) = s.metrics.pid {
                    let out = Command::new("/bin/ps")
                        .args(["-p", &pid.to_string(), "-o", "uid,pid,ppid,pcpu,rss,etime,comm"])
                        .output()?;
                    print!("{}", String::from_utf8_lossy(&out.stdout));
                    return Ok(0);
                }
            }
            bail!("Container '{}' is not running.", target);
        }
        "port" => {
            let target = args[1..]
                .iter()
                .find(|a| !a.starts_with('-'))
                .ok_or_else(|| anyhow::anyhow!("Usage: docker port <container>"))?;
            let (proj, svc) = resolve_container_target(target)?;
            let st = services::project_status(&proj)?;
            if let Some(s) = st.services.iter().find(|x| x.name == svc) {
                if s.port > 0 {
                    println!("{}/tcp -> 127.0.0.1:{}", s.port, s.port);
                }
            }
            Ok(0)
        }
        "system" => match args.get(1).map(|s| s.as_str()) {
            Some("df") => {
                let global = services::global_status()?;
                println!("{:<18} {:<10} {:<10} SIZE", "TYPE", "TOTAL", "ACTIVE");
                println!(
                    "{:<18} {:<10} {:<10} {:.1} MB",
                    "LiteBox Projects",
                    global.projects.len(),
                    global.running_projects,
                    global.total_disk_mb
                );
                Ok(0)
            }
            Some("prune") => {
                let reg = load_registry()?;
                for p in &reg.projects {
                    let _ = services::clear_logs(&p.id, "all");
                }
                println!("Cleared LiteBox service logs across {} project(s).", reg.projects.len());
                Ok(0)
            }
            _ => {
                println!("Usage: docker system [df|prune]");
                Ok(0)
            }
        },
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
        "volume" => match args.get(1).map(|s| s.as_str()) {
            Some("ls") => {
                let reg = load_registry()?;
                println!("{:<12} {:<24} MOUNTPOINT", "DRIVER", "VOLUME NAME");
                for p in &reg.projects {
                    if let Ok(dirs) = project_dirs_readonly(&p.id) {
                        println!("{:<12} {:<24} {}", "local-ssd", format!("{}_data", p.id), dirs.base.display());
                    }
                }
                Ok(0)
            }
            Some("inspect") => {
                let name = args.get(2).map(|s| s.trim_end_matches("_data")).unwrap_or("");
                let reg = load_registry()?;
                let proj = crate::config::find_project(&reg, name)?;
                let dirs = project_dirs_readonly(&proj.id)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!([{
                        "Name": format!("{}_data", proj.id),
                        "Driver": "local-ssd",
                        "Mountpoint": dirs.base.to_string_lossy()
                    }]))?
                );
                Ok(0)
            }
            _ => {
                println!("Usage: docker volume [ls|inspect]");
                Ok(0)
            }
        },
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

    #[test]
    fn test_parse_docker_run_args_mysql_and_oneshot() {
        let args: Vec<String> = vec![
            "-d", "--name", "shop-db", "-p", "3307:3306", "-e", "MYSQL_DATABASE=shop", "mysql:8",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let parsed = parse_docker_run_args(&args).unwrap();
        assert!(parsed.detached);
        assert_eq!(parsed.name.as_deref(), Some("shop-db"));
        assert_eq!(parsed.ports, vec![(3307, 3306)]);
        assert_eq!(parsed.env.get("MYSQL_DATABASE").map(String::as_str), Some("shop"));
        assert_eq!(parsed.image, "mysql:8");

        let one: Vec<String> = vec!["--rm", "-v", "/tmp:/app", "composer", "install", "--no-dev"]
            .into_iter()
            .map(String::from)
            .collect();
        let p2 = parse_docker_run_args(&one).unwrap();
        assert!(p2.remove_after);
        assert_eq!(p2.image, "composer");
        assert_eq!(p2.cmd, vec!["install", "--no-dev"]);

        let tmpfs_case: Vec<String> = vec![
            "--name=demo_web-app",
            "-d",
            "--rm",
            "--tmpfs",
            "/tmp",
            "--tmpfs",
            "/var/log/writable/cache:uid=0,gid=0,mode=1777",
            "-p",
            "80:80",
            "-v",
            "/tmp:/www/public/",
            "harbor.example.com/app/website:latest",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let p3 = parse_docker_run_args(&tmpfs_case).unwrap();
        assert!(p3.detached);
        assert_eq!(p3.name.as_deref(), Some("demo_web-app"));
        assert_eq!(p3.ports, vec![(80, 80)]);
        assert_eq!(p3.image, "harbor.example.com/app/website:latest");
    }
}
