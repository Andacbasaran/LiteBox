use crate::config::{
    add_or_update_project, collect_registered_ports, ensure_project_dirs, find_free_port,
    generate_env_snippet, litebox_home, load_registry, ProjectConfig,
};
use crate::detect::{
    detect_mailpit, detect_mysql, detect_postgres, detect_redis, find_mysql_client,
    find_mysqldump, find_postgres_bin_dir, resolve_php_binary,
};
use crate::metrics::{
    dir_size_mb_cached, is_pid_alive, is_port_busy, read_pid_file, HostVmUsage, ProcessMetrics,
    ProcessSnapshot,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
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

fn pid_file(pids_dir: &Path, service: &str) -> PathBuf {
    pids_dir.join(format!("{}.pid", service))
}

fn log_file(logs_dir: &Path, service: &str) -> PathBuf {
    logs_dir.join(format!("{}.log", service))
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn touch_started_at(pids_dir: &Path) {
    let _ = fs::write(pids_dir.join("started_at"), now_unix_secs().to_string());
}

fn read_started_at(pids_dir: &Path) -> Option<u64> {
    fs::read_to_string(pids_dir.join("started_at"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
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
    Ok(child.id())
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

/// Detects hardcoded Linux-container absolute writable paths in standard PHP framework configs
/// (e.g. CodeIgniter 4's `app/Config/Paths.php`: `$writableDirectory = '/var/log/writable';`)
/// so migrated Docker/OrbStack apps don't fail with "WRITEPATH is not set correctly" on macOS.
fn detect_absolute_php_writable_path(project_root: &Path) -> Option<PathBuf> {
    let paths_php = project_root.join("app/Config/Paths.php");
    let content = fs::read_to_string(paths_php).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with('*') {
            continue;
        }
        if !trimmed.contains("$writableDirectory") {
            continue;
        }
        let Some((_, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let rhs_clean = rhs.trim().trim_end_matches(';').trim();
        let unquoted = rhs_clean
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| rhs_clean.strip_prefix('"').and_then(|s| s.strip_suffix('"')));
        let Some(candidate) = unquoted else {
            continue;
        };
        let allowed_prefix = candidate.starts_with("/var/log/")
            || candidate.starts_with("/var/tmp/")
            || candidate.starts_with("/tmp/");
        let safe_chars = candidate
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.'));
        if allowed_prefix && safe_chars && !candidate.contains("..") {
            return Some(PathBuf::from(candidate));
        }
    }
    None
}

fn ensure_php_writable_paths(project_root: &Path) {
    let Some(target) = detect_absolute_php_writable_path(project_root) else {
        return;
    };
    if target.is_dir() {
        return;
    }
    let subdirs = ["cache", "logs", "session", "uploads", "debugbar"];
    let target_str = target.to_string_lossy();
    if target_str.starts_with("/tmp/") || target_str.starts_with("/var/tmp/") {
        for sub in subdirs {
            let _ = fs::create_dir_all(target.join(sub));
        }
        return;
    }
    if target_str.starts_with("/var/log/") {
        let user = std::env::var("USER").unwrap_or_default();
        let safe_user: String = user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            .collect();
        let chown_part = if safe_user.is_empty() {
            String::new()
        } else {
            format!(" && chown -R {}:staff '{}'", safe_user, target_str)
        };
        let sh_cmd = format!(
            "mkdir -p '{0}/cache' '{0}/logs' '{0}/session' '{0}/uploads' '{0}/debugbar'{1} && chmod -R 775 '{0}'",
            target_str, chown_part
        );
        let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                &format!("do shell script \"{}\" with administrator privileges", escaped),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub const PORT80_PLIST: &str = "/Library/LaunchDaemons/com.abasaran.litebox.port80.plist";
const PORT80_HELPER_BIN: &str = "/usr/local/libexec/litebox-proxy";

pub fn is_port80_helper_installed() -> bool {
    Path::new(PORT80_PLIST).exists()
}

pub fn install_port80_helper() -> Result<()> {
    let self_bin = std::env::current_exe().context("Could not locate litebox binary")?;
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.abasaran.litebox.port80</string>
    <key>ProgramArguments</key>
    <array>
        <string>{0}</string>
        <string>proxy</string>
        <string>--listen</string>
        <string>0.0.0.0:80</string>
        <string>--target</string>
        <string>127.0.0.1:18080</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
</dict>
</plist>
"#,
        PORT80_HELPER_BIN
    );
    let tmp_plist = litebox_home()?.join("com.abasaran.litebox.port80.plist");
    fs::write(&tmp_plist, plist)?;

    let sh_cmd = format!(
        "mkdir -p /usr/local/libexec && cp '{}' '{}' && chmod 755 '{}' && cp '{}' '{}' && chown root:wheel '{}' && chmod 644 '{}' && (launchctl bootout system/com.abasaran.litebox.port80 2>/dev/null || true) && launchctl bootstrap system '{}'",
        self_bin.display().to_string().replace('\'', "'\\''"),
        PORT80_HELPER_BIN,
        PORT80_HELPER_BIN,
        tmp_plist.display().to_string().replace('\'', "'\\''"),
        PORT80_PLIST,
        PORT80_PLIST,
        PORT80_PLIST,
        PORT80_PLIST,
    );
    let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{}\" with administrator privileges", escaped),
        ])
        .output()
        .context("Port 80 şifresiz köprüsü kurulamadı")?;
    let _ = fs::remove_file(&tmp_plist);
    if !osa.status.success() {
        bail!(
            "Port 80 şifresiz köprüsü kurulamadı: {}",
            String::from_utf8_lossy(&osa.stderr)
        );
    }
    thread::sleep(Duration::from_millis(300));
    Ok(())
}

pub fn uninstall_port80_helper() -> Result<()> {
    let sh_cmd = format!(
        "(launchctl bootout system/com.abasaran.litebox.port80 2>/dev/null || true) && rm -f '{}' '{}'",
        PORT80_PLIST, PORT80_HELPER_BIN
    );
    let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{}\" with administrator privileges", escaped),
        ])
        .output()
        .context("Port 80 şifresiz köprüsü kaldırılamadı")?;
    if !osa.status.success() {
        bail!(
            "Port 80 şifresiz köprüsü kaldırılamadı: {}",
            String::from_utf8_lossy(&osa.stderr)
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

    let using_port80_daemon = project.php.port == 80 && is_port80_helper_installed();
    let check_port = if using_port80_daemon { 18080 } else { project.php.port };
    if is_port_busy(check_port) {
        bail!(
            "Port {} is already in use. Change PHP port in project settings or stop the conflicting process.",
            project.php.port
        );
    }

    let php_bin = resolve_php_binary(&project.php.version).ok_or_else(|| {
        anyhow::anyhow!(
            "PHP ({}) not found. Install it via Homebrew (brew install php).",
            project.php.version
        )
    })?;

    let lfile = log_file(&dirs.logs_dir, "php");

    let root = PathBuf::from(&project.path);
    ensure_php_writable_paths(&root);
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

    // Generate Nginx-compatible router.php (try_files $uri $uri/ /index.php) when index.php exists
    let router_path = dirs.php_dir.join("router.php");
    let use_router = docroot.join("index.php").is_file();
    if use_router {
        let router_code = r#"<?php
$uri = urldecode(parse_url($_SERVER['REQUEST_URI'] ?? '/', PHP_URL_PATH) ?: '/');
$docroot = rtrim($_SERVER['DOCUMENT_ROOT'] ?? getcwd(), '/');
$target = $docroot . $uri;
if ($uri !== '/' && is_file($target)) {
    return false;
}
if ($uri !== '/' && is_dir($target)) {
    if (is_file(rtrim($target, '/') . '/index.php')) {
        $_SERVER['SCRIPT_FILENAME'] = rtrim($target, '/') . '/index.php';
        require $_SERVER['SCRIPT_FILENAME'];
        return true;
    }
    if (is_file(rtrim($target, '/') . '/index.html')) {
        return false;
    }
}
$_SERVER['SCRIPT_FILENAME'] = $docroot . '/index.php';
require $docroot . '/index.php';
"#;
        fs::write(&router_path, router_code)?;
    }

    // Use -d flags instead of -c so Homebrew's php.ini and all PECL extensions (redis, imagick, etc.) stay loaded!
    // PHP_CLI_SERVER_WORKERS=4 enables multi-worker concurrency so assets & AJAX requests don't block each other.
    // For privileged ports (< 1024, e.g. port 80), we NEVER run PHP itself as root via osascript
    // because macOS TCC blocks osascript/root from reading ~/Desktop & ~/Documents ("Operation not permitted").
    // Instead, PHP runs as the normal user on an internal high port and `litebox proxy` forwards TCP traffic!
    let (php_port, needs_proxy) = if project.php.port < 1024 {
        (18000u16.saturating_add(project.php.port), true)
    } else {
        (project.php.port, false)
    };
    let addr = if needs_proxy {
        format!("127.0.0.1:{}", php_port)
    } else {
        format!("0.0.0.0:{}", php_port)
    };

    let mut cmd = Command::new(&php_bin);
    cmd.env("PHP_CLI_SERVER_WORKERS", "4")
        .arg("-d")
        .arg(format!("memory_limit={}", project.php.memory_limit))
        .arg("-d")
        .arg("display_errors=On")
        .arg("-d")
        .arg("log_errors=On")
        .arg("-d")
        .arg(format!("error_log={}", lfile.display()))
        .arg("-d")
        .arg("upload_max_filesize=64M")
        .arg("-d")
        .arg("post_max_size=64M")
        .arg("-S")
        .arg(&addr)
        .arg("-t")
        .arg(&docroot);
    if use_router {
        cmd.arg(&router_path);
    }
    cmd.current_dir(&root);
    let pid = spawn_detached(cmd, &lfile)?;

    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 350, "PHP")?;

    if needs_proxy {
        if project.php.port == 80 {
            if !is_port80_helper_installed() {
                // One-time LaunchDaemon setup: asks macOS admin password ONCE ever, never again on start/stop/restart!
                install_port80_helper()?;
            }
        } else {
            let self_bin = std::env::current_exe().context("Could not locate litebox binary")?;
            let listen_addr = format!("0.0.0.0:{}", project.php.port);
            let proxy_log = log_file(&dirs.logs_dir, "php_proxy");
            let sh_cmd = format!(
                "'{}' proxy --listen '{}' --target '{}' >> '{}' 2>&1 </dev/null & echo $!",
                self_bin.display().to_string().replace('\'', "'\\''"),
                listen_addr,
                addr,
                proxy_log.display().to_string().replace('\'', "'\\''"),
            );
            let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
            let osa = Command::new("/usr/bin/osascript")
                .args([
                    "-e",
                    &format!("do shell script \"{}\" with administrator privileges", escaped),
                ])
                .output()
                .context("Failed to request administrator privileges for privileged port proxy")?;
            if !osa.status.success() {
                let _ = stop_service(&project.id, "php");
                bail!(
                    "Port {} için yönetici izni alınamadı: {}",
                    project.php.port,
                    String::from_utf8_lossy(&osa.stderr)
                );
            }
            if let Some(proxy_pid) = String::from_utf8_lossy(&osa.stdout)
                .trim()
                .lines()
                .last()
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                let proxy_pfile = pid_file(&dirs.pids_dir, "php_proxy");
                fs::write(&proxy_pfile, proxy_pid.to_string())?;
            }
        }
    }

    Ok(pid)
}

