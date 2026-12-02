use crate::config::{
    add_or_update_project, ensure_project_dirs, find_free_port, litebox_home, slugify,
    MailpitConfig, MysqlConfig, PhpConfig, PhpMyAdminConfig, PostgresConfig, ProjectConfig,
    RedisConfig,
};
use crate::detect::{detect_redis, find_mysql_client, find_postgres_bin_dir, install_formula};
use crate::metrics::detect_host_vm_usage;
use crate::services::start_project;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerContainerRef {
    pub id: String,
    pub name: String,
    pub image: String,
    pub service_kind: String, // "php", "mysql", "postgres", "redis", "mailpit"
    pub running: bool,
    pub host_port: Option<u16>,
    pub db_password: Option<String>,
    pub db_user: Option<String>,
    pub db_name: Option<String>,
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
    // Returns Vec<(container_port, host_port)>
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

fn looks_like_php_dir(dir: &Path) -> bool {
    dir.join("composer.json").exists()
        || dir.join("artisan").exists()
        || dir.join("index.php").exists()
        || dir.join("public/index.php").exists()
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

    // Group containers by compose project name (if present), otherwise by container name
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
                reason: "LiteBox servisi değil (örn. phpMyAdmin / özel araç)".to_string(),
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

        let group_key = compose_proj.unwrap_or_else(|| name.clone());
        groups.entry(group_key).or_default().push(c);
    }

    let mut reserved_ports: HashSet<u16> = HashSet::new();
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
                if let Some(m) = mounts.iter().find(|m| looks_like_php_dir(m)).or_else(|| mounts.first()) {
                    detected_path = Some(m.clone());
                }
            }

            let mut host_port_selected: Option<u16> = None;
            let mut db_password: Option<String> = None;
            let mut db_user: Option<String> = None;
            let mut db_name: Option<String> = None;

            match kind {
                "php" => {
                    php.enabled = true;
                    let ver = extract_php_version_from_image(&image);
                    if ver != "auto" {
                        php.version = ver;
                    }
                    let raw_port = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 80 || cp == 8000 || cp == 8080)
                        .or_else(|| ports.first())
                        .map(|&(_, hp)| hp)
                        .unwrap_or(8000);
                    if raw_port < 1024 {
                        notes.push(format!(
                            "Port {} korunur (başlatırken macOS yetki onayı isteyebilir)",
                            raw_port
                        ));
                    }
                    reserved_ports.insert(raw_port);
                    php.port = raw_port;
                    host_port_selected = Some(raw_port);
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
                    let final_port = if reserved_ports.contains(&raw_port) {
                        find_free_port(raw_port + 1, &reserved_ports)
                    } else {
                        raw_port
                    };
                    reserved_ports.insert(final_port);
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
                        .or_else(|| env.get("MYSQL_PASSWORD"))
                        .cloned()
                        .filter(|s| !s.is_empty());
                    db_user = Some("root".to_string());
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
                    let final_port = if reserved_ports.contains(&raw_port) {
                        find_free_port(raw_port + 1, &reserved_ports)
                    } else {
                        raw_port
                    };
                    reserved_ports.insert(final_port);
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
                }
                "redis" => {
                    redis.enabled = true;
                    let raw_port = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 6379)
                        .or_else(|| ports.first())
                        .map(|&(_, hp)| hp)
                        .unwrap_or(6379);
                    let final_port = if reserved_ports.contains(&raw_port) {
                        find_free_port(raw_port + 1, &reserved_ports)
                    } else {
                        raw_port
                    };
                    reserved_ports.insert(final_port);
                    redis.port = final_port;
                    host_port_selected = Some(final_port);
                }
                "mailpit" => {
                    mailpit.enabled = true;
                    let ui = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 8025)
                        .map(|&(_, hp)| hp)
                        .unwrap_or(8025);
                    let smtp = ports
                        .iter()
                        .find(|&&(cp, _)| cp == 1025)
                        .map(|&(_, hp)| hp)
                        .unwrap_or(1025);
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
                    reserved_ports.insert(raw_port);
                    phpmyadmin.port = raw_port;
                    host_port_selected = Some(raw_port);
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
            });
        }

        let fallback_dir = litebox_home()?.join("projects").join(&id);
        let final_path = detected_path.unwrap_or(fallback_dir);

        let config = ProjectConfig {
            id: id.clone(),
            name: group_name.clone(),
            path: final_path.to_string_lossy().to_string(),
            auto_sleep_minutes: 0,
            php,
            mysql,
            postgres,
            redis,
            mailpit,
            phpmyadmin,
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

fn dump_mysql_container(docker: &Path, c: &DockerContainerRef, out_sql: &Path) -> Result<()> {
    let mut cmd = Command::new(docker);
    cmd.args(["exec", "-i", &c.id, "mysqldump", "--single-transaction", "--routines", "--triggers", "-u", "root"]);
    if let Some(ref pw) = c.db_password {
        if !pw.is_empty() {
            cmd.arg(format!("-p{}", pw));
        }
    }
    if let Some(ref db) = c.db_name {
        cmd.args(["--databases", db]);
    } else {
        cmd.arg("--all-databases");
    }

    let out = cmd.output().context("Failed to run docker exec mysqldump")?;
    if !out.status.success() || out.stdout.is_empty() {
        bail!(
            "mysqldump for {} failed: {}",
            c.name,
            String::from_utf8_lossy(&out.stderr)
        );
    }
    fs::write(out_sql, &out.stdout)?;
    Ok(())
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
            String::from_utf8_lossy(&out.stderr)
        );
    }
    fs::write(out_sql, &out.stdout)?;
    Ok(())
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

    // Give macOS a moment to release TCP ports from the VM
    thread::sleep(Duration::from_millis(1500));
    Ok(true)
}

