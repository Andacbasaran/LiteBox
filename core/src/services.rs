use crate::config::{ensure_project_dirs, load_registry, ProjectConfig};
use crate::detect::{detect_mysql, detect_redis, resolve_php_binary};
use crate::metrics::{dir_size_mb, get_process_metrics, is_pid_alive, read_pid_file, ProcessMetrics};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub name: String,
    pub enabled: bool,
    pub port: u16,
    pub memory_limit: String,
    pub endpoint: String,
    pub metrics: ProcessMetrics,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectStatus {
    pub config: ProjectConfig,
    pub data_dir: String,
    pub disk_mb: f64,
    pub total_ram_mb: f64,
    pub running_services: usize,
    pub services: Vec<ServiceStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalStatus {
    pub total_ram_mb: f64,
    pub total_disk_mb: f64,
    pub running_projects: usize,
    pub projects: Vec<ProjectStatus>,
}

fn pid_file(pids_dir: &Path, service: &str) -> PathBuf {
    pids_dir.join(format!("{}.pid", service))
}

fn log_file(logs_dir: &Path, service: &str) -> PathBuf {
    logs_dir.join(format!("{}.log", service))
}

fn tail_file(path: &Path, max_lines: usize) -> String {
    let Ok(content) = fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

fn spawn_detached(mut cmd: Command, log_path: &Path) -> Result<u32> {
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
    let pid = child.id();
    // Intentionally do not wait on child; it is detached in its own process group.
    Ok(pid)
}

fn verify_started(pid: u32, log_path: &Path, wait_ms: u64, label: &str) -> Result<()> {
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

pub fn start_php(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "php");
    if let Some(pid) = read_pid_file(&pfile) {
        if is_pid_alive(pid) {
            return Ok(pid);
        }
    }

    let php_bin = resolve_php_binary(&project.php.version).ok_or_else(|| {
        anyhow::anyhow!(
            "PHP ({}) not found. Install it via Homebrew (brew install php).",
            project.php.version
        )
    })?;

    let lfile = log_file(&dirs.logs_dir, "php");
    let ini_path = dirs.php_dir.join("php.ini");
    let ini_content = format!(
        "memory_limit = {}\n\
         display_errors = On\n\
         error_reporting = E_ALL\n\
         log_errors = On\n\
         error_log = {}\n\
         upload_max_filesize = 64M\n\
         post_max_size = 64M\n",
        project.php.memory_limit,
        lfile.display()
    );
    fs::write(&ini_path, ini_content)?;

    let root = PathBuf::from(&project.path);
    let docroot = if let Some(ref custom) = project.php.docroot {
        let trimmed = custom.trim();
        if trimmed.is_empty() {
            root.clone()
        } else {
            root.join(trimmed)
        }
    } else if root.join("public").is_dir() {
        root.join("public")
    } else {
        root.clone()
    };

    let addr = format!("127.0.0.1:{}", project.php.port);
    let mut cmd = Command::new(&php_bin);
    cmd.arg("-c")
        .arg(&ini_path)
        .arg("-S")
        .arg(&addr)
        .arg("-t")
        .arg(&docroot)
        .current_dir(&root);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    verify_started(pid, &lfile, 250, "PHP")?;
    Ok(pid)
}

pub fn start_mysql(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "mysql");
    if let Some(pid) = read_pid_file(&pfile) {
        if is_pid_alive(pid) {
            return Ok(pid);
        }
    }

    let mysql_info = detect_mysql();
    if !mysql_info.installed {
        bail!("MySQL is not installed. Install it via Homebrew (brew install mysql).");
    }
    let mysqld_bin = PathBuf::from(&mysql_info.path);
    let lfile = log_file(&dirs.logs_dir, "mysql");
    let sock_path = dirs.mysql_dir.join("mysql.sock");
    let my_cnf = dirs.mysql_dir.join("my.cnf");

    // Initialize isolated SSD datadir on first launch
    let initialized =
        dirs.mysql_data.join("mysql").exists() || dirs.mysql_data.join("ibdata1").exists();
    if !initialized {
        let init_out = Command::new(&mysqld_bin)
            .arg("--initialize-insecure")
            .arg(format!("--datadir={}", dirs.mysql_data.display()))
            .arg(format!("--log-error={}", lfile.display()))
            .output()
            .context("Failed to initialize MySQL datadir")?;
        if !init_out.status.success() {
            let recent = tail_file(&lfile, 25);
            bail!(
                "MySQL datadir initialization failed:\n{}\n{}",
                String::from_utf8_lossy(&init_out.stderr),
                recent
            );
        }
    }

    // Ultra-low-RAM dev tuning (saves ~250-350 MB compared to defaults)
    let cnf_content = format!(
        "[mysqld]\n\
         datadir={}\n\
         socket={}\n\
         pid-file={}\n\
         log-error={}\n\
         port={}\n\
         bind-address=127.0.0.1\n\
         mysqlx=0\n\
         performance_schema=OFF\n\
         innodb_buffer_pool_size={}\n\
         innodb_log_buffer_size=4M\n\
         max_connections=30\n\
         table_open_cache=128\n\
         tmp_table_size=16M\n\
         max_heap_table_size=16M\n\
         skip-name-resolve\n",
        dirs.mysql_data.display(),
        sock_path.display(),
        pfile.display(),
        lfile.display(),
        project.mysql.port,
        project.mysql.buffer_pool_size
    );
    fs::write(&my_cnf, cnf_content)?;

    let mut cmd = Command::new(&mysqld_bin);
    cmd.arg(format!("--defaults-file={}", my_cnf.display()));

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    verify_started(pid, &lfile, 600, "MySQL")?;
    Ok(pid)
}

pub fn start_redis(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "redis");
    if let Some(pid) = read_pid_file(&pfile) {
        if is_pid_alive(pid) {
            return Ok(pid);
        }
    }

    let redis_info = detect_redis();
    if !redis_info.installed {
        bail!("Redis is not installed. Install it via Homebrew (brew install redis).");
    }
    let redis_bin = PathBuf::from(&redis_info.path);
    let lfile = log_file(&dirs.logs_dir, "redis");
    let conf_path = dirs.redis_dir.join("redis.conf");

    let conf_content = format!(
        "bind 127.0.0.1\n\
         port {}\n\
         dir {}\n\
         dbfilename dump.rdb\n\
         save 60 1\n\
         maxmemory {}\n\
         maxmemory-policy allkeys-lru\n\
         logfile \"{}\"\n\
         daemonize no\n",
        project.redis.port,
        dirs.redis_dir.display(),
        project.redis.maxmemory,
        lfile.display()
    );
    fs::write(&conf_path, conf_content)?;

    let mut cmd = Command::new(&redis_bin);
    cmd.arg(&conf_path);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    verify_started(pid, &lfile, 250, "Redis")?;
    Ok(pid)
}

