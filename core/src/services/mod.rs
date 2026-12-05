pub mod db_io;
pub mod dns;
pub mod proxy;
pub mod runtime;
pub mod share;
pub mod snapshots;

pub use db_io::{db_dump, db_import};
pub use dns::{
    dns_status, install_dns_helper, is_dns_helper_installed, run_dns_server, uninstall_dns_helper,
};
pub use proxy::{
    install_port80_helper, install_tls_helper, is_port80_helper_installed,
    is_port80_helper_outdated, run_tcp_proxy, run_tls_proxy, sync_hosts_file, sync_proxy_routes,
    tls_status, uninstall_port80_helper, uninstall_tls_helper,
};
pub use runtime::{
    start_mailpit, start_meilisearch, start_minio, start_mysql, start_php, start_phpmyadmin,
    start_postgres, start_redis, start_worker,
};
pub use share::{share_status, start_share, stop_share};
pub use snapshots::{create_snapshot, delete_snapshot, list_snapshots, restore_snapshot};

use crate::config::{
    add_or_update_project, collect_registered_ports, ensure_project_dirs, find_free_port,
    generate_env_snippet, load_registry, project_dirs_readonly, slugify, ProjectConfig,
};
use crate::metrics::{
    dir_size_mb_cached, is_pid_alive, is_port_busy, pid_matches_service_live, port_owner,
    read_pid_file, HostVmUsage, ProcessMetrics, ProcessSnapshot,
};
use anyhow::{bail, Context, Result};
use runtime::worker_slug;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub name: String,
    pub enabled: bool,
    pub port: u16,
    pub memory_limit: String,
    pub endpoint: String,
    pub port_conflict: bool,
    #[serde(default)]
    pub port_conflict_owner: Option<String>,
    pub metrics: ProcessMetrics,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectStatus {
    pub config: ProjectConfig,
    pub data_dir: String,
    pub disk_mb: f64,
    pub total_ram_mb: f64,
    pub running_services: usize,
    pub env_snippet: String,
    #[serde(default)]
    pub framework: Option<String>,
    pub services: Vec<ServiceStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalStatus {
    pub total_ram_mb: f64,
    pub total_disk_mb: f64,
    pub running_projects: usize,
    pub host_vm: HostVmUsage,
    pub projects: Vec<ProjectStatus>,
}

pub(crate) fn pid_file(pids_dir: &Path, service: &str) -> PathBuf {
    pids_dir.join(format!("{}.pid", service))
}

pub(crate) fn log_file(logs_dir: &Path, service: &str) -> PathBuf {
    logs_dir.join(format!("{}.log", service))
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn touch_started_at(pids_dir: &Path) {
    let _ = fs::write(pids_dir.join("started_at"), now_unix_secs().to_string());
}

fn read_started_at(pids_dir: &Path) -> Option<u64> {
    fs::read_to_string(pids_dir.join("started_at"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
}

const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024; // 10 MB rotation threshold
const TAIL_READ_BYTES: u64 = 64 * 1024; // Read at most last 64 KB for log tailing

fn rotate_log_if_needed(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() > MAX_LOG_BYTES {
            let rotated = path.with_extension("log.1");
            let _ = fs::remove_file(&rotated);
            let _ = fs::rename(path, rotated);
        }
    }
}

pub(crate) fn tail_file(path: &Path, max_lines: usize) -> String {
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return String::new();
    }
    let seek_pos = len.saturating_sub(TAIL_READ_BYTES);
    if seek_pos > 0 && file.seek(SeekFrom::Start(seek_pos)).is_err() {
        return String::new();
    }
    let mut buf = Vec::with_capacity((len - seek_pos) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return String::new();
    }
    let content = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = content.lines().collect();
    // If we started mid-file, drop the potentially partial first line
    if seek_pos > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

pub(crate) fn spawn_detached(mut cmd: Command, log_path: &Path) -> Result<u32> {
    rotate_log_if_needed(log_path);
    let out_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .with_context(|| format!("Failed to open log file {}", log_path.display()))?;
    let err_file = out_file.try_clone()?;

    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file))
        .process_group(0);

    let child = cmd.spawn().context("Failed to spawn background service")?;
    Ok(child.id())
}

pub(crate) fn verify_started(pid: u32, log_path: &Path, wait_ms: u64, label: &str) -> Result<()> {
    thread::sleep(Duration::from_millis(wait_ms));
    if !is_pid_alive(pid) {
        let recent = tail_file(log_path, 20);
        bail!(
            "{} exited immediately after starting.\nRecent logs:\n{}",
            label,
            recent
        );
    }
    Ok(())
}


pub fn stop_service(project_id: &str, service: &str) -> Result<bool> {
    let dirs = ensure_project_dirs(project_id)?;
    let file_key = if let Some(wname) = service.strip_prefix("worker:") {
        worker_slug(wname)
    } else {
        service.to_string()
    };
    let pfile = pid_file(&dirs.pids_dir, &file_key);
    let Some(pid) = read_pid_file(&pfile) else {
        return Ok(false);
    };

    // Verify PID still belongs to the expected service so we NEVER kill an unrelated macOS app
    if pid_matches_service_live(pid, service) {
        // Send SIGTERM to both the process group (for PHP_CLI_SERVER_WORKERS children) and the PID
        let _ = unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGTERM) };
        let res = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        if res != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) {
            let _ = Command::new("/usr/bin/osascript")
                .args([
                    "-e",
                    &format!("do shell script \"kill -TERM -{} {} 2>/dev/null || true\" with administrator privileges", pid, pid),
                ])
                .status();
        }
        for _ in 0..40 {
            if !is_pid_alive(pid) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        // Verify PID still belongs to the expected service so we NEVER kill an unrelated macOS app
    if pid_matches_service_live(pid, service) {
            let _ = unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
            let kill_res = unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
            if kill_res != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) {
                let _ = Command::new("/usr/bin/osascript")
                    .args([
                        "-e",
                        &format!(
                            "do shell script \"kill -KILL -{} {} 2>/dev/null || true\" with administrator privileges",
                            pid, pid
                        ),
                    ])
                    .status();
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    let _ = fs::remove_file(&pfile);
    if service == "php" {
        let _ = stop_service(project_id, "php_proxy");
    }
    Ok(true)
}

pub fn start_service(project: &ProjectConfig, service: &str) -> Result<u32> {
    if let Some(wname) = service.strip_prefix("worker:") {
        let worker = project
            .workers
            .iter()
            .find(|w| w.name == wname || slugify(&w.name) == slugify(wname))
            .ok_or_else(|| anyhow::anyhow!("Worker '{}' not found in project '{}'", wname, project.name))?;
        return start_worker(project, worker);
    }
    match service {
        "php" => start_php(project),
        "mysql" => start_mysql(project),
        "postgres" => start_postgres(project),
        "redis" => start_redis(project),
        "mailpit" => start_mailpit(project),
        "phpmyadmin" => start_phpmyadmin(project),
        "minio" => start_minio(project),
        "meilisearch" => start_meilisearch(project),
        other => bail!(
            "Unknown service '{}'. Expected php, mysql, postgres, redis, mailpit, phpmyadmin, minio, meilisearch, or worker:<name>.",
            other
        ),
    }
}

pub fn start_project(project: &ProjectConfig) -> Result<ProjectStatus> {
    if project.mysql.enabled {
        start_mysql(project)?;
    }
    if project.postgres.enabled {
        start_postgres(project)?;
    }
    if project.redis.enabled {
        start_redis(project)?;
    }
    if project.mailpit.enabled {
        start_mailpit(project)?;
    }
    if project.php.enabled {
        start_php(project)?;
    }
    if project.phpmyadmin.enabled {
        start_phpmyadmin(project)?;
    }
    if project.minio.enabled {
        start_minio(project)?;
    }
    if project.meilisearch.enabled {
        start_meilisearch(project)?;
    }
    for worker in &project.workers {
        if worker.enabled && !worker.command.trim().is_empty() {
            let _ = start_worker(project, worker);
        }
    }
    let _ = sync_proxy_routes();
    project_status(project)
}

pub fn stop_project(project: &ProjectConfig) -> Result<ProjectStatus> {
    for worker in &project.workers {
        let _ = stop_service(&project.id, &format!("worker:{}", worker.name));
    }
    for svc in ["share", "phpmyadmin", "php", "meilisearch", "minio", "mailpit", "redis", "postgres", "mysql"] {
        let _ = stop_service(&project.id, svc);
    }
    if let Ok(dirs) = ensure_project_dirs(&project.id) {
        let _ = fs::remove_file(dirs.pids_dir.join("started_at"));
    }
    project_status(project)
}

pub fn stop_all_projects() -> Result<()> {
    let reg = load_registry()?;
    for p in &reg.projects {
        let _ = stop_project(p);
    }
    Ok(())
}

fn latest_activity_unix_secs(dirs: &crate::config::ProjectDirs) -> Option<u64> {
    let mut latest = read_started_at(&dirs.pids_dir).unwrap_or(0);
    if let Ok(entries) = fs::read_dir(&dirs.logs_dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if let Ok(modified) = meta.modified() {
                    if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                        let secs = dur.as_secs();
                        if secs > latest {
                            latest = secs;
                        }
                    }
                }
            }
        }
    }
    if latest == 0 {
        None
    } else {
        Some(latest)
    }
}

