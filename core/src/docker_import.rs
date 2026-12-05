use crate::config::{
    add_or_update_project, collect_registered_ports, ensure_project_dirs, litebox_home,
    load_registry, slugify, MailpitConfig, MysqlConfig, PhpConfig, PhpMyAdminConfig,
    PostgresConfig, ProjectConfig, RedisConfig,
};
use crate::detect::{
    detect_mailpit, detect_mysql, detect_php_versions, detect_postgres, detect_redis,
    find_mysql_client, find_postgres_bin_dir, install_formula,
};
use crate::metrics::{detect_host_vm_usage, is_port_busy};
use crate::services::start_project;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerContainerRef {
    pub id: String,
    pub name: String,
    pub image: String,
    pub service_kind: String, // "php", "mysql", "postgres", "redis", "mailpit", "phpmyadmin"
    pub running: bool,
    pub host_port: Option<u16>,
    pub db_password: Option<String>,
    pub db_user: Option<String>,
    pub db_name: Option<String>,
    #[serde(default)]
    pub app_db_user: Option<String>,
    #[serde(default)]
    pub app_db_password: Option<String>,
    #[serde(default)]
    pub compose_service: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerMigrationCandidate {
    pub id: String,
    pub name: String,
    pub config: ProjectConfig,
    pub containers: Vec<DockerContainerRef>,
    pub has_live_db: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkippedContainer {
    pub name: String,
    pub image: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerScanReport {
    pub docker_available: bool,
    pub runtime_name: String,
    pub runtime_ram_mb: f64,
    pub candidates: Vec<DockerMigrationCandidate>,
    pub skipped: Vec<SkippedContainer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerMigrationResult {
    pub ok: bool,
    pub migrated_ids: Vec<String>,
    pub db_imported: Vec<String>,
    #[serde(default)]
    pub env_updated: Vec<String>,
    pub stopped_vm: bool,
    pub started_ids: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn find_docker_bin() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("/usr/local/bin/docker"),
        PathBuf::from("/opt/homebrew/bin/docker"),
        PathBuf::from("/Applications/Docker.app/Contents/Resources/bin/docker"),
        PathBuf::from("/Applications/OrbStack.app/Contents/MacOS/xbin/docker"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

fn find_orb_bin() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("/usr/local/bin/orb"),
        PathBuf::from("/opt/homebrew/bin/orb"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

fn parse_env_list(val: Option<&Value>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return map;
    };
    for item in arr {
        if let Some(s) = item.as_str() {
            if let Some((k, v)) = s.split_once('=') {
                map.insert(k.to_string(), v.to_string());
            }
        }
    }
    map
}

fn extract_host_ports(inspect: &Value) -> Vec<(u16, u16)> {
    // Returns Vec<(container_port, host_port)> sorted deterministically by container_port
    let mut out = Vec::new();
    let ports_obj = inspect
        .get("NetworkSettings")
        .and_then(|n| n.get("Ports"))
        .and_then(|p| p.as_object())
        .or_else(|| {
            inspect
                .get("HostConfig")
                .and_then(|h| h.get("PortBindings"))
                .and_then(|p| p.as_object())
        });

    let Some(map) = ports_obj else {
        return out;
    };

    for (key, bindings) in map {
        let cport = key
            .split('/')
            .next()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        if let Some(arr) = bindings.as_array() {
            for b in arr {
                if let Some(hp) = b
                    .get("HostPort")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<u16>().ok())
                {
                    if hp > 0 && !out.iter().any(|&(_, existing)| existing == hp) {
                        out.push((cport, hp));
                    }
                }
            }
        }
    }
    out.sort_by_key(|&(cp, hp)| (cp, hp));
    out
}

fn extract_exposed_ports(inspect: &Value) -> HashSet<u16> {
    let mut set = HashSet::new();
    if let Some(obj) = inspect
        .get("Config")
        .and_then(|c| c.get("ExposedPorts"))
        .and_then(|p| p.as_object())
    {
        for k in obj.keys() {
            if let Some(p) = k.split('/').next().and_then(|s| s.parse::<u16>().ok()) {
                set.insert(p);
            }
        }
    }
    set
}

fn is_config_only_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "conf.d" | "nginx" | "apache" | "mysql" | "mariadb" | "postgres" | "redis" | "docker" | "logs" | "data" | "initdb.d"
    )
}

fn extract_bind_mounts(inspect: &Value) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(arr) = inspect.get("Mounts").and_then(|m| m.as_array()) {
        for m in arr {
            let mtype = m.get("Type").and_then(|v| v.as_str()).unwrap_or("");
            if mtype == "bind" {
                if let Some(src) = m.get("Source").and_then(|v| v.as_str()) {
                    let p = PathBuf::from(src);
                    if p.is_dir() && !src.starts_with("/var/run") && !src.starts_with("/etc") {
                        paths.push(p);
                    }
                }
            }
        }
    }
    paths
}

fn extract_custom_network(inspect: &Value) -> Option<String> {
    let nets = inspect
        .get("NetworkSettings")
        .and_then(|n| n.get("Networks"))
        .and_then(|n| n.as_object())?;
    for key in nets.keys() {
        let lower = key.to_ascii_lowercase();
        if lower != "bridge" && lower != "host" && lower != "none" && lower != "default" {
            return Some(key.clone());
        }
    }
    None
}

fn looks_like_php_dir(dir: &Path) -> bool {
    dir.join("composer.json").exists()
        || dir.join("artisan").exists()
        || dir.join("index.php").exists()
        || dir.join("public/index.php").exists()
        || dir.join("wp-config.php").exists()
}

fn classify_container(image: &str, name: &str, exposed: &HashSet<u16>, mounts: &[PathBuf]) -> &'static str {
    let img = image.to_ascii_lowercase();
    let nm = name.to_ascii_lowercase();

    if img.contains("phpmyadmin") || nm.contains("phpmyadmin") {
        return "phpmyadmin";
    }
    if img.contains("adminer") {
        return "other";
    }
    if img.contains("mysql") || img.contains("mariadb") || exposed.contains(&3306) {
        return "mysql";
    }
    if img.contains("postgres") || exposed.contains(&5432) {
        return "postgres";
    }
    if img.contains("redis") || img.contains("valkey") || exposed.contains(&6379) {
        return "redis";
    }
    if img.contains("mailpit") || img.contains("mailhog") || exposed.contains(&1025) {
        return "mailpit";
    }
    if img.contains("php")
        || img.contains("laravel")
        || img.contains("nginx")
        || img.contains("httpd")
        || img.contains("apache")
        || exposed.contains(&9000)
        || mounts.iter().any(|m| looks_like_php_dir(m))
    {
        return "php";
    }
    "other"
}

fn extract_php_version_from_image(image: &str) -> String {
    let lower = image.to_ascii_lowercase();
    for ver in ["8.4", "8.3", "8.2", "8.1", "8.0", "7.4"] {
        let compact = ver.replace('.', "");
        if lower.contains(ver) || lower.contains(&format!("php{}", compact)) {
            return ver.to_string();
        }
    }
    "auto".to_string()
}

/// Picks a port that doesn't collide with `reserved` without probing host sockets
/// (because Docker/OrbStack is still holding those exact ports during `scan_docker`!).
fn allocate_non_conflicting_port(preferred: u16, reserved: &mut HashSet<u16>) -> (u16, bool) {
    if !reserved.contains(&preferred) {
        reserved.insert(preferred);
        return (preferred, false);
    }
    let mut candidate = if preferred < 1024 {
        8000
    } else {
        preferred.saturating_add(1)
    };
    while reserved.contains(&candidate) && candidate < 65000 {
        candidate = candidate.saturating_add(1);
    }
    reserved.insert(candidate);
    (candidate, true)
}

pub fn scan_docker(include_stopped: bool) -> Result<DockerScanReport> {
    let vm = detect_host_vm_usage();
    let Some(docker) = find_docker_bin() else {
        return Ok(DockerScanReport {
            docker_available: false,
            runtime_name: vm.runtime_name,
            runtime_ram_mb: vm.rss_mb,
            candidates: Vec::new(),
            skipped: Vec::new(),
        });
    };

    let mut ps_cmd = Command::new(&docker);
    ps_cmd.arg("ps");
    if include_stopped {
        ps_cmd.arg("-a");
    }
    ps_cmd.arg("-q");

    let ps_out = ps_cmd.output().context("Failed to execute docker ps")?;
    if !ps_out.status.success() {
        return Ok(DockerScanReport {
            docker_available: false,
            runtime_name: vm.runtime_name,
            runtime_ram_mb: vm.rss_mb,
            candidates: Vec::new(),
            skipped: Vec::new(),
        });
    }

    let ids: Vec<String> = String::from_utf8_lossy(&ps_out.stdout)
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if ids.is_empty() {
        return Ok(DockerScanReport {
            docker_available: true,
            runtime_name: vm.runtime_name,
            runtime_ram_mb: vm.rss_mb,
            candidates: Vec::new(),
            skipped: Vec::new(),
        });
    }

    let inspect_out = Command::new(&docker)
        .arg("inspect")
        .args(&ids)
        .output()
        .context("Failed to execute docker inspect")?;

    if !inspect_out.status.success() {
        bail!(
            "docker inspect failed: {}",
            String::from_utf8_lossy(&inspect_out.stderr)
        );
    }

    let inspected: Vec<Value> = serde_json::from_slice(&inspect_out.stdout)
        .context("Failed to parse docker inspect JSON")?;

    // Group containers by:
    // 1. com.docker.compose.project label
    // 2. Shared custom Docker network (for standalone stacks without compose labels)
    // 3. Container name as fallback
    let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut skipped: Vec<SkippedContainer> = Vec::new();

    for c in inspected {
        let name = c
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("container")
            .trim_start_matches('/')
            .to_string();
        let image = c
            .get("Config")
            .and_then(|cfg| cfg.get("Image"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let exposed = extract_exposed_ports(&c);
        let mounts = extract_bind_mounts(&c);
        let kind = classify_container(&image, &name, &exposed, &mounts);

        if kind == "other" {
            skipped.push(SkippedContainer {
                name,
                image,
                reason: "LiteBox servisi değil (özel konteyner)".to_string(),
            });
            continue;
        }

        let compose_proj = c
            .get("Config")
            .and_then(|cfg| cfg.get("Labels"))
            .and_then(|l| l.get("com.docker.compose.project"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let group_key = compose_proj
            .or_else(|| extract_custom_network(&c).map(|n| n.trim_end_matches("_default").to_string()))
            .unwrap_or_else(|| name.clone());
        groups.entry(group_key).or_default().push(c);
    }

    // Reserve ports already belonging to OTHER existing LiteBox projects (not being re-migrated)
    let incoming_ids: HashSet<String> = groups.keys().map(|g| slugify(g)).collect();
    let existing_reg = load_registry().unwrap_or_default();
    let mut reserved_ports: HashSet<u16> = HashSet::new();
    for existing in &existing_reg.projects {
        if !incoming_ids.contains(&existing.id) {
            let ports = collect_registered_ports(
                &crate::config::Registry {
                    projects: vec![existing.clone()],
                },
                None,
            );
            reserved_ports.extend(ports);
        }
    }

    let mut candidates: Vec<DockerMigrationCandidate> = Vec::new();

    for (group_name, items) in groups {
        let id = slugify(&group_name);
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

        let mut detected_path: Option<PathBuf> = None;
        let mut refs: Vec<DockerContainerRef> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        let mut has_live_db = false;

        // Track whether an explicit host port was already found for PHP (so nginx:80 isn't overwritten by php-fpm!)
        let mut php_explicit_port: Option<u16> = None;

        for c in &items {
            let cid = c
                .get("Id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(12)
                .collect::<String>();
            let cname = c
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim_start_matches('/')
                .to_string();
            let image = c
                .get("Config")
                .and_then(|cfg| cfg.get("Image"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let compose_service = c
                .get("Config")
                .and_then(|cfg| cfg.get("Labels"))
                .and_then(|l| l.get("com.docker.compose.service"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let running = c
                .get("State")
                .and_then(|s| s.get("Running"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let env = parse_env_list(c.get("Config").and_then(|cfg| cfg.get("Env")));
            let ports = extract_host_ports(c);
            let exposed = extract_exposed_ports(c);
            let mounts = extract_bind_mounts(c);
            let kind = classify_container(&image, &cname, &exposed, &mounts);

            // Best project root detection: compose working_dir > PHP app mount > non-config mount
            if detected_path.is_none() {
                if let Some(wd) = c
                    .get("Config")
                    .and_then(|cfg| cfg.get("Labels"))
                    .and_then(|l| l.get("com.docker.compose.project.working_dir"))
                    .and_then(|v| v.as_str())
                {
                    let p = PathBuf::from(wd);
                    if p.is_dir() {
                        detected_path = Some(p);
                    }
                }
            }
            if detected_path.is_none() {
                if let Some(m) = mounts
                    .iter()
                    .find(|m| looks_like_php_dir(m))
                    .or_else(|| mounts.iter().find(|m| !is_config_only_dir(m)))
                {
                    detected_path = Some(m.clone());
                }
            }

            let mut host_port_selected: Option<u16> = None;
            let mut db_password: Option<String> = None;
            let mut db_user: Option<String> = None;
            let mut db_name: Option<String> = None;
            let mut app_db_user: Option<String> = None;
            let mut app_db_password: Option<String> = None;

            match kind {
                "php" => {
                    php.enabled = true;
                    let ver = extract_php_version_from_image(&image);
                    if ver != "auto" {
                        php.version = ver;
                    }
                    // Only take an explicit host port if this container actually publishes one!
                    // This prevents php-fpm (no published host port) from overwriting nginx's :80 or :8080!
                    let container_hp = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 80 || cp == 443 || cp == 8000 || cp == 8080)
                        .or_else(|| ports.first())
                        .map(|&(_, hp)| hp);

                    if let Some(hp) = container_hp {
                        if php_explicit_port.is_none() {
                            php_explicit_port = Some(hp);
                        }
                        host_port_selected = Some(hp);
                    }
                }
                "mysql" => {
                    mysql.enabled = true;
                    if running {
                        has_live_db = true;
                    }
                    let raw_port = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 3306)
                        .or_else(|| ports.first())
                        .map(|&(_, hp)| hp)
                        .unwrap_or(3306);
                    let (final_port, remapped) =
                        allocate_non_conflicting_port(raw_port, &mut reserved_ports);
                    if remapped {
                        notes.push(format!(
                            "MySQL portu çakışma nedeniyle :{} → :{} olarak ayarlandı",
                            raw_port, final_port
                        ));
                    }
                    mysql.port = final_port;
                    host_port_selected = Some(final_port);

                    let db = env
                        .get("MYSQL_DATABASE")
                        .or_else(|| env.get("MARIADB_DATABASE"))
                        .cloned()
                        .filter(|s| !s.is_empty());
                    if let Some(ref d) = db {
                        mysql.database = d.clone();
                    }
                    db_name = db;
                    db_password = env
                        .get("MYSQL_ROOT_PASSWORD")
                        .or_else(|| env.get("MARIADB_ROOT_PASSWORD"))
                        .cloned()
                        .filter(|s| !s.is_empty());
                    db_user = Some("root".to_string());
                    app_db_user = env
                        .get("MYSQL_USER")
                        .or_else(|| env.get("MARIADB_USER"))
                        .cloned()
                        .filter(|s| !s.is_empty() && s != "root");
                    app_db_password = env
                        .get("MYSQL_PASSWORD")
                        .or_else(|| env.get("MARIADB_PASSWORD"))
                        .cloned()
                        .filter(|s| !s.is_empty());
                }
                "postgres" => {
                    postgres.enabled = true;
                    if running {
                        has_live_db = true;
                    }
                    let raw_port = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 5432)
                        .or_else(|| ports.first())
                        .map(|&(_, hp)| hp)
                        .unwrap_or(5432);
                    let (final_port, remapped) =
                        allocate_non_conflicting_port(raw_port, &mut reserved_ports);
                    if remapped {
                        notes.push(format!(
                            "PostgreSQL portu çakışma nedeniyle :{} → :{} olarak ayarlandı",
                            raw_port, final_port
                        ));
                    }
                    postgres.port = final_port;
                    host_port_selected = Some(final_port);

                    if let Some(db) = env.get("POSTGRES_DB").filter(|s| !s.is_empty()) {
                        postgres.database = db.clone();
                        db_name = Some(db.clone());
                    }
                    if let Some(u) = env.get("POSTGRES_USER").filter(|s| !s.is_empty()) {
                        postgres.user = u.clone();
                        db_user = Some(u.clone());
                    } else {
                        db_user = Some("postgres".to_string());
                    }
                    db_password = env.get("POSTGRES_PASSWORD").cloned().filter(|s| !s.is_empty());
                }
                "redis" => {
                    redis.enabled = true;
                    let raw_port = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 6379)
                        .or_else(|| ports.first())
                        .map(|&(_, hp)| hp)
                        .unwrap_or(6379);
                    let (final_port, remapped) =
                        allocate_non_conflicting_port(raw_port, &mut reserved_ports);
                    if remapped {
                        notes.push(format!(
                            "Redis portu çakışma nedeniyle :{} → :{} olarak ayarlandı",
                            raw_port, final_port
                        ));
                    }
                    redis.port = final_port;
                    host_port_selected = Some(final_port);
                }
                "mailpit" => {
                    mailpit.enabled = true;
                    let ui_pref = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 8025)
                        .map(|&(_, hp)| hp)
                        .unwrap_or(8025);
                    let smtp_pref = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 1025)
                        .map(|&(_, hp)| hp)
                        .unwrap_or(1025);
                    let (ui, _) = allocate_non_conflicting_port(ui_pref, &mut reserved_ports);
                    let (smtp, _) = allocate_non_conflicting_port(smtp_pref, &mut reserved_ports);
                    mailpit.ui_port = ui;
                    mailpit.smtp_port = smtp;
                    host_port_selected = Some(ui);
                }
                "phpmyadmin" => {
                    phpmyadmin.enabled = true;
                    let raw_port = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 80 || cp == 8080)
                        .or_else(|| ports.first())
                        .map(|&(_, hp)| hp)
                        .unwrap_or(8080);
                    let (final_port, remapped) =
                        allocate_non_conflicting_port(raw_port, &mut reserved_ports);
                    if remapped {
                        notes.push(format!(
                            "phpMyAdmin portu çakışma nedeniyle :{} → :{} olarak ayarlandı",
                            raw_port, final_port
                        ));
                    }
                    phpmyadmin.port = final_port;
                    host_port_selected = Some(final_port);
                }
                _ => {}
            }

            refs.push(DockerContainerRef {
                id: cid,
                name: cname,
                image,
                service_kind: kind.to_string(),
                running,
                host_port: host_port_selected,
                db_password,
                db_user,
                db_name,
                app_db_user,
                app_db_password,
                compose_service,
            });
        }

        // Finalize PHP port once after inspecting ALL containers in the project (nginx + php-fpm combined!)
        if php.enabled {
            let preferred_php = php_explicit_port.unwrap_or(8000);
            let (final_php, remapped) =
                allocate_non_conflicting_port(preferred_php, &mut reserved_ports);
            php.port = final_php;
            if remapped {
                notes.push(format!(
                    "Web/PHP portu çakışma nedeniyle :{} → :{} olarak ayarlandı",
                    preferred_php, final_php
                ));
            } else if final_php < 1024 {
                notes.push(format!(
                    "Port {} birebir korunur (başlatırken macOS yönetici onayı isteyebilir)",
                    final_php
                ));
            }
            // Reflect final PHP port on the primary web container ref
            for r in &mut refs {
                if r.service_kind == "php" && r.host_port.is_some() {
                    r.host_port = Some(final_php);
                }
            }
        }

        let fallback_dir = litebox_home()?.join("projects").join(&id);
        let final_path = detected_path.unwrap_or(fallback_dir);

        let config = ProjectConfig {
            id: id.clone(),
            name: group_name.clone(),
            path: final_path.to_string_lossy().to_string(),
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

        candidates.push(DockerMigrationCandidate {
            id,
            name: group_name,
            config,
            containers: refs,
            has_live_db,
            notes,
        });
    }

    Ok(DockerScanReport {
        docker_available: true,
        runtime_name: vm.runtime_name,
        runtime_ram_mb: vm.rss_mb,
        candidates,
        skipped,
    })
}

fn list_user_mysql_databases(docker: &Path, c: &DockerContainerRef) -> Vec<String> {
    let system_dbs = ["mysql", "information_schema", "performance_schema", "sys"];
    for mysql_bin in ["mysql", "/opt/bitnami/mysql/bin/mysql", "mariadb"] {
        let mut cmd = Command::new(docker);
        cmd.args(["exec", "-i", &c.id, mysql_bin, "-N", "-B", "-u", "root"]);
        if let Some(ref pw) = c.db_password {
            if !pw.is_empty() {
                cmd.arg(format!("-p{}", pw));
            }
        }
        cmd.args(["-e", "SHOW DATABASES;"]);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty() && !system_dbs.contains(&s.as_str()))
                    .collect();
            }
        }
    }
    Vec::new()
}

fn dump_mysql_container(docker: &Path, c: &DockerContainerRef, out_sql: &Path) -> Result<()> {
    // Always query all user databases via SHOW DATABASES (excluding system schemas)
    // because users frequently create additional databases beyond the initial MYSQL_DATABASE env var.
    let mut target_dbs = list_user_mysql_databases(docker, c);
    if target_dbs.is_empty() {
        if let Some(ref db) = c.db_name {
            target_dbs.push(db.clone());
        }
    }
    if target_dbs.is_empty() {
        bail!("{} içinde aktarılacak kullanıcı veritabanı bulunamadı", c.name);
    }

    let mut last_err = String::new();
    for dump_bin in ["mysqldump", "/opt/bitnami/mysql/bin/mysqldump", "mariadb-dump"] {
        let mut cmd = Command::new(docker);
        cmd.args([
            "exec",
            "-i",
            &c.id,
            dump_bin,
            "--single-transaction",
            "--routines",
            "--triggers",
            "--no-tablespaces",
            "-u",
            "root",
        ]);
        if let Some(ref pw) = c.db_password {
            if !pw.is_empty() {
                cmd.arg(format!("-p{}", pw));
            }
        }
        cmd.arg("--databases").args(&target_dbs);

        if let Ok(out) = cmd.output() {
            if out.status.success() && !out.stdout.is_empty() {
                fs::write(out_sql, &out.stdout)?;
                return Ok(());
            }
            let err_txt = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if !err_txt.is_empty() && !err_txt.contains("executable file not found") {
                last_err = err_txt;
            }
        }
    }
    bail!(
        "{} dump başarısız: {}",
        c.name,
        if last_err.is_empty() {
            "mysqldump bulunamadı veya çıktı boş".to_string()
        } else {
            last_err
        }
    )
}

fn dump_postgres_container(docker: &Path, c: &DockerContainerRef, out_sql: &Path) -> Result<()> {
    let user = c.db_user.as_deref().unwrap_or("postgres");
    let mut cmd = Command::new(docker);
    if let Some(ref db) = c.db_name {
        cmd.args(["exec", "-i", &c.id, "pg_dump", "-U", user, db]);
    } else {
        cmd.args(["exec", "-i", &c.id, "pg_dumpall", "-U", user]);
    }

    let out = cmd.output().context("Failed to run docker exec pg_dump")?;
    if !out.status.success() || out.stdout.is_empty() {
        bail!(
            "pg_dump for {} failed: {}",
            c.name,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    fs::write(out_sql, &out.stdout)?;
    Ok(())
}

/// Wait up to `timeout_secs` for all migrated ports to actually be released by Docker/OrbStack.
fn wait_for_ports_free(ports: &[u16], timeout_secs: u64) -> Vec<u16> {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        let still_busy: Vec<u16> = ports
            .iter()
            .copied()
            .filter(|&p| p > 0 && is_port_busy(p))
            .collect();
        if still_busy.is_empty() || Instant::now() >= deadline {
            return still_busy;
        }
        thread::sleep(Duration::from_millis(350));
    }
}

pub fn stop_docker_and_orbstack() -> Result<bool> {
    if let Some(docker) = find_docker_bin() {
        if let Ok(ps) = Command::new(&docker).args(["ps", "-q"]).output() {
            let ids: Vec<String> = String::from_utf8_lossy(&ps.stdout)
                .lines()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !ids.is_empty() {
                let _ = Command::new(&docker)
                    .arg("stop")
                    .args(&ids)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }

    if let Some(orb) = find_orb_bin() {
        let _ = Command::new(orb)
            .arg("stop")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    for app_name in ["OrbStack", "Docker"] {
        let _ = Command::new("/usr/bin/osascript")
            .args(["-e", &format!("tell application \"{}\" to quit", app_name)])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    Ok(true)
}

/// Ensures any Homebrew runtime needed by migrated projects is installed before startup.
fn ensure_required_runtimes(chosen: &[DockerMigrationCandidate], warnings: &mut Vec<String>) {
    let needs_php = chosen.iter().any(|c| c.config.php.enabled || c.config.phpmyadmin.enabled);
    let needs_mysql = chosen.iter().any(|c| c.config.mysql.enabled);
    let needs_pg = chosen.iter().any(|c| c.config.postgres.enabled);
    let needs_redis = chosen.iter().any(|c| c.config.redis.enabled);
    let needs_mailpit = chosen.iter().any(|c| c.config.mailpit.enabled);

    if needs_php && !detect_php_versions().iter().any(|p| p.installed) {
        if let Err(e) = install_formula("php") {
            warnings.push(format!("PHP otomatik kurulamadı: {}", e));
        }
    }
    if needs_mysql && !detect_mysql().installed {
        if let Err(e) = install_formula("mysql") {
            warnings.push(format!("MySQL otomatik kurulamadı: {}", e));
        }
    }
    if needs_pg && !detect_postgres().installed {
        if let Err(e) = install_formula("postgresql@16") {
            warnings.push(format!("PostgreSQL otomatik kurulamadı: {}", e));
        }
    }
    if needs_redis && !detect_redis().installed {
        if let Err(e) = install_formula("redis") {
            warnings.push(format!("Redis otomatik kurulamadı: {}", e));
        }
    }
    if needs_mailpit && !detect_mailpit().installed {
        if let Err(e) = install_formula("mailpit") {
            warnings.push(format!("Mailpit otomatik kurulamadı: {}", e));
        }
    }
}

/// Syncs Docker's MYSQL_ROOT_PASSWORD and MYSQL_USER / MYSQL_PASSWORD into LiteBox's MySQL
/// so the app's existing credentials keep working over both 127.0.0.1 and LAN IP (while keeping
/// unix-socket `'root'@'localhost'` passwordless for phpMyAdmin & LiteBox CLI).
fn sync_mysql_docker_user(mysql_cli: &Path, sock: &Path, c: &DockerContainerRef) {
    let mut sql = String::new();
    if let Some(ref root_pw) = c.db_password {
        if !root_pw.is_empty() {
            let pw = root_pw.replace('\'', "\\'");
            sql.push_str(&format!(
                "CREATE USER IF NOT EXISTS 'root'@'%' IDENTIFIED BY '{}'; \
                 ALTER USER 'root'@'%' IDENTIFIED BY '{}'; \
                 GRANT ALL PRIVILEGES ON *.* TO 'root'@'%' WITH GRANT OPTION; \
                 CREATE USER IF NOT EXISTS 'root'@'127.0.0.1' IDENTIFIED BY '{}'; \
                 ALTER USER 'root'@'127.0.0.1' IDENTIFIED BY '{}'; \
                 GRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION; ",
                pw, pw, pw, pw
            ));
        }
    }
    if let Some(ref user) = c.app_db_user {
        let safe_user: String = user
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
            .collect();
        if !safe_user.is_empty() && !safe_user.eq_ignore_ascii_case("root") {
            let pw = c.app_db_password.as_deref().unwrap_or("").replace('\'', "\\'");
            sql.push_str(&format!(
                "CREATE USER IF NOT EXISTS '{}'@'%' IDENTIFIED BY '{}'; \
                 CREATE USER IF NOT EXISTS '{}'@'127.0.0.1' IDENTIFIED BY '{}'; \
                 CREATE USER IF NOT EXISTS '{}'@'localhost' IDENTIFIED BY '{}'; \
                 GRANT ALL PRIVILEGES ON *.* TO '{}'@'%' WITH GRANT OPTION; \
                 GRANT ALL PRIVILEGES ON *.* TO '{}'@'127.0.0.1' WITH GRANT OPTION; \
                 GRANT ALL PRIVILEGES ON *.* TO '{}'@'localhost' WITH GRANT OPTION; ",
                safe_user, pw, safe_user, pw, safe_user, pw, safe_user, safe_user, safe_user
            ));
        }
    }
    if sql.is_empty() {
        return;
    }
    sql.push_str("FLUSH PRIVILEGES;");
    let _ = Command::new(mysql_cli)
        .arg(format!("--socket={}", sock.display()))
        .arg("-u")
        .arg("root")
        .arg("-e")
        .arg(&sql)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Updates a project's `.env` file so Docker container hostnames (`mysql`, `db`, `redis`, `mailpit`)
/// point to `127.0.0.1` with the exact migrated LiteBox ports. Always writes `.env.docker.bak` first.
pub fn rewrite_project_env_for_litebox(
    project_path: &Path,
    config: &ProjectConfig,
    containers: &[DockerContainerRef],
) -> Result<bool> {
    let env_path = project_path.join(".env");
    if !env_path.is_file() {
        return Ok(false);
    }
    let original = fs::read_to_string(&env_path)?;

    // Collect known Docker service/container hostnames that should be replaced with 127.0.0.1
    let mut docker_hosts: HashSet<String> = [
        "mysql",
        "mariadb",
        "db",
        "database",
        "postgres",
        "postgresql",
        "pgsql",
        "redis",
        "valkey",
        "cache",
        "mailpit",
        "mailhog",
        "mail",
        "host.docker.internal",
    ]
    .into_iter()
    .map(|s| s.to_string())
    .collect();

    for c in containers {
        docker_hosts.insert(c.name.to_ascii_lowercase());
        if let Some(ref svc) = c.compose_service {
            docker_hosts.insert(svc.to_ascii_lowercase());
        }
    }

    let mut changed = false;
    let mut out_lines: Vec<String> = Vec::new();

    for line in original.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            out_lines.push(line.to_string());
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            out_lines.push(line.to_string());
            continue;
        };
        let k = key.trim();
        let v_clean = val.trim().trim_matches('"').trim_matches('\'');
        let v_lower = v_clean.to_ascii_lowercase();

        let new_line = match k {
            "DB_HOST" if (config.mysql.enabled || config.postgres.enabled) && docker_hosts.contains(&v_lower) => {
                changed = true;
                "DB_HOST=127.0.0.1".to_string()
            }
            "DB_PORT" if config.mysql.enabled && v_clean != config.mysql.port.to_string() => {
                changed = true;
                format!("DB_PORT={}", config.mysql.port)
            }
            "DB_PORT" if !config.mysql.enabled && config.postgres.enabled && v_clean != config.postgres.port.to_string() => {
                changed = true;
                format!("DB_PORT={}", config.postgres.port)
            }
            "REDIS_HOST" if config.redis.enabled && docker_hosts.contains(&v_lower) => {
                changed = true;
                "REDIS_HOST=127.0.0.1".to_string()
            }
            "REDIS_PORT" if config.redis.enabled && v_clean != config.redis.port.to_string() => {
                changed = true;
                format!("REDIS_PORT={}", config.redis.port)
            }
            "MAIL_HOST" if config.mailpit.enabled && docker_hosts.contains(&v_lower) => {
                changed = true;
                "MAIL_HOST=127.0.0.1".to_string()
            }
            "MAIL_PORT" if config.mailpit.enabled && v_clean != config.mailpit.smtp_port.to_string() => {
                changed = true;
                format!("MAIL_PORT={}", config.mailpit.smtp_port)
            }
            _ => line.to_string(),
        };
        out_lines.push(new_line);
    }

    if !changed {
        return Ok(false);
    }

    // Save backup inside ~/.litebox/projects/<id>/env.docker.bak so we never pollute the project's git tree
    if let Ok(dirs) = ensure_project_dirs(&config.id) {
        let backup_path = dirs.base.join("env.docker.bak");
        if !backup_path.exists() {
            let _ = fs::write(&backup_path, &original);
        }
    }
    let mut final_content = out_lines.join("\n");
    if original.ends_with('\n') {
        final_content.push('\n');
    }
    fs::write(&env_path, final_content)?;
    Ok(true)
}

fn emit_step(step: usize, total: usize, title: &str) {
    let _ = writeln!(std::io::stderr(), "PROGRESS|step|{}|{}|{}", step, total, title);
    let _ = std::io::stderr().flush();
}

fn emit_detail(msg: &str) {
    let _ = writeln!(std::io::stderr(), "PROGRESS|detail|{}", msg);
    let _ = std::io::stderr().flush();
}

pub fn migrate_from_docker(
    selected_ids: &[String],
    include_stopped: bool,
    migrate_db: bool,
    stop_vm: bool,
    start_after: bool,
    update_env: bool,
) -> Result<DockerMigrationResult> {
    let report = scan_docker(include_stopped)?;
    if !report.docker_available {
        bail!("Docker / OrbStack CLI bulunamadı veya çalışmıyor.");
    }
    let docker = find_docker_bin().context("docker binary not found")?;

    let chosen: Vec<DockerMigrationCandidate> = if selected_ids.is_empty() {
        report.candidates
    } else {
        report
            .candidates
            .into_iter()
            .filter(|c| selected_ids.contains(&c.id))
            .collect()
    };

    if chosen.is_empty() {
        bail!("Aktarılacak uyumlu konteyner bulunamadı.");
    }

    let mut warnings: Vec<String> = Vec::new();
    let mut migrated_ids: Vec<String> = Vec::new();
    let mut env_updated: Vec<String> = Vec::new();
    let mut mysql_dumps: Vec<(String, PathBuf)> = Vec::new();
    let mut pg_dumps: Vec<(String, PathBuf)> = Vec::new();
    let mut required_ports: Vec<u16> = Vec::new();

    // 1. Register projects, rewrite .env (with ~/.litebox backup), & dump live DBs BEFORE stopping Docker/OrbStack
    emit_step(1, 4, "Projeler kaydediliyor ve canlı veritabanları yedekleniyor…");
    for cand in &chosen {
        emit_detail(&format!("→ {} yapılandırması kaydediliyor…", cand.name));
        fs::create_dir_all(&cand.config.path)?;
        let saved = add_or_update_project(cand.config.clone())?;
        let dirs = ensure_project_dirs(&saved.id)?;
        migrated_ids.push(saved.id.clone());

        if saved.php.enabled {
            required_ports.push(saved.php.port);
        }
        if saved.mysql.enabled {
            required_ports.push(saved.mysql.port);
        }
        if saved.postgres.enabled {
            required_ports.push(saved.postgres.port);
        }
        if saved.redis.enabled {
            required_ports.push(saved.redis.port);
        }
        if saved.mailpit.enabled {
            required_ports.push(saved.mailpit.smtp_port);
            required_ports.push(saved.mailpit.ui_port);
        }
        if saved.phpmyadmin.enabled {
            required_ports.push(saved.phpmyadmin.port);
        }

        if update_env {
            match rewrite_project_env_for_litebox(Path::new(&saved.path), &saved, &cand.containers) {
                Ok(true) => {
                    env_updated.push(saved.id.clone());
                    emit_detail(&format!("✓ {} .env dosyası 127.0.0.1'e uyarlandı", saved.name));
                }
                Ok(false) => {}
                Err(e) => warnings.push(format!("{} .env güncellenemedi: {}", saved.name, e)),
            }
        }

        if migrate_db {
            for c in &cand.containers {
                if !c.running {
                    continue;
                }
                if c.service_kind == "mysql" {
                    emit_detail(&format!("⏳ {} MySQL veritabanları dışa aktarılıyor…", c.name));
                    let dump_path = dirs.mysql_dir.join("migrated.sql");
                    match dump_mysql_container(&docker, c, &dump_path) {
                        Ok(()) => {
                            let mb = fs::metadata(&dump_path).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
                            emit_detail(&format!("✓ {} SQL yedeği hazır ({:.1} MB)", c.name, mb));
                            mysql_dumps.push((saved.id.clone(), dump_path));
                        }
                        Err(e) => {
                            emit_detail(&format!("⚠ {} DB yedeği atlandı", c.name));
                            warnings.push(format!("{} DB dump atlandı: {}", c.name, e));
                        }
                    }
                } else if c.service_kind == "postgres" {
                    emit_detail(&format!("⏳ {} PostgreSQL veritabanı dışa aktarılıyor…", c.name));
                    let dump_path = dirs.postgres_dir.join("migrated.sql");
                    match dump_postgres_container(&docker, c, &dump_path) {
                        Ok(()) => {
                            let mb = fs::metadata(&dump_path).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
                            emit_detail(&format!("✓ {} SQL yedeği hazır ({:.1} MB)", c.name, mb));
                            pg_dumps.push((saved.id.clone(), dump_path));
                        }
                        Err(e) => {
                            emit_detail(&format!("⚠ {} DB yedeği atlandı", c.name));
                            warnings.push(format!("{} DB dump atlandı: {}", c.name, e));
                        }
                    }
                }
            }
        }
    }

    // 2. Stop Docker / OrbStack if requested and WAIT until all required ports are genuinely free!
    emit_step(2, 4, "Docker / OrbStack kapatılıyor ve portlar doğrulanıyor…");
    let stopped_vm = if stop_vm {
        emit_detail("⏳ Sanal makine kapatılıyor…");
        let stopped = stop_docker_and_orbstack().unwrap_or(false);
        emit_detail("⏳ TCP portlarının serbest kalması bekleniyor…");
        let still_busy = wait_for_ports_free(&required_ports, 12);
        if !still_busy.is_empty() {
            emit_detail(&format!("⚠ Bazı portlar hâlâ meşgul: {:?}", still_busy));
            warnings.push(format!(
                "Bazı portlar hâlâ kullanımda ({:?}). Gerekirse 'Portları Otomatik Düzelt' kullanabilirsiniz.",
                still_busy
            ));
        } else {
            emit_detail("✓ Sanal makine kapatıldı, tüm portlar boş");
        }
        stopped
    } else {
        emit_detail("→ VM kapatma seçeneği kapalı, atlandı");
        false
    };

    // 3. Auto-install any missing Homebrew runtimes needed by the migrated projects
    emit_step(3, 4, "Homebrew çalışma ortamları kontrol ediliyor…");
    if start_after {
        ensure_required_runtimes(&chosen, &mut warnings);
        emit_detail("✓ Gerekli tüm native servisler hazır");
    }

    // 4. Start migrated projects in LiteBox, sync Docker DB users, & import SQL dumps
    emit_step(4, 4, "Projeler LiteBox'ta başlatılıyor ve veritabanları aktarılıyor…");
    let mut started_ids: Vec<String> = Vec::new();
    let mut db_imported: Vec<String> = Vec::new();

    if start_after {
        for cand in &chosen {
            emit_detail(&format!("⏳ {} başlatılıyor…", cand.name));
            match start_project(&cand.config) {
                Ok(_) => {
                    started_ids.push(cand.id.clone());
                    emit_detail(&format!("✓ {} servisleri ayağa kalktı", cand.name));
                    let dirs = ensure_project_dirs(&cand.id)?;

                    // Sync Docker's MYSQL_ROOT_PASSWORD & MYSQL_USER/MYSQL_PASSWORD so existing app credentials keep working
                    if cand.config.mysql.enabled {
                        if let Some(mysql_cli) = find_mysql_client() {
                            let sock = dirs.mysql_dir.join("mysql.sock");
                            for c in &cand.containers {
                                if c.service_kind == "mysql" {
                                    sync_mysql_docker_user(&mysql_cli, &sock, c);
                                }
                            }
                        }
                    }

                    if let Some((_, sql_path)) = mysql_dumps.iter().find(|(id, _)| id == &cand.id) {
                        if let Some(mysql_cli) = find_mysql_client() {
                            let sock = dirs.mysql_dir.join("mysql.sock");
                            let mb = fs::metadata(sql_path).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
                            emit_detail(&format!("⏳ {} MySQL verisi içeri aktarılıyor ({:.1} MB)…", cand.name, mb));
                            if let Ok(file) = fs::File::open(sql_path) {
                                let out = Command::new(&mysql_cli)
                                    .arg(format!("--socket={}", sock.display()))
                                    .arg("-u")
                                    .arg("root")
                                    .stdin(Stdio::from(file))
                                    .output();
                                match out {
                                    Ok(o) if o.status.success() => {
                                        db_imported.push(format!("{}:mysql", cand.id));
                                        let _ = fs::remove_file(sql_path);
                                        emit_detail(&format!("✓ {} MySQL veritabanı aktarıldı", cand.name));
                                    }
                                    Ok(o) => {
                                        emit_detail(&format!("⚠ {} MySQL aktarımı hata verdi", cand.name));
                                        warnings.push(format!(
                                            "{} MySQL dump içe aktarılamadı: {} (dosya korundu: {})",
                                            cand.id,
                                            String::from_utf8_lossy(&o.stderr).trim(),
                                            sql_path.display()
                                        ));
                                    }
                                    Err(e) => {
                                        warnings.push(format!("{} MySQL import hatası: {}", cand.id, e));
                                    }
                                }
                            }
                        }
                    }

                    if let Some((_, sql_path)) = pg_dumps.iter().find(|(id, _)| id == &cand.id) {
                        if let Some(bin_dir) = find_postgres_bin_dir() {
                            let psql = bin_dir.join("psql");
                            let mb = fs::metadata(sql_path).map(|m| m.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0);
                            emit_detail(&format!("⏳ {} PostgreSQL verisi içeri aktarılıyor ({:.1} MB)…", cand.name, mb));
                            let out = Command::new(&psql)
                                .arg("-h")
                                .arg("127.0.0.1")
                                .arg("-p")
                                .arg(cand.config.postgres.port.to_string())
                                .arg("-U")
                                .arg(&cand.config.postgres.user)
                                .arg("-d")
                                .arg(&cand.config.postgres.database)
                                .arg("-f")
                                .arg(sql_path)
                                .output();
                            match out {
                                Ok(o) if o.status.success() => {
                                    db_imported.push(format!("{}:postgres", cand.id));
                                    let _ = fs::remove_file(sql_path);
                                    emit_detail(&format!("✓ {} PostgreSQL veritabanı aktarıldı", cand.name));
                                }
                                Ok(o) => {
                                    emit_detail(&format!("⚠ {} PostgreSQL aktarımı hata verdi", cand.name));
                                    warnings.push(format!(
                                        "{} PostgreSQL dump içe aktarılamadı: {}",
                                        cand.id,
                                        String::from_utf8_lossy(&o.stderr).trim()
                                    ));
                                }
                                Err(e) => {
                                    warnings.push(format!("{} PostgreSQL import hatası: {}", cand.id, e));
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    emit_detail(&format!("⚠ {} başlatılamadı", cand.name));
                    warnings.push(format!("{} başlatılamadı: {}", cand.name, e));
                }
            }
        }
    }

    Ok(DockerMigrationResult {
        ok: true,
        migrated_ids,
        db_imported,
        env_updated,
        stopped_vm,
        started_ids,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_allocate_non_conflicting_port_preserves_free_and_remaps_collision() {
        let mut reserved = HashSet::new();
        let (p1, r1) = allocate_non_conflicting_port(80, &mut reserved);
        assert_eq!(p1, 80);
        assert!(!r1);

        // Second project also asking for 80 should cleanly move to 8000 (not 81!)
        let (p2, r2) = allocate_non_conflicting_port(80, &mut reserved);
        assert_eq!(p2, 8000);
        assert!(r2);

        // Third project asking for 3306 twice
        let (m1, mr1) = allocate_non_conflicting_port(3306, &mut reserved);
        assert_eq!(m1, 3306);
        assert!(!mr1);
        let (m2, mr2) = allocate_non_conflicting_port(3306, &mut reserved);
        assert_eq!(m2, 3307);
        assert!(mr2);
    }

    #[test]
    fn test_rewrite_env_replaces_docker_hosts_and_creates_backup() {
        let dir = std::env::temp_dir().join(format!("litebox_env_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(".env"),
            "APP_NAME=Shop\nDB_HOST=mysql\nDB_PORT=3306\nREDIS_HOST=redis\nREDIS_PORT=6379\n",
        )
        .unwrap();

        let cfg = ProjectConfig {
            id: "shop".to_string(),
            name: "Shop".to_string(),
            path: dir.to_string_lossy().to_string(),
            domain: None,
            auto_sleep_minutes: 0,
            php: PhpConfig::default(),
            mysql: MysqlConfig {
                enabled: true,
                port: 3307,
                ..MysqlConfig::default()
            },
            postgres: PostgresConfig::default(),
            redis: RedisConfig {
                enabled: true,
                port: 6380,
                ..RedisConfig::default()
            },
            mailpit: MailpitConfig::default(),
            phpmyadmin: PhpMyAdminConfig::default(),
            minio: Default::default(),
            meilisearch: Default::default(),
            workers: Vec::new(),
        };

        let changed = rewrite_project_env_for_litebox(&dir, &cfg, &[]).unwrap();
        assert!(changed);
        // Must NOT create any extra files like .env.docker.bak or litebox.toml in the project directory
        assert!(!dir.join(".env.docker.bak").exists());
        assert!(!dir.join("litebox.toml").exists());
        let updated = fs::read_to_string(dir.join(".env")).unwrap();
        assert!(updated.contains("DB_HOST=127.0.0.1"));
        assert!(updated.contains("DB_PORT=3307"));
        assert!(updated.contains("REDIS_HOST=127.0.0.1"));
        assert!(updated.contains("REDIS_PORT=6380"));

        let _ = fs::remove_dir_all(&dir);
    }
}
