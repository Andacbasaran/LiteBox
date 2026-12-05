use crate::config::{
    add_or_update_project, bind_host, collect_registered_ports, ensure_project_dirs,
    find_free_port, generate_env_snippet, litebox_home, load_registry, project_dirs_readonly,
    routes_path, slugify, ProjectConfig, WorkerConfig,
};
use crate::detect::{
    detect_mailpit, detect_postgres, detect_redis, find_mysql_client, find_mysqldump,
    find_postgres_bin_dir, homebrew_prefix, resolve_mysql_binary, resolve_php_binary,
};
use crate::metrics::{
    dir_size_mb_cached, is_pid_alive, is_port_busy, pid_matches_service_live, port_owner,
    read_pid_file, HostVmUsage, ProcessMetrics, ProcessSnapshot,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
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

fn tail_file(path: &Path, max_lines: usize) -> String {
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

fn spawn_detached(mut cmd: Command, log_path: &Path) -> Result<u32> {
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

pub fn is_port80_helper_outdated() -> bool {
    let Ok(plist) = fs::read_to_string(PORT80_PLIST) else {
        return false;
    };
    !plist.contains("--routes")
}

pub fn sync_proxy_routes() -> Result<()> {
    let reg = load_registry().unwrap_or_default();
    let mut routes: HashMap<String, String> = HashMap::new();
    for p in &reg.projects {
        if !p.php.enabled {
            continue;
        }
        if let Some(ref domain) = p.domain {
            let clean = domain.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                let target_port = if p.php.port < 1024 {
                    18000u16.saturating_add(p.php.port)
                } else {
                    p.php.port
                };
                routes.insert(clean, format!("127.0.0.1:{}", target_port));
            }
        }
    }
    let path = routes_path()?;
    let json = serde_json::to_string_pretty(&routes)?;
    fs::write(&path, json)?;
    Ok(())
}

pub fn sync_hosts_file() -> Result<Vec<String>> {
    let reg = load_registry()?;
    let mut domains: Vec<String> = reg
        .projects
        .iter()
        .filter_map(|p| p.domain.as_ref())
        .map(|d| d.trim().to_ascii_lowercase())
        .filter(|d| !d.is_empty())
        .collect();
    domains.sort();
    domains.dedup();

    let hosts_path = Path::new("/etc/hosts");
    let existing = fs::read_to_string(hosts_path).unwrap_or_default();
    let begin_marker = "# >>> LiteBox Managed Hosts";
    let end_marker = "# <<< LiteBox Managed Hosts";

    let mut kept_lines: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in existing.lines() {
        if line.trim() == begin_marker {
            inside = true;
            continue;
        }
        if line.trim() == end_marker {
            inside = false;
            continue;
        }
        if !inside {
            kept_lines.push(line);
        }
    }

    let mut next_content = kept_lines.join("\n").trim_end().to_string();
    next_content.push('\n');
    if !domains.is_empty() {
        next_content.push('\n');
        next_content.push_str(begin_marker);
        next_content.push('\n');
        for d in &domains {
            next_content.push_str(&format!("127.0.0.1 {}\n", d));
        }
        next_content.push_str(end_marker);
        next_content.push('\n');
    }

    if existing == next_content {
        return Ok(domains);
    }

    let tmp_hosts = litebox_home()?.join("hosts.tmp");
    fs::write(&tmp_hosts, &next_content)?;
    let sh_cmd = format!(
        "cp '{}' /etc/hosts && chmod 644 /etc/hosts && dscacheutil -flushcache",
        tmp_hosts.display().to_string().replace('\'', "'\\''")
    );
    let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{}\" with administrator privileges", escaped),
        ])
        .output()
        .context("/etc/hosts güncellenemedi")?;
    let _ = fs::remove_file(&tmp_hosts);
    if !osa.status.success() {
        bail!(
            "/etc/hosts güncellenemedi: {}",
            String::from_utf8_lossy(&osa.stderr)
        );
    }
    Ok(domains)
}