pub fn check_auto_sleep() -> Result<Vec<String>> {
    let reg = load_registry()?;
    let now = now_unix_secs();
    let mut slept = Vec::new();

    for p in &reg.projects {
        if p.auto_sleep_minutes == 0 {
            continue;
        }
        let dirs = ensure_project_dirs(&p.id)?;
        let st = project_status(p)?;
        if st.running_services == 0 {
            continue;
        }
        if let Some(last_active) = latest_activity_unix_secs(&dirs) {
            let idle_mins = now.saturating_sub(last_active) / 60;
            if idle_mins >= u64::from(p.auto_sleep_minutes) {
                let _ = stop_project(p);
                slept.push(p.id.clone());
            }
        }
    }
    Ok(slept)
}

fn detect_framework(project_path: &str) -> Option<String> {
    let root = Path::new(project_path);
    if !root.exists() {
        return None;
    }
    if root.join("artisan").is_file() {
        return Some("Laravel".to_string());
    }
    if root.join("app/Config/Paths.php").is_file() || root.join("spark").is_file() {
        return Some("CodeIgniter".to_string());
    }
    if root.join("wp-config.php").is_file() || root.join("wp-login.php").is_file() {
        return Some("WordPress".to_string());
    }
    if root.join("symfony.lock").is_file() || root.join("bin/console").is_file() {
        return Some("Symfony".to_string());
    }
    if root.join("composer.json").is_file() {
        return Some("PHP · Composer".to_string());
    }
    if root.join("package.json").is_file() {
        return Some("Web App".to_string());
    }
    None
}