pub fn migrate_from_docker(
    selected_ids: &[String],
    include_stopped: bool,
    migrate_db: bool,
    stop_vm: bool,
    start_after: bool,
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
    let mut mysql_dumps: Vec<(String, PathBuf)> = Vec::new();
    let mut pg_dumps: Vec<(String, PathBuf)> = Vec::new();

    // 1. Register projects & dump live databases BEFORE stopping Docker/OrbStack
    for cand in &chosen {
        // Ensure project path exists (especially for DB/Redis-only projects)
        fs::create_dir_all(&cand.config.path)?;
        let saved = add_or_update_project(cand.config.clone())?;
        let dirs = ensure_project_dirs(&saved.id)?;
        migrated_ids.push(saved.id.clone());

        if migrate_db {
            for c in &cand.containers {
                if !c.running {
                    continue;
                }
                if c.service_kind == "mysql" {
                    let dump_path = dirs.mysql_dir.join("migrated.sql");
                    match dump_mysql_container(&docker, c, &dump_path) {
                        Ok(()) => mysql_dumps.push((saved.id.clone(), dump_path)),
                        Err(e) => warnings.push(format!("{} DB dump atlandı: {}", c.name, e)),
                    }
                } else if c.service_kind == "postgres" {
                    let dump_path = dirs.postgres_dir.join("migrated.sql");
                    match dump_postgres_container(&docker, c, &dump_path) {
                        Ok(()) => pg_dumps.push((saved.id.clone(), dump_path)),
                        Err(e) => warnings.push(format!("{} DB dump atlandı: {}", c.name, e)),
                    }
                }
            }
        }
    }

    // 2. Stop Docker / OrbStack if requested (frees RAM & ports!)
    let stopped_vm = if stop_vm {
        stop_docker_and_orbstack().unwrap_or(false)
    } else {
        false
    };

    // 3. Start migrated projects in LiteBox & import SQL dumps
    let mut started_ids: Vec<String> = Vec::new();
    let mut db_imported: Vec<String> = Vec::new();

    // Auto-install Redis via Homebrew if any migrated project needs it and it's missing
    if start_after && chosen.iter().any(|c| c.config.redis.enabled) && !detect_redis().installed {
        if let Err(e) = install_formula("redis") {
            warnings.push(format!("Redis otomatik kurulamadı: {}", e));
        }
    }

    if start_after {
        for cand in &chosen {
            match start_project(&cand.config) {
                Ok(_) => {
                    started_ids.push(cand.id.clone());
                    let dirs = ensure_project_dirs(&cand.id)?;

                    if let Some((_, sql_path)) = mysql_dumps.iter().find(|(id, _)| id == &cand.id) {
                        if let Some(mysql_cli) = find_mysql_client() {
                            let sock = dirs.mysql_dir.join("mysql.sock");
                            if let Ok(file) = fs::File::open(sql_path) {
                                let status = Command::new(&mysql_cli)
                                    .arg(format!("--socket={}", sock.display()))
                                    .arg("-u")
                                    .arg("root")
                                    .stdin(Stdio::from(file))
                                    .stdout(Stdio::null())
                                    .stderr(Stdio::null())
                                    .status();
                                if status.map(|s| s.success()).unwrap_or(false) {
                                    db_imported.push(format!("{}:mysql", cand.id));
                                    let _ = fs::remove_file(sql_path);
                                } else {
                                    warnings.push(format!("{} MySQL dump içe aktarılamadı (dosya korundu: {})", cand.id, sql_path.display()));
                                }
                            }
                        }
                    }

                    if let Some((_, sql_path)) = pg_dumps.iter().find(|(id, _)| id == &cand.id) {
                        if let Some(bin_dir) = find_postgres_bin_dir() {
                            let psql = bin_dir.join("psql");
                            let status = Command::new(&psql)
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
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .status();
                            if status.map(|s| s.success()).unwrap_or(false) {
                                db_imported.push(format!("{}:postgres", cand.id));
                                let _ = fs::remove_file(sql_path);
                            } else {
                                warnings.push(format!("{} PostgreSQL dump içe aktarılamadı", cand.id));
                            }
                        }
                    }
                }
                Err(e) => {
                    warnings.push(format!("{} başlatılamadı: {}", cand.name, e));
                }
            }
        }
    }

    Ok(DockerMigrationResult {
        ok: true,
        migrated_ids,
        db_imported,
        stopped_vm,
        started_ids,
        warnings,
    })
}