pub fn install_port80_helper() -> Result<()> {
    let self_bin = std::env::current_exe().context("Could not locate litebox binary")?;
    let routes_file = routes_path()?;
    let _ = sync_proxy_routes();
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
        <string>--routes</string>
        <string>{1}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
</dict>
</plist>
"#,
        PORT80_HELPER_BIN,
        routes_file.display()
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
        if pid_matches_service_live(pid, "php") {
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
    let host = bind_host();
    let addr = if needs_proxy {
        format!("127.0.0.1:{}", php_port)
    } else {
        format!("{}:{}", host, php_port)
    };

    let mut cmd = Command::new(&php_bin);
    cmd.env("PHP_CLI_SERVER_WORKERS", "8")
        .arg("-d")
        .arg(format!("memory_limit={}", project.php.memory_limit))
        .arg("-d")
        .arg("opcache.enable=1")
        .arg("-d")
        .arg("opcache.enable_cli=1")
        .arg("-d")
        .arg("opcache.validate_timestamps=1")
        .arg("-d")
        .arg("opcache.revalidate_freq=0")
        .arg("-d")
        .arg("display_errors=On")
        .arg("-d")
        .arg("log_errors=On")
        .arg("-d")
        .arg(format!("error_log={}", lfile.display()))
        .arg("-d")
        .arg("upload_max_filesize=64M")
        .arg("-d")
        .arg("post_max_size=64M");

    if project.php.xdebug {
        cmd.arg("-d")
            .arg("xdebug.mode=debug")
            .arg("-d")
            .arg("xdebug.start_with_request=yes");
    } else {
        cmd.arg("-d").arg("xdebug.mode=off");
    }

    if let Some(ref custom_ini) = project.php.custom_ini {
        for line in custom_ini.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with(';')
                || trimmed.starts_with('#')
                || !trimmed.contains('=')
            {
                continue;
            }
            cmd.arg("-d").arg(trimmed);
        }
    }

    cmd.arg("-S").arg(&addr).arg("-t").arg(&docroot);
    if use_router {
        cmd.arg(&router_path);
    }
    cmd.current_dir(&root);
    let pid = spawn_detached(cmd, &lfile)?;

    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 350, "PHP")?;
    let _ = sync_proxy_routes();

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

fn extract_http_host(buf: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(buf).ok()?;
    for line in text.lines() {
        if line.is_empty() {
            break;
        }
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("host") {
                let host = val.trim().split(':').next().unwrap_or("").trim();
                if !host.is_empty() {
                    return Some(host.to_ascii_lowercase());
                }
            }
        }
    }
    None
}

struct RouteCache {
    mtime: Option<SystemTime>,
    routes: HashMap<String, String>,
}

fn resolve_cached_route(
    cache: &Mutex<RouteCache>,
    routes_file: Option<&Path>,
    host: &str,
) -> Option<String> {
    let path = routes_file?;
    let current_mtime = fs::metadata(path).and_then(|m| m.modified()).ok();
    let mut guard = cache.lock().ok()?;
    if guard.mtime != current_mtime {
        guard.routes = fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<HashMap<String, String>>(&s).ok())
            .unwrap_or_default();
        guard.mtime = current_mtime;
    }
    guard.routes.get(host).cloned()
}