pub fn project_status(project: &ProjectConfig) -> Result<ProjectStatus> {
    let snap = ProcessSnapshot::capture();
    project_status_with_snapshot(project, &snap)
}

pub fn project_status_with_snapshot(
    project: &ProjectConfig,
    snap: &ProcessSnapshot,
) -> Result<ProjectStatus> {
    let dirs = project_dirs_readonly(&project.id)?;

    let php_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "php"))
        .map(|pid| snap.metrics_for_service(pid, "php"))
        .unwrap_or_default();
    let mysql_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "mysql"))
        .map(|pid| snap.metrics_for_service(pid, "mysql"))
        .unwrap_or_default();
    let pg_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "postgres"))
        .map(|pid| snap.metrics_for_service(pid, "postgres"))
        .unwrap_or_default();
    let redis_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "redis"))
        .map(|pid| snap.metrics_for_service(pid, "redis"))
        .unwrap_or_default();
    let mailpit_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "mailpit"))
        .map(|pid| snap.metrics_for_service(pid, "mailpit"))
        .unwrap_or_default();
    let pma_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "phpmyadmin"))
        .map(|pid| snap.metrics_for_service(pid, "phpmyadmin"))
        .unwrap_or_default();
    let minio_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "minio"))
        .map(|pid| snap.metrics_for_service(pid, "minio"))
        .unwrap_or_default();
    let meili_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "meilisearch"))
        .map(|pid| snap.metrics_for_service(pid, "meilisearch"))
        .unwrap_or_default();

    let conflict_info = |enabled: bool, running: bool, check_port: u16| -> (bool, Option<String>) {
        if enabled && !running && is_port_busy(check_port) {
            (true, port_owner(check_port))
        } else {
            (false, None)
        }
    };

    let php_check_port = if project.php.port == 80 && is_port80_helper_installed() {
        18080
    } else {
        project.php.port
    };
    let (php_conflict, php_owner) = conflict_info(project.php.enabled, php_metrics.running, php_check_port);
    let (mysql_conflict, mysql_owner) = conflict_info(project.mysql.enabled, mysql_metrics.running, project.mysql.port);
    let (pg_conflict, pg_owner) = conflict_info(project.postgres.enabled, pg_metrics.running, project.postgres.port);
    let (redis_conflict, redis_owner) = conflict_info(project.redis.enabled, redis_metrics.running, project.redis.port);
    let (mp_ui_conflict, mp_ui_owner) = conflict_info(project.mailpit.enabled, mailpit_metrics.running, project.mailpit.ui_port);
    let (mp_smtp_conflict, mp_smtp_owner) = conflict_info(project.mailpit.enabled, mailpit_metrics.running, project.mailpit.smtp_port);
    let (pma_conflict, pma_owner) = conflict_info(project.phpmyadmin.enabled, pma_metrics.running, project.phpmyadmin.port);
    let (minio_api_conflict, minio_api_owner) = conflict_info(project.minio.enabled, minio_metrics.running, project.minio.port);
    let (minio_ui_conflict, minio_ui_owner) = conflict_info(project.minio.enabled, minio_metrics.running, project.minio.console_port);
    let (meili_conflict, meili_owner) = conflict_info(project.meilisearch.enabled, meili_metrics.running, project.meilisearch.port);

    let mut services = vec![
        ServiceStatus {
            name: "php".to_string(),
            enabled: project.php.enabled,
            port: project.php.port,
            memory_limit: if project.php.xdebug {
                format!("{} · Xdebug", project.php.memory_limit)
            } else {
                project.php.memory_limit.clone()
            },
            endpoint: if let Some(ref domain) = project.domain {
                if !domain.trim().is_empty() {
                    format!("http://{}", domain.trim())
                } else {
                    format!("http://127.0.0.1:{}", project.php.port)
                }
            } else {
                format!("http://127.0.0.1:{}", project.php.port)
            },
            port_conflict: php_conflict,
            port_conflict_owner: php_owner,
            metrics: php_metrics,
        },
        ServiceStatus {
            name: "mysql".to_string(),
            enabled: project.mysql.enabled,
            port: project.mysql.port,
            memory_limit: project.mysql.buffer_pool_size.clone(),
            endpoint: format!(
                "mysql://root@127.0.0.1:{}/{}",
                project.mysql.port, project.mysql.database
            ),
            port_conflict: mysql_conflict,
            port_conflict_owner: mysql_owner,
            metrics: mysql_metrics,
        },
        ServiceStatus {
            name: "postgres".to_string(),
            enabled: project.postgres.enabled,
            port: project.postgres.port,
            memory_limit: project.postgres.shared_buffers.clone(),
            endpoint: format!(
                "postgresql://{}@127.0.0.1:{}/{}",
                project.postgres.user, project.postgres.port, project.postgres.database
            ),
            port_conflict: pg_conflict,
            port_conflict_owner: pg_owner,
            metrics: pg_metrics,
        },
        ServiceStatus {
            name: "redis".to_string(),
            enabled: project.redis.enabled,
            port: project.redis.port,
            memory_limit: project.redis.maxmemory.clone(),
            endpoint: format!("redis://127.0.0.1:{}", project.redis.port),
            port_conflict: redis_conflict,
            port_conflict_owner: redis_owner,
            metrics: redis_metrics,
        },
        ServiceStatus {
            name: "mailpit".to_string(),
            enabled: project.mailpit.enabled,
            port: project.mailpit.ui_port,
            memory_limit: "SMTP ".to_string() + &project.mailpit.smtp_port.to_string(),
            endpoint: format!("http://127.0.0.1:{}", project.mailpit.ui_port),
            port_conflict: mp_ui_conflict || mp_smtp_conflict,
            port_conflict_owner: mp_ui_owner.or(mp_smtp_owner),
            metrics: mailpit_metrics,
        },
        ServiceStatus {
            name: "phpmyadmin".to_string(),
            enabled: project.phpmyadmin.enabled,
            port: project.phpmyadmin.port,
            memory_limit: "Web UI".to_string(),
            endpoint: format!("http://127.0.0.1:{}", project.phpmyadmin.port),
            port_conflict: pma_conflict,
            port_conflict_owner: pma_owner,
            metrics: pma_metrics,
        },
        ServiceStatus {
            name: "minio".to_string(),
            enabled: project.minio.enabled,
            port: project.minio.port,
            memory_limit: format!("Console {}", project.minio.console_port),
            endpoint: format!("http://127.0.0.1:{}", project.minio.console_port),
            port_conflict: minio_api_conflict || minio_ui_conflict,
            port_conflict_owner: minio_api_owner.or(minio_ui_owner),
            metrics: minio_metrics,
        },
        ServiceStatus {
            name: "meilisearch".to_string(),
            enabled: project.meilisearch.enabled,
            port: project.meilisearch.port,
            memory_limit: "Search".to_string(),
            endpoint: format!("http://127.0.0.1:{}", project.meilisearch.port),
            port_conflict: meili_conflict,
            port_conflict_owner: meili_owner,
            metrics: meili_metrics,
        },
    ];

    for w in &project.workers {
        let slug = worker_slug(&w.name);
        let w_metrics = read_pid_file(&pid_file(&dirs.pids_dir, &slug))
            .map(|pid| snap.metrics_for_service(pid, &slug))
            .unwrap_or_default();
        services.push(ServiceStatus {
            name: format!("worker:{}", w.name),
            enabled: w.enabled,
            port: 0,
            memory_limit: "Worker".to_string(),
            endpoint: w.command.clone(),
            port_conflict: false,
            port_conflict_owner: None,
            metrics: w_metrics,
        });
    }

    let total_ram_mb: f64 =
        (services.iter().map(|s| s.metrics.rss_mb).sum::<f64>() * 10.0).round() / 10.0;
    let running_services = services.iter().filter(|s| s.metrics.running).count();
    let disk_mb = dir_size_mb_cached(&dirs.base, 300);

    Ok(ProjectStatus {
        config: project.clone(),
        data_dir: dirs.base.to_string_lossy().to_string(),
        disk_mb,
        total_ram_mb,
        running_services,
        env_snippet: generate_env_snippet(project),
        framework: detect_framework(&project.path),
        services,
    })
}