pub fn stop_service(project_id: &str, service: &str) -> Result<bool> {
    let dirs = ensure_project_dirs(project_id)?;
    let pfile = pid_file(&dirs.pids_dir, service);
    let Some(pid) = read_pid_file(&pfile) else {
        return Ok(false);
    };

    if is_pid_alive(pid) {
        // Graceful SIGTERM so MySQL/Redis flush safely to SSD
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
        // Wait up to 4 seconds for graceful exit
        for _ in 0..40 {
            if !is_pid_alive(pid) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if is_pid_alive(pid) {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGKILL);
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    let _ = fs::remove_file(&pfile);
    Ok(true)
}

pub fn start_service(project: &ProjectConfig, service: &str) -> Result<u32> {
    match service {
        "php" => start_php(project),
        "mysql" => start_mysql(project),
        "redis" => start_redis(project),
        other => bail!("Unknown service '{}'. Expected php, mysql, or redis.", other),
    }
}

pub fn start_project(project: &ProjectConfig) -> Result<ProjectStatus> {
    if project.mysql.enabled {
        start_mysql(project)?;
    }
    if project.redis.enabled {
        start_redis(project)?;
    }
    if project.php.enabled {
        start_php(project)?;
    }
    project_status(project)
}

pub fn stop_project(project: &ProjectConfig) -> Result<ProjectStatus> {
    for svc in ["php", "redis", "mysql"] {
        let _ = stop_service(&project.id, svc);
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

pub fn project_status(project: &ProjectConfig) -> Result<ProjectStatus> {
    let dirs = ensure_project_dirs(&project.id)?;

    let php_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "php"))
        .map(get_process_metrics)
        .unwrap_or_default();
    let mysql_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "mysql"))
        .map(get_process_metrics)
        .unwrap_or_default();
    let redis_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "redis"))
        .map(get_process_metrics)
        .unwrap_or_default();

    let services = vec![
        ServiceStatus {
            name: "php".to_string(),
            enabled: project.php.enabled,
            port: project.php.port,
            memory_limit: project.php.memory_limit.clone(),
            endpoint: format!("http://127.0.0.1:{}", project.php.port),
            metrics: php_metrics,
        },
        ServiceStatus {
            name: "mysql".to_string(),
            enabled: project.mysql.enabled,
            port: project.mysql.port,
            memory_limit: project.mysql.buffer_pool_size.clone(),
            endpoint: format!("mysql://root@127.0.0.1:{}/{}", project.mysql.port, project.mysql.database),
            metrics: mysql_metrics,
        },
        ServiceStatus {
            name: "redis".to_string(),
            enabled: project.redis.enabled,
            port: project.redis.port,
            memory_limit: project.redis.maxmemory.clone(),
            endpoint: format!("redis://127.0.0.1:{}", project.redis.port),
            metrics: redis_metrics,
        },
    ];

    let total_ram_mb: f64 =
        (services.iter().map(|s| s.metrics.rss_mb).sum::<f64>() * 10.0).round() / 10.0;
    let running_services = services.iter().filter(|s| s.metrics.running).count();
    let disk_mb = dir_size_mb(&dirs.base);

    Ok(ProjectStatus {
        config: project.clone(),
        data_dir: dirs.base.to_string_lossy().to_string(),
        disk_mb,
        total_ram_mb,
        running_services,
        services,
    })
}