/// Lightweight zero-dependency Host-aware TCP/HTTP reverse proxy used to expose unprivileged PHP
/// servers on port < 1024 AND route multiple `.test` project domains over Port 80 without
/// triggering macOS TCC "Operation not permitted" errors on ~/Desktop or ~/Documents.
pub fn run_tcp_proxy(listen: &str, target: &str, routes_file: Option<&str>) -> Result<()> {
    let listener = std::net::TcpListener::bind(listen)
        .with_context(|| format!("Failed to bind proxy on {}", listen))?;
    let target_owned = target.to_string();
    let routes_path_owned = routes_file.map(PathBuf::from);
    let route_cache = Arc::new(Mutex::new(RouteCache {
        mtime: None,
        routes: HashMap::new(),
    }));
    for mut stream in listener.incoming().flatten() {
        let default_tgt = target_owned.clone();
        let rpath = routes_path_owned.clone();
        let cache = Arc::clone(&route_cache);
        thread::spawn(move || {
            let mut initial_buf = [0u8; 4096];
            let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
            let n = stream.read(&mut initial_buf).unwrap_or(0);
            let _ = stream.set_read_timeout(None);

            let mut resolved_tgt = default_tgt;
            if n > 0 {
                if let Some(host) = extract_http_host(&initial_buf[..n]) {
                    if let Some(mapped) = resolve_cached_route(&cache, rpath.as_deref(), &host) {
                        resolved_tgt = mapped;
                    }
                }
            }

            let Ok(mut upstream) = std::net::TcpStream::connect(&resolved_tgt) else {
                return;
            };
            if n > 0 && upstream.write_all(&initial_buf[..n]).is_err() {
                return;
            }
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
        if pid_matches_service_live(pid, "mysql") {
            return Ok(pid);
        }
    }

    if is_port_busy(project.mysql.port) {
        bail!(
            "Port {} is already in use. Change MySQL port in project settings or stop the conflicting process.",
            project.mysql.port
        );
    }

    let mysqld_bin = resolve_mysql_binary(project.mysql.version.as_deref()).ok_or_else(|| {
        anyhow::anyhow!("MySQL is not installed. Install it via Homebrew (brew install mysql).")
    })?;
    let lfile = log_file(&dirs.logs_dir, "mysql");
    let sock_path = dirs.mysql_dir.join("mysql.sock");
    let my_cnf = dirs.mysql_dir.join("my.cnf");
    let data_dir = project
        .mysql
        .datadir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs.mysql_data.clone());
    fs::create_dir_all(&data_dir)?;

    let initialized =
        data_dir.join("mysql").exists() || data_dir.join("ibdata1").exists();
    if !initialized {
        let init_out = Command::new(&mysqld_bin)
            .arg("--initialize-insecure")
            .arg(format!("--datadir={}", data_dir.display()))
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

    let host = bind_host();
    let cnf_content = format!(
        "[mysqld]\n\
         datadir={}\n\
         socket={}\n\
         pid-file={}\n\
         log-error={}\n\
         port={}\n\
         bind-address={}\n\
         skip-name-resolve\n\
         sql_mode=NO_ENGINE_SUBSTITUTION\n\
         skip-log-bin\n\
         innodb_flush_log_at_trx_commit=2\n\
         mysqlx=0\n\
         performance_schema=OFF\n\
         innodb_buffer_pool_size={}\n\
         innodb_log_buffer_size=4M\n\
         max_connections=100\n\
         table_open_cache=256\n\
         tmp_table_size=32M\n\
         max_heap_table_size=32M\n",
        data_dir.display(),
        sock_path.display(),
        pfile.display(),
        lfile.display(),
        project.mysql.port,
        host,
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
        if pid_matches_service_live(pid, "postgres") {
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
        if pid_matches_service_live(pid, "redis") {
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

    let host = bind_host();
    let protected_mode = if host == "127.0.0.1" { "yes" } else { "no" };
    let conf_content = format!(
        "bind {}\n\
         protected-mode {}\n\
         port {}\n\
         dir {}\n\
         dbfilename dump.rdb\n\
         save 300 10\n\
         maxmemory {}\n\
         maxmemory-policy allkeys-lru\n\
         logfile \"{}\"\n\
         daemonize no\n",
        host,
        protected_mode,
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
        if pid_matches_service_live(pid, "mailpit") {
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

    // Dynamic env-aware config.inc.php so each project connects to its own MySQL port & credentials
    let cfg_php = r#"<?php
$cfg['blowfish_secret'] = 'litebox0123456789abcdef0123456789';
$i = 1;
$cfg['Servers'][$i]['auth_type'] = 'config';
$cfg['Servers'][$i]['host'] = getenv('LITEBOX_PMA_SOCKET') ? 'localhost' : (getenv('LITEBOX_PMA_HOST') ?: '127.0.0.1');
$cfg['Servers'][$i]['socket'] = getenv('LITEBOX_PMA_SOCKET') ?: '';
$cfg['Servers'][$i]['port'] = getenv('LITEBOX_PMA_PORT') ?: '3306';
$cfg['Servers'][$i]['user'] = getenv('LITEBOX_PMA_USER') ?: 'root';
$cfg['Servers'][$i]['password'] = getenv('LITEBOX_PMA_PASSWORD') !== false ? getenv('LITEBOX_PMA_PASSWORD') : '';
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
        if pid_matches_service_live(pid, "phpmyadmin") {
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
    let pma_password = project.mysql.root_password.as_deref().unwrap_or("");
    let mut cmd = Command::new(&php_bin);
    cmd.arg("-S")
        .arg(&addr)
        .arg("-t")
        .arg(&pma_dir)
        .env("LITEBOX_PMA_HOST", "127.0.0.1")
        .env("LITEBOX_PMA_PORT", mysql_port.to_string())
        .env("LITEBOX_PMA_SOCKET", if project.mysql.enabled { mysql_sock.to_string_lossy().to_string() } else { String::new() })
        .env("LITEBOX_PMA_USER", "root")
        .env("LITEBOX_PMA_PASSWORD", pma_password)
        .env("LITEBOX_PMA_TMP", &tmp_dir);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 250, "phpMyAdmin")?;
    Ok(pid)
}

fn worker_slug(name: &str) -> String {
    format!("worker_{}", slugify(name))
}

pub fn start_worker(project: &ProjectConfig, worker: &WorkerConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let slug = worker_slug(&worker.name);
    let pfile = pid_file(&dirs.pids_dir, &slug);
    if let Some(pid) = read_pid_file(&pfile) {
        if pid_matches_service_live(pid, &slug) {
            return Ok(pid);
        }
    }

    let lfile = log_file(&dirs.logs_dir, &slug);
    let prefix = homebrew_prefix();
    let existing_path = std::env::var("PATH").unwrap_or_default();
    let path_env = format!(
        "{}/bin:{}/sbin:/usr/local/bin:/usr/bin:/bin:{}",
        prefix.display(),
        prefix.display(),
        existing_path
    );

    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-lc")
        .arg(&worker.command)
        .current_dir(&project.path)
        .env("PATH", path_env);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 250, &format!("Worker '{}'", worker.name))?;
    Ok(pid)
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
        other => bail!(
            "Unknown service '{}'. Expected php, mysql, postgres, redis, mailpit, phpmyadmin, or worker:<name>.",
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

fn stream_dump_to_file(mut cmd: Command, out_path: &Path, label: &str) -> Result<u64> {
    let is_gzip = out_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("gz"))
        .unwrap_or(false);

    let out_file = File::create(out_path)
        .with_context(|| format!("SQL dosyası oluşturulamadı: {}", out_path.display()))?;

    if is_gzip {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut dump_child = cmd
            .spawn()
            .with_context(|| format!("{} çalıştırılamadı", label))?;
        let dump_stdout = dump_child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("{} stdout açılamadı", label))?;
        let gzip_child = Command::new("/usr/bin/gzip")
            .arg("-c")
            .stdin(Stdio::from(dump_stdout))
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::piped())
            .spawn()
            .context("gzip çalıştırılamadı")?;

        let dump_out = dump_child.wait_with_output()?;
        let gzip_out = gzip_child.wait_with_output()?;
        if !dump_out.status.success() {
            let _ = fs::remove_file(out_path);
            bail!(
                "{} yedeği alınamadı (servisin çalıştığından emin olun): {}",
                label,
                String::from_utf8_lossy(&dump_out.stderr)
            );
        }
        if !gzip_out.status.success() {
            let _ = fs::remove_file(out_path);
            bail!(
                "gzip sıkıştırması başarısız: {}",
                String::from_utf8_lossy(&gzip_out.stderr)
            );
        }
    } else {
        cmd.stdout(Stdio::from(out_file)).stderr(Stdio::piped());
        let out = cmd
            .output()
            .with_context(|| format!("{} çalıştırılamadı", label))?;
        if !out.status.success() {
            let _ = fs::remove_file(out_path);
            bail!(
                "{} yedeği alınamadı (servisin çalıştığından emin olun): {}",
                label,
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    Ok(fs::metadata(out_path).map(|m| m.len()).unwrap_or(0))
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
        if let Some(ref pw) = project.mysql.root_password {
            if !pw.is_empty() {
                cmd.env("MYSQL_PWD", pw);
            }
        }
        let bytes = stream_dump_to_file(cmd, out_path, "MySQL")?;
        return Ok(format!(
            "MySQL '{}' veritabanı yedeklendi ({:.1} KB)",
            project.mysql.database,
            bytes as f64 / 1024.0
        ));
    }

    if project.postgres.enabled {
        let bin_dir = find_postgres_bin_dir()
            .ok_or_else(|| anyhow::anyhow!("pg_dump bulunamadı (Homebrew PostgreSQL gerekli)."))?;
        let pg_dump = bin_dir.join("pg_dump");
        let mut cmd = Command::new(pg_dump);
        cmd.args([
            "-h",
            "127.0.0.1",
            "-p",
            &project.postgres.port.to_string(),
            "-U",
            &project.postgres.user,
            &project.postgres.database,
        ]);
        let bytes = stream_dump_to_file(cmd, out_path, "PostgreSQL")?;
        return Ok(format!(
            "PostgreSQL '{}' veritabanı yedeklendi ({:.1} KB)",
            project.postgres.database,
            bytes as f64 / 1024.0
        ));
    }

    bail!("Bu projede etkin MySQL veya PostgreSQL veritabanı bulunamadı.");
}

fn stream_import_from_file(mut cmd: Command, sql_path: &Path, label: &str) -> Result<()> {
    let is_gzip = sql_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("gz"))
        .unwrap_or(false);

    if is_gzip {
        let mut gunzip = Command::new("/usr/bin/gzip")
            .arg("-dc")
            .arg(sql_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("gzip açılamadı")?;
        let gunzip_out = gunzip
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("gzip stdout açılamadı"))?;
        let import_out = cmd
            .stdin(Stdio::from(gunzip_out))
            .output()
            .with_context(|| format!("{} import çalıştırılamadı", label))?;
        let gz_res = gunzip.wait_with_output()?;
        if !gz_res.status.success() {
            bail!(
                "Gzip dosyası okunamadı: {}",
                String::from_utf8_lossy(&gz_res.stderr)
            );
        }
        if !import_out.status.success() {
            bail!(
                "{} içe aktarma başarısız (servisin çalıştığından emin olun): {}",
                label,
                String::from_utf8_lossy(&import_out.stderr)
            );
        }
    } else {
        let file = File::open(sql_path)
            .with_context(|| format!("SQL dosyası açılamadı: {}", sql_path.display()))?;
        let output = cmd
            .stdin(Stdio::from(file))
            .output()
            .with_context(|| format!("{} import çalıştırılamadı", label))?;
        if !output.status.success() {
            bail!(
                "{} içe aktarma başarısız (servisin çalıştığından emin olun): {}",
                label,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
    Ok(())
}

pub fn db_import(project: &ProjectConfig, sql_path: &Path) -> Result<String> {
    if !sql_path.is_file() {
        bail!("SQL dosyası bulunamadı: {}", sql_path.display());
    }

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
        cmd.args(["-u", "root", &project.mysql.database]);
        if let Some(ref pw) = project.mysql.root_password {
            if !pw.is_empty() {
                cmd.env("MYSQL_PWD", pw);
            }
        }
        stream_import_from_file(cmd, sql_path, "MySQL")?;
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
        let mut cmd = Command::new(psql);
        cmd.args([
            "-h",
            "127.0.0.1",
            "-p",
            &project.postgres.port.to_string(),
            "-U",
            &project.postgres.user,
            "-d",
            &project.postgres.database,
        ]);
        stream_import_from_file(cmd, sql_path, "PostgreSQL")?;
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
        for svc in ["php", "mysql", "postgres", "redis", "mailpit", "phpmyadmin"] {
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

    #[test]
    fn test_extract_http_host_strips_port_and_lowercases() {
        let req = b"GET / HTTP/1.1\r\nHost: Shop.TEST:80\r\nUser-Agent: curl\r\n\r\n";
        assert_eq!(extract_http_host(req), Some("shop.test".to_string()));

        let req_no_port = b"GET /api HTTP/1.1\r\nhost: api.local.test\r\n\r\n";
        assert_eq!(extract_http_host(req_no_port), Some("api.local.test".to_string()));

        let req_missing = b"GET / HTTP/1.1\r\nAccept: */*\r\n\r\n";
        assert_eq!(extract_http_host(req_missing), None);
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