pub fn global_status() -> Result<GlobalStatus> {
    let reg = load_registry()?;
    let snap = ProcessSnapshot::capture();
    let mut projects = Vec::with_capacity(reg.projects.len());
    for p in &reg.projects {
        projects.push(project_status_with_snapshot(p, &snap)?);
    }
    let total_ram_mb =
        (projects.iter().map(|p| p.total_ram_mb).sum::<f64>() * 10.0).round() / 10.0;
    let total_disk_mb = (projects.iter().map(|p| p.disk_mb).sum::<f64>() * 10.0).round() / 10.0;
    let running_projects = projects.iter().filter(|p| p.running_services > 0).count();

    Ok(GlobalStatus {
        total_ram_mb,
        total_disk_mb,
        running_projects,
        host_vm: snap.host_vm,
        projects,
    })
}


pub fn auto_fix_ports(project: &ProjectConfig) -> Result<ProjectConfig> {
    let reg = load_registry()?;
    let mut reserved = collect_registered_ports(&reg, Some(&project.id));
    let mut updated = project.clone();
    let status = project_status(project)?;

    let is_running = |name: &str| {
        status
            .services
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.metrics.running)
            .unwrap_or(false)
    };

    if updated.php.enabled && !is_running("php") {
        if reserved.contains(&updated.php.port) || is_port_busy(updated.php.port) {
            updated.php.port = find_free_port(updated.php.port.max(8000), &reserved);
        }
        reserved.insert(updated.php.port);
    }
    if updated.mysql.enabled && !is_running("mysql") {
        if reserved.contains(&updated.mysql.port) || is_port_busy(updated.mysql.port) {
            updated.mysql.port = find_free_port(updated.mysql.port.max(3306), &reserved);
        }
        reserved.insert(updated.mysql.port);
    }
    if updated.postgres.enabled && !is_running("postgres") {
        if reserved.contains(&updated.postgres.port) || is_port_busy(updated.postgres.port) {
            updated.postgres.port = find_free_port(updated.postgres.port.max(5432), &reserved);
        }
        reserved.insert(updated.postgres.port);
    }
    if updated.redis.enabled && !is_running("redis") {
        if reserved.contains(&updated.redis.port) || is_port_busy(updated.redis.port) {
            updated.redis.port = find_free_port(updated.redis.port.max(6379), &reserved);
        }
        reserved.insert(updated.redis.port);
    }
    if updated.mailpit.enabled && !is_running("mailpit") {
        if reserved.contains(&updated.mailpit.smtp_port) || is_port_busy(updated.mailpit.smtp_port) {
            updated.mailpit.smtp_port = find_free_port(updated.mailpit.smtp_port.max(1025), &reserved);
        }
        reserved.insert(updated.mailpit.smtp_port);
        if reserved.contains(&updated.mailpit.ui_port) || is_port_busy(updated.mailpit.ui_port) {
            updated.mailpit.ui_port = find_free_port(updated.mailpit.ui_port.max(8025), &reserved);
        }
        reserved.insert(updated.mailpit.ui_port);
    }
    if updated.phpmyadmin.enabled && !is_running("phpmyadmin") {
        if reserved.contains(&updated.phpmyadmin.port) || is_port_busy(updated.phpmyadmin.port) {
            updated.phpmyadmin.port = find_free_port(updated.phpmyadmin.port.max(8080), &reserved);
        }
        reserved.insert(updated.phpmyadmin.port);
    }
    if updated.minio.enabled && !is_running("minio") {
        if reserved.contains(&updated.minio.port) || is_port_busy(updated.minio.port) {
            updated.minio.port = find_free_port(updated.minio.port.max(9000), &reserved);
        }
        reserved.insert(updated.minio.port);
        if reserved.contains(&updated.minio.console_port) || is_port_busy(updated.minio.console_port) {
            updated.minio.console_port = find_free_port(updated.minio.console_port.max(9001), &reserved);
        }
        reserved.insert(updated.minio.console_port);
    }
    if updated.meilisearch.enabled && !is_running("meilisearch") {
        if reserved.contains(&updated.meilisearch.port) || is_port_busy(updated.meilisearch.port) {
            updated.meilisearch.port = find_free_port(updated.meilisearch.port.max(7700), &reserved);
        }
        reserved.insert(updated.meilisearch.port);
    }

    add_or_update_project(updated)
}