pub fn global_status() -> Result<GlobalStatus> {
    let reg = load_registry()?;
    let mut projects = Vec::new();
    for p in &reg.projects {
        projects.push(project_status(p)?);
    }
    let total_ram_mb =
        (projects.iter().map(|p| p.total_ram_mb).sum::<f64>() * 10.0).round() / 10.0;
    let total_disk_mb = (projects.iter().map(|p| p.disk_mb).sum::<f64>() * 10.0).round() / 10.0;
    let running_projects = projects.iter().filter(|p| p.running_services > 0).count();

    Ok(GlobalStatus {
        total_ram_mb,
        total_disk_mb,
        running_projects,
        projects,
    })
}

pub fn read_logs(project_id: &str, service: &str, lines: usize) -> Result<String> {
    let dirs = ensure_project_dirs(project_id)?;
    if service == "all" {
        let mut combined = String::new();
        for svc in ["php", "mysql", "redis"] {
            let text = tail_file(&log_file(&dirs.logs_dir, svc), lines / 3 + 10);
            if !text.is_empty() {
                combined.push_str(&format!("=== {} ===\n{}\n\n", svc.to_uppercase(), text));
            }
        }
        return Ok(combined);
    }
    Ok(tail_file(&log_file(&dirs.logs_dir, service), lines))
}

pub fn clear_logs(project_id: &str, service: &str) -> Result<()> {
    let dirs = ensure_project_dirs(project_id)?;
    if service == "all" {
        for svc in ["php", "mysql", "redis"] {
            let _ = fs::write(log_file(&dirs.logs_dir, svc), "");
        }
    } else {
        let _ = fs::write(log_file(&dirs.logs_dir, service), "");
    }
    Ok(())
}