/// Lightweight zero-dependency TCP proxy used to expose unprivileged PHP servers on port < 1024
/// without triggering macOS TCC "Operation not permitted" errors on ~/Desktop or ~/Documents.
pub fn run_tcp_proxy(listen: &str, target: &str) -> Result<()> {
    let listener = std::net::TcpListener::bind(listen)
        .with_context(|| format!("Failed to bind proxy on {}", listen))?;
    let target_owned = target.to_string();
    for stream in listener.incoming().flatten() {
        let tgt = target_owned.clone();
        thread::spawn(move || {
            let Ok(mut upstream) = std::net::TcpStream::connect(&tgt) else {
                return;
            };
            let Ok(mut client_r) = stream.try_clone() else {
                return;
            };
            let Ok(mut upstream_w) = upstream.try_clone() else {
                return;
            };
            let mut client_w = stream;
            let t1 = thread::spawn(move || {
                let _ = std::io::copy(&mut client_r, &mut upstream_w);
                let _ = upstream_w.shutdown(std::net::Shutdown::Write);
            });
            let _ = std::io::copy(&mut upstream, &mut client_w);
            let _ = client_w.shutdown(std::net::Shutdown::Write);
            let _ = t1.join();
        });
    }
    Ok(())
}

pub fn start_mysql(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "mysql");
    if let Some(pid) = read_pid_file(&pfile) {
        if is_pid_alive(pid) {
            return Ok(pid);
        }
    }

    if is_port_busy(project.mysql.port) {
        bail!(
            "Port {} is already in use. Change MySQL port in project settings or stop the conflicting process.",
            project.mysql.port
        );
    }

    let mysql_info = detect_mysql();
    if !mysql_info.installed {
        bail!("MySQL is not installed. Install it via Homebrew (brew install mysql).");
    }
    let mysqld_bin = PathBuf::from(&mysql_info.path);
    let lfile = log_file(&dirs.logs_dir, "mysql");
    let sock_path = dirs.mysql_dir.join("mysql.sock");
    let my_cnf = dirs.mysql_dir.join("my.cnf");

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

    let cnf_content = format!(
        "[mysqld]\n\
         datadir={}\n\
         socket={}\n\
         pid-file={}\n\
         log-error={}\n\
         port={}\n\
         bind-address=0.0.0.0\n\
         sql_mode=NO_ENGINE_SUBSTITUTION\n\
         mysqlx=0\n\
         performance_schema=OFF\n\
         innodb_buffer_pool_size={}\n\
         innodb_log_buffer_size=4M\n\
         max_connections=30\n\
         table_open_cache=128\n\
         tmp_table_size=16M\n\
         max_heap_table_size=16M\n",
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
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 650, "MySQL")?;

    // Auto-grant 127.0.0.1 root access + create configured database once socket is ready
    let db_name: String = project
        .mysql
        .database
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if let Some(mysql_cli) = find_mysql_client() {
        let mut sql = String::from(
            "CREATE USER IF NOT EXISTS 'root'@'127.0.0.1' IDENTIFIED BY ''; \
             GRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION; \
             CREATE USER IF NOT EXISTS 'root'@'%' IDENTIFIED BY ''; \
             GRANT ALL PRIVILEGES ON *.* TO 'root'@'%' WITH GRANT OPTION; ",
        );
        if !db_name.is_empty() {
            sql.push_str(&format!("CREATE DATABASE IF NOT EXISTS `{}`; ", db_name));
        }
        sql.push_str("FLUSH PRIVILEGES;");

        for _ in 0..16 {
            if sock_path.exists() {
                let ok = Command::new(&mysql_cli)
                    .arg(format!("--socket={}", sock_path.display()))
                    .arg("-u")
                    .arg("root")
                    .arg("-e")
                    .arg(&sql)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    Ok(pid)
}

pub fn start_postgres(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "postgres");
    if let Some(pid) = read_pid_file(&pfile) {
        if is_pid_alive(pid) {
            return Ok(pid);
        }
    }

    if is_port_busy(project.postgres.port) {
        bail!(
            "Port {} is already in use. Change PostgreSQL port in project settings.",
            project.postgres.port
        );
    }

    let pg_info = detect_postgres();
    if !pg_info.installed {
        bail!("PostgreSQL is not installed. Install it via Homebrew (brew install postgresql@16).");
    }
    let bin_dir = find_postgres_bin_dir().context("Could not locate PostgreSQL bin directory")?;
    let postgres_bin = bin_dir.join("postgres");
    let initdb_bin = bin_dir.join("initdb");
    let createdb_bin = bin_dir.join("createdb");
    let lfile = log_file(&dirs.logs_dir, "postgres");

    if !dirs.postgres_data.join("PG_VERSION").exists() {
        let init_out = Command::new(&initdb_bin)
            .arg("-D")
            .arg(&dirs.postgres_data)
            .arg("-U")
            .arg(&project.postgres.user)
            .arg("--auth=trust")
            .arg("--encoding=UTF8")
            .output()
            .context("Failed to initialize PostgreSQL datadir")?;
        if !init_out.status.success() {
            bail!(
                "PostgreSQL initdb failed:\n{}",
                String::from_utf8_lossy(&init_out.stderr)
            );
        }
    }

    // Ultra-low-RAM dev tuning
    let pg_conf = dirs.postgres_data.join("postgresql.auto.conf");
    let conf_content = format!(
        "listen_addresses = '127.0.0.1'\n\
         port = {}\n\
         shared_buffers = '{}'\n\
         work_mem = '4MB'\n\
         maintenance_work_mem = '16MB'\n\
         effective_cache_size = '64MB'\n\
         max_connections = 30\n\
         unix_socket_directories = '{}'\n",
        project.postgres.port,
        project.postgres.shared_buffers,
        dirs.postgres_dir.display()
    );
    fs::write(&pg_conf, conf_content)?;

    let mut cmd = Command::new(&postgres_bin);
    cmd.arg("-D").arg(&dirs.postgres_data);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 600, "PostgreSQL")?;

    // Best-effort auto-create database
    let db_name: String = project
        .postgres
        .database
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if !db_name.is_empty() && createdb_bin.exists() {
        for _ in 0..8 {
            let ok = Command::new(&createdb_bin)
                .arg("-h")
                .arg("127.0.0.1")
                .arg("-p")
                .arg(project.postgres.port.to_string())
                .arg("-U")
                .arg(&project.postgres.user)
                .arg(&db_name)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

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

    if is_port_busy(project.redis.port) {
        bail!(
            "Port {} is already in use. Change Redis port in project settings.",
            project.redis.port
        );
    }

    let redis_info = detect_redis();
    if !redis_info.installed {
        bail!("Redis is not installed. Install it via Homebrew (brew install redis).");
    }
    let redis_bin = PathBuf::from(&redis_info.path);
    let lfile = log_file(&dirs.logs_dir, "redis");
    let conf_path = dirs.redis_dir.join("redis.conf");

    let conf_content = format!(
        "bind 0.0.0.0\n\
         protected-mode no\n\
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
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 250, "Redis")?;
    Ok(pid)
}

pub fn start_mailpit(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "mailpit");
    if let Some(pid) = read_pid_file(&pfile) {
        if is_pid_alive(pid) {
            return Ok(pid);
        }
    }

    if is_port_busy(project.mailpit.smtp_port) || is_port_busy(project.mailpit.ui_port) {
        bail!(
            "Mailpit port ({} or {}) is already in use.",
            project.mailpit.smtp_port,
            project.mailpit.ui_port
        );
    }

    let mp_info = detect_mailpit();
    if !mp_info.installed {
        bail!("Mailpit is not installed. Install it via Homebrew (brew install mailpit).");
    }
    let mp_bin = PathBuf::from(&mp_info.path);
    let lfile = log_file(&dirs.logs_dir, "mailpit");
    let db_path = dirs.mailpit_dir.join("mailpit.db");

    let mut cmd = Command::new(&mp_bin);
    cmd.arg("--smtp")
        .arg(format!("127.0.0.1:{}", project.mailpit.smtp_port))
        .arg("--listen")
        .arg(format!("127.0.0.1:{}", project.mailpit.ui_port))
        .arg("--database")
        .arg(&db_path);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 250, "Mailpit")?;
    Ok(pid)
}