pub fn read_logs(project_id: &str, service: &str, lines: usize) -> Result<String> {
    let dirs = ensure_project_dirs(project_id)?;
    if service == "all" {
        let mut combined = String::new();
        for svc in ["php", "mysql", "postgres", "redis", "mailpit", "phpmyadmin", "minio", "meilisearch"] {
            let text = tail_file(&log_file(&dirs.logs_dir, svc), lines / 4 + 10);
            if !text.is_empty() {
                combined.push_str(&format!("=== {} ===\n{}\n\n", svc.to_uppercase(), text));
            }
        }
        if let Ok(entries) = fs::read_dir(&dirs.logs_dir) {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if fname.starts_with("worker_") && fname.ends_with(".log") {
                    let text = tail_file(&entry.path(), lines / 4 + 10);
                    if !text.is_empty() {
                        let label = fname
                            .trim_start_matches("worker_")
                            .trim_end_matches(".log")
                            .to_uppercase();
                        combined.push_str(&format!("=== WORKER: {} ===\n{}\n\n", label, text));
                    }
                }
            }
        }
        return Ok(combined);
    }
    let file_key = if let Some(wname) = service.strip_prefix("worker:") {
        worker_slug(wname)
    } else {
        service.to_string()
    };
    Ok(tail_file(&log_file(&dirs.logs_dir, &file_key), lines))
}

pub fn clear_logs(project_id: &str, service: &str) -> Result<()> {
    let dirs = ensure_project_dirs(project_id)?;
    if service == "all" {
        for svc in ["php", "mysql", "postgres", "redis", "mailpit", "phpmyadmin", "minio", "meilisearch"] {
            let _ = fs::write(log_file(&dirs.logs_dir, svc), "");
        }
        if let Ok(entries) = fs::read_dir(&dirs.logs_dir) {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if fname.starts_with("worker_") && fname.ends_with(".log") {
                    let _ = fs::write(entry.path(), "");
                }
            }
        }
    } else {
        let file_key = if let Some(wname) = service.strip_prefix("worker:") {
            worker_slug(wname)
        } else {
            service.to_string()
        };
        let _ = fs::write(log_file(&dirs.logs_dir, &file_key), "");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_absolute_php_writable_path_ignores_comments_and_unsafe_paths() {
        let dir = std::env::temp_dir().join(format!("litebox_ci_paths_{}", std::process::id()));
        let cfg_dir = dir.join("app/Config");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::write(
            cfg_dir.join("Paths.php"),
            "<?php\n// public string $writableDirectory = '/var/log/ignored';\npublic string $writableDirectory = '/var/log/writable';\n",
        )
        .unwrap();

        let detected = runtime::detect_absolute_php_writable_path(&dir);
        assert_eq!(detected, Some(PathBuf::from("/var/log/writable")));

        // Unsafe path with traversal must be rejected
        fs::write(
            cfg_dir.join("Paths.php"),
            "<?php\npublic string $writableDirectory = '/var/log/../etc';\n",
        )
        .unwrap();
        assert_eq!(runtime::detect_absolute_php_writable_path(&dir), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_extract_http_host_strips_port_and_lowercases() {
        let req = b"GET / HTTP/1.1\r\nHost: Shop.TEST:80\r\nUser-Agent: curl\r\n\r\n";
        assert_eq!(proxy::extract_http_host(req), Some("shop.test".to_string()));

        let req_no_port = b"GET /api HTTP/1.1\r\nhost: api.local.test\r\n\r\n";
        assert_eq!(proxy::extract_http_host(req_no_port), Some("api.local.test".to_string()));

        let req_missing = b"GET / HTTP/1.1\r\nAccept: */*\r\n\r\n";
        assert_eq!(proxy::extract_http_host(req_missing), None);
    }

    #[test]
    fn test_tail_file_returns_last_n_lines() {
        let p = std::env::temp_dir().join(format!("litebox_tail_{}.log", std::process::id()));
        let content: String = (1..=50).map(|i| format!("line-{}\n", i)).collect();
        fs::write(&p, content).unwrap();
        let tailed = tail_file(&p, 3);
        assert_eq!(tailed, "line-48\nline-49\nline-50");
        let _ = fs::remove_file(&p);
    }
}