fn ensure_phpmyadmin_installed() -> Result<PathBuf> {
    let tools_dir = litebox_home()?.join("tools");
    let pma_dir = tools_dir.join("phpmyadmin");
    if !pma_dir.join("index.php").exists() {
        fs::create_dir_all(&pma_dir)?;
        let tar_path = tools_dir.join("phpmyadmin.tar.gz");
        let url = "https://files.phpmyadmin.net/phpMyAdmin/5.2.2/phpMyAdmin-5.2.2-english.tar.gz";
        let dl = Command::new("/usr/bin/curl")
            .args(["-fsSL", url, "-o"])
            .arg(&tar_path)
            .output()
            .context("Failed to download phpMyAdmin")?;
        if !dl.status.success() {
            bail!(
                "phpMyAdmin indirilemedi: {}",
                String::from_utf8_lossy(&dl.stderr)
            );
        }
        let untar = Command::new("/usr/bin/tar")
            .args(["-xzf"])
            .arg(&tar_path)
            .arg("--strip-components=1")
            .arg("-C")
            .arg(&pma_dir)
            .output()
            .context("Failed to extract phpMyAdmin")?;
        let _ = fs::remove_file(&tar_path);
        if !untar.status.success() {
            bail!(
                "phpMyAdmin arşivi açılamadı: {}",
                String::from_utf8_lossy(&untar.stderr)
            );
        }
    }

    // Dynamic env-aware config.inc.php so each project connects to its own MySQL port
    let cfg_php = r#"<?php
$cfg['blowfish_secret'] = 'litebox0123456789abcdef0123456789';
$i = 1;
$cfg['Servers'][$i]['auth_type'] = 'config';
$cfg['Servers'][$i]['host'] = getenv('LITEBOX_PMA_SOCKET') ? 'localhost' : (getenv('LITEBOX_PMA_HOST') ?: '127.0.0.1');
$cfg['Servers'][$i]['socket'] = getenv('LITEBOX_PMA_SOCKET') ?: '';
$cfg['Servers'][$i]['port'] = getenv('LITEBOX_PMA_PORT') ?: '3306';
$cfg['Servers'][$i]['user'] = 'root';
$cfg['Servers'][$i]['password'] = '';
$cfg['Servers'][$i]['AllowNoPassword'] = true;
$cfg['AllowArbitraryServer'] = true;
$cfg['TempDir'] = getenv('LITEBOX_PMA_TMP') ?: sys_get_temp_dir();
"#;
    fs::write(pma_dir.join("config.inc.php"), cfg_php)?;
    Ok(pma_dir)
}

pub fn start_phpmyadmin(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "phpmyadmin");
    if let Some(pid) = read_pid_file(&pfile) {
        if is_pid_alive(pid) {
            return Ok(pid);
        }
    }

    if is_port_busy(project.phpmyadmin.port) {
        bail!(
            "Port {} is already in use. Change phpMyAdmin port in project settings.",
            project.phpmyadmin.port
        );
    }

    let php_bin = resolve_php_binary("auto")
        .ok_or_else(|| anyhow::anyhow!("PHP bulunamadı. phpMyAdmin için PHP gereklidir (brew install php)."))?;
    let pma_dir = ensure_phpmyadmin_installed()?;
    let tmp_dir = dirs.phpmyadmin_dir.join("tmp");
    fs::create_dir_all(&tmp_dir)?;

    let lfile = log_file(&dirs.logs_dir, "phpmyadmin");
    let addr = format!("127.0.0.1:{}", project.phpmyadmin.port);
    let mysql_port = if project.mysql.enabled {
        project.mysql.port
    } else {
        3306
    };

    let mysql_sock = dirs.mysql_dir.join("mysql.sock");
    let mut cmd = Command::new(&php_bin);
    cmd.arg("-S")
        .arg(&addr)
        .arg("-t")
        .arg(&pma_dir)
        .env("LITEBOX_PMA_HOST", "127.0.0.1")
        .env("LITEBOX_PMA_PORT", mysql_port.to_string())
        .env("LITEBOX_PMA_SOCKET", if project.mysql.enabled { mysql_sock.to_string_lossy().to_string() } else { String::new() })
        .env("LITEBOX_PMA_TMP", &tmp_dir);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 250, "phpMyAdmin")?;
    Ok(pid)
}

pub fn stop_service(project_id: &str, service: &str) -> Result<bool> {
    let dirs = ensure_project_dirs(project_id)?;
    let pfile = pid_file(&dirs.pids_dir, service);
    let Some(pid) = read_pid_file(&pfile) else {
        return Ok(false);
    };

    if is_pid_alive(pid) {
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
        if is_pid_alive(pid) {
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
    match service {
        "php" => start_php(project),
        "mysql" => start_mysql(project),
        "postgres" => start_postgres(project),
        "redis" => start_redis(project),
        "mailpit" => start_mailpit(project),
        "phpmyadmin" => start_phpmyadmin(project),
        other => bail!(
            "Unknown service '{}'. Expected php, mysql, postgres, redis, mailpit, or phpmyadmin.",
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
    project_status(project)
}

pub fn stop_project(project: &ProjectConfig) -> Result<ProjectStatus> {
    for svc in ["phpmyadmin", "php", "mailpit", "redis", "postgres", "mysql"] {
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
        if let Some(started) = read_started_at(&dirs.pids_dir) {
            let elapsed_mins = now.saturating_sub(started) / 60;
            if elapsed_mins >= u64::from(p.auto_sleep_minutes) {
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
    let dirs = ensure_project_dirs(&project.id)?;

    let php_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "php"))
        .map(|pid| snap.metrics_for(pid))
        .unwrap_or_default();
    let mysql_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "mysql"))
        .map(|pid| snap.metrics_for(pid))
        .unwrap_or_default();
    let pg_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "postgres"))
        .map(|pid| snap.metrics_for(pid))
        .unwrap_or_default();
    let redis_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "redis"))
        .map(|pid| snap.metrics_for(pid))
        .unwrap_or_default();
    let mailpit_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "mailpit"))
        .map(|pid| snap.metrics_for(pid))
        .unwrap_or_default();
    let pma_metrics = read_pid_file(&pid_file(&dirs.pids_dir, "phpmyadmin"))
        .map(|pid| snap.metrics_for(pid))
        .unwrap_or_default();

    let services = vec![
        ServiceStatus {
            name: "php".to_string(),
            enabled: project.php.enabled,
            port: project.php.port,
            memory_limit: project.php.memory_limit.clone(),
            endpoint: format!("http://127.0.0.1:{}", project.php.port),
            port_conflict: project.php.enabled
                && !php_metrics.running
                && is_port_busy(if project.php.port == 80 && is_port80_helper_installed() {
                    18080
                } else {
                    project.php.port
                }),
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
            port_conflict: project.mysql.enabled && !mysql_metrics.running && is_port_busy(project.mysql.port),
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
            port_conflict: project.postgres.enabled && !pg_metrics.running && is_port_busy(project.postgres.port),
            metrics: pg_metrics,
        },
        ServiceStatus {
            name: "redis".to_string(),
            enabled: project.redis.enabled,
            port: project.redis.port,
            memory_limit: project.redis.maxmemory.clone(),
            endpoint: format!("redis://127.0.0.1:{}", project.redis.port),
            port_conflict: project.redis.enabled && !redis_metrics.running && is_port_busy(project.redis.port),
            metrics: redis_metrics,
        },
        ServiceStatus {
            name: "mailpit".to_string(),
            enabled: project.mailpit.enabled,
            port: project.mailpit.ui_port,
            memory_limit: "SMTP ".to_string() + &project.mailpit.smtp_port.to_string(),
            endpoint: format!("http://127.0.0.1:{}", project.mailpit.ui_port),
            port_conflict: project.mailpit.enabled
                && !mailpit_metrics.running
                && (is_port_busy(project.mailpit.ui_port) || is_port_busy(project.mailpit.smtp_port)),
            metrics: mailpit_metrics,
        },
        ServiceStatus {
            name: "phpmyadmin".to_string(),
            enabled: project.phpmyadmin.enabled,
            port: project.phpmyadmin.port,
            memory_limit: "Web UI".to_string(),
            endpoint: format!("http://127.0.0.1:{}", project.phpmyadmin.port),
            port_conflict: project.phpmyadmin.enabled
                && !pma_metrics.running
                && is_port_busy(project.phpmyadmin.port),
            metrics: pma_metrics,
        },
    ];

    let total_ram_mb: f64 =
        (services.iter().map(|s| s.metrics.rss_mb).sum::<f64>() * 10.0).round() / 10.0;
    let running_services = services.iter().filter(|s| s.metrics.running).count();
    let disk_mb = dir_size_mb_cached(&dirs.base, 30);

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

pub fn db_dump(project: &ProjectConfig, out_path: &Path) -> Result<String> {
    if project.mysql.enabled {
        let mysqldump = find_mysqldump()
            .ok_or_else(|| anyhow::anyhow!("mysqldump bulunamadı (Homebrew MySQL gerekli)."))?;
        let dirs = ensure_project_dirs(&project.id)?;
        let sock = dirs.mysql_dir.join("mysql.sock");
        let mut cmd = Command::new(mysqldump);
        if sock.exists() {
            cmd.arg(format!("--socket={}", sock.display()));
        } else {
            cmd.args(["-h", "127.0.0.1", "-P", &project.mysql.port.to_string()]);
        }
        cmd.args([
            "-u",
            "root",
            "--single-transaction",
            "--quick",
            &project.mysql.database,
        ]);
        let output = cmd.output().context("mysqldump çalıştırılamadı")?;
        if !output.status.success() {
            bail!(
                "MySQL yedeği alınamadı (servisin çalıştığından emin olun): {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        fs::write(out_path, &output.stdout)
            .with_context(|| format!("SQL dosyası yazılamadı: {}", out_path.display()))?;
        return Ok(format!(
            "MySQL '{}' veritabanı yedeklendi ({:.1} KB)",
            project.mysql.database,
            output.stdout.len() as f64 / 1024.0
        ));
    }

    if project.postgres.enabled {
        let bin_dir = find_postgres_bin_dir()
            .ok_or_else(|| anyhow::anyhow!("pg_dump bulunamadı (Homebrew PostgreSQL gerekli)."))?;
        let pg_dump = bin_dir.join("pg_dump");
        let output = Command::new(pg_dump)
            .args([
                "-h",
                "127.0.0.1",
                "-p",
                &project.postgres.port.to_string(),
                "-U",
                &project.postgres.user,
                &project.postgres.database,
            ])
            .output()
            .context("pg_dump çalıştırılamadı")?;
        if !output.status.success() {
            bail!(
                "PostgreSQL yedeği alınamadı (servisin çalıştığından emin olun): {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        fs::write(out_path, &output.stdout)
            .with_context(|| format!("SQL dosyası yazılamadı: {}", out_path.display()))?;
        return Ok(format!(
            "PostgreSQL '{}' veritabanı yedeklendi ({:.1} KB)",
            project.postgres.database,
            output.stdout.len() as f64 / 1024.0
        ));
    }

    bail!("Bu projede etkin MySQL veya PostgreSQL veritabanı bulunamadı.");
}

pub fn db_import(project: &ProjectConfig, sql_path: &Path) -> Result<String> {
    if !sql_path.is_file() {
        bail!("SQL dosyası bulunamadı: {}", sql_path.display());
    }
    let file = fs::File::open(sql_path)
        .with_context(|| format!("SQL dosyası açılamadı: {}", sql_path.display()))?;

    if project.mysql.enabled {
        let mysql = find_mysql_client()
            .ok_or_else(|| anyhow::anyhow!("mysql istemcisi bulunamadı (Homebrew MySQL gerekli)."))?;
        let dirs = ensure_project_dirs(&project.id)?;
        let sock = dirs.mysql_dir.join("mysql.sock");
        let mut cmd = Command::new(mysql);
        if sock.exists() {
            cmd.arg(format!("--socket={}", sock.display()));
        } else {
            cmd.args(["-h", "127.0.0.1", "-P", &project.mysql.port.to_string()]);
        }
        cmd.args(["-u", "root", &project.mysql.database])
            .stdin(Stdio::from(file));
        let output = cmd.output().context("mysql import çalıştırılamadı")?;
        if !output.status.success() {
            bail!(
                "MySQL içe aktarma başarısız (servisin çalıştığından emin olun): {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return Ok(format!(
            "'{}' MySQL '{}' veritabanına aktarıldı",
            sql_path.file_name().and_then(|s| s.to_str()).unwrap_or("dump.sql"),
            project.mysql.database
        ));
    }

    if project.postgres.enabled {
        let bin_dir = find_postgres_bin_dir()
            .ok_or_else(|| anyhow::anyhow!("psql bulunamadı (Homebrew PostgreSQL gerekli)."))?;
        let psql = bin_dir.join("psql");
        let output = Command::new(psql)
            .args([
                "-h",
                "127.0.0.1",
                "-p",
                &project.postgres.port.to_string(),
                "-U",
                &project.postgres.user,
                "-d",
                &project.postgres.database,
                "-f",
                &sql_path.to_string_lossy(),
            ])
            .output()
            .context("psql import çalıştırılamadı")?;
        if !output.status.success() {
            bail!(
                "PostgreSQL içe aktarma başarısız (servisin çalıştığından emin olun): {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return Ok(format!(
            "'{}' PostgreSQL '{}' veritabanına aktarıldı",
            sql_path.file_name().and_then(|s| s.to_str()).unwrap_or("dump.sql"),
            project.postgres.database
        ));
    }

    bail!("Bu projede etkin MySQL veya PostgreSQL veritabanı bulunamadı.");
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

    add_or_update_project(updated)
}

pub fn read_logs(project_id: &str, service: &str, lines: usize) -> Result<String> {
    let dirs = ensure_project_dirs(project_id)?;
    if service == "all" {
        let mut combined = String::new();
        for svc in ["php", "mysql", "postgres", "redis", "mailpit", "phpmyadmin"] {
            let text = tail_file(&log_file(&dirs.logs_dir, svc), lines / 4 + 10);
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
        for svc in ["php", "mysql", "postgres", "redis", "mailpit", "phpmyadmin"] {
            let _ = fs::write(log_file(&dirs.logs_dir, svc), "");
        }
    } else {
        let _ = fs::write(log_file(&dirs.logs_dir, service), "");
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

        let detected = detect_absolute_php_writable_path(&dir);
        assert_eq!(detected, Some(PathBuf::from("/var/log/writable")));

        // Unsafe path with traversal must be rejected
        fs::write(
            cfg_dir.join("Paths.php"),
            "<?php\npublic string $writableDirectory = '/var/log/../etc';\n",
        )
        .unwrap();
        assert_eq!(detect_absolute_php_writable_path(&dir), None);

        let _ = fs::remove_dir_all(&dir);
    }
}
