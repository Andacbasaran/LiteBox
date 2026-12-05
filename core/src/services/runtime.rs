use crate::config::{
    bind_host, current_ram_profile, ensure_project_dirs, litebox_home, slugify, ProjectConfig,
    WorkerConfig,
};
use crate::detect::{
    detect_mailpit, detect_meilisearch, detect_minio, detect_postgres, detect_redis,
    find_mysql_client, homebrew_prefix, resolve_mysql_binary, resolve_php_binary,
    resolve_postgres_bin_dir,
};
use crate::metrics::{is_port_busy, pid_matches_service_live, read_pid_file};
use super::{
    install_port80_helper, is_port80_helper_installed, log_file, pid_file, spawn_detached,
    stop_service, sync_proxy_routes, tail_file, touch_started_at, verify_started,
};
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

/// Detects hardcoded Linux-container absolute writable paths in standard PHP framework configs
/// (e.g. CodeIgniter 4's `app/Config/Paths.php`: `$writableDirectory = '/var/log/writable';`)
/// so migrated Docker/OrbStack apps don't fail with "WRITEPATH is not set correctly" on macOS.
pub(crate) fn detect_absolute_php_writable_path(project_root: &Path) -> Option<PathBuf> {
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

    let profile = current_ram_profile();
    let (php_workers, opcache_mem, opcache_interned) = match profile {
        "eco" => ("2", "32", "4"),
        "performance" => ("8", "128", "16"),
        _ => ("4", "64", "8"),
    };

    let mut cmd = Command::new(&php_bin);
    cmd.env("PHP_CLI_SERVER_WORKERS", php_workers)
        .arg("-d")
        .arg(format!("memory_limit={}", project.php.memory_limit))
        .arg("-d")
        .arg("opcache.enable=1")
        .arg("-d")
        .arg("opcache.enable_cli=1")
        .arg("-d")
        .arg(format!("opcache.memory_consumption={}", opcache_mem))
        .arg("-d")
        .arg(format!("opcache.interned_strings_buffer={}", opcache_interned))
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
    let profile = current_ram_profile();
    let is_mariadb = mysqld_bin
        .to_string_lossy()
        .to_ascii_lowercase()
        .contains("mariadb");
    let (
        effective_pool,
        log_buf,
        max_conns,
        table_open,
        table_def,
        tmp_tbl,
        temptable_ram,
        thread_cache,
    ) = match profile {
        "eco" => {
            let pool = if project.mysql.buffer_pool_size.eq_ignore_ascii_case("64M") {
                "32M"
            } else {
                project.mysql.buffer_pool_size.as_str()
            };
            (pool, "2M", 32, 128, 256, "16M", "16M", 4)
        }
        "performance" => (
            project.mysql.buffer_pool_size.as_str(),
            "8M",
            100,
            400,
            800,
            "32M",
            "64M",
            8,
        ),
        _ => (
            project.mysql.buffer_pool_size.as_str(),
            "4M",
            50,
            256,
            400,
            "24M",
            "16M",
            4,
        ),
    };
    let mysql8_tuning = if is_mariadb {
        String::new()
    } else {
        format!("mysqlx=0\ntemptable_max_ram={}\n", temptable_ram)
    };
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
         {mysql8_tuning}\
         performance_schema=OFF\n\
         innodb_buffer_pool_size={}\n\
         innodb_log_buffer_size={}\n\
         max_connections={}\n\
         thread_cache_size={}\n\
         table_open_cache={}\n\
         table_definition_cache={}\n\
         tmp_table_size={}\n\
         max_heap_table_size={}\n",
        data_dir.display(),
        sock_path.display(),
        pfile.display(),
        lfile.display(),
        project.mysql.port,
        host,
        effective_pool,
        log_buf,
        max_conns,
        thread_cache,
        table_open,
        table_def,
        tmp_tbl,
        tmp_tbl,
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
    let bin_dir = resolve_postgres_bin_dir(project.postgres.version.as_deref())
        .context("Could not locate PostgreSQL bin directory")?;
    let postgres_bin = bin_dir.join("postgres");
    let initdb_bin = bin_dir.join("initdb");
    let createdb_bin = bin_dir.join("createdb");
    let psql_bin = bin_dir.join("psql");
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

    // Ultra-low-RAM dev tuning (adapts to global ram_profile)
    let profile = current_ram_profile();
    let (work_mem, maint_mem, max_conns, max_workers, max_parallel, autovac_workers) = match profile
    {
        "eco" => ("2MB", "8MB", 20, 2, 1, 1),
        "performance" => ("8MB", "32MB", 50, 4, 2, 2),
        _ => ("4MB", "16MB", 30, 2, 1, 1),
    };
    let pg_conf = dirs.postgres_data.join("postgresql.auto.conf");
    let conf_content = format!(
        "listen_addresses = '127.0.0.1'\n\
         port = {}\n\
         shared_buffers = '{}'\n\
         work_mem = '{}'\n\
         maintenance_work_mem = '{}'\n\
         effective_cache_size = '64MB'\n\
         max_connections = {}\n\
         max_worker_processes = {}\n\
         max_parallel_workers = {}\n\
         autovacuum_max_workers = {}\n\
         unix_socket_directories = '{}'\n",
        project.postgres.port,
        project.postgres.shared_buffers,
        work_mem,
        maint_mem,
        max_conns,
        max_workers,
        max_parallel,
        autovac_workers,
        dirs.postgres_dir.display()
    );
    fs::write(&pg_conf, conf_content)?;

    let mut cmd = Command::new(&postgres_bin);
    cmd.arg("-D").arg(&dirs.postgres_data);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 600, "PostgreSQL")?;

    // Best-effort password sync if configured
    if let Some(ref pw) = project.postgres.password {
        if !pw.is_empty() && psql_bin.exists() {
            let escaped_pw = pw.replace('\'', "''");
            let safe_user: String = project
                .postgres
                .user
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !safe_user.is_empty() {
                let sql = format!("ALTER USER \"{}\" WITH PASSWORD '{}';", safe_user, escaped_pw);
                let _ = Command::new(&psql_bin)
                    .args([
                        "-h",
                        "127.0.0.1",
                        "-p",
                        &project.postgres.port.to_string(),
                        "-U",
                        &project.postgres.user,
                        "-d",
                        "postgres",
                        "-c",
                        &sql,
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }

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

    let (go_mem, go_gc) = match current_ram_profile() {
        "eco" => ("24MiB", "20"),
        "performance" => ("64MiB", "50"),
        _ => ("32MiB", "25"),
    };
    let mut cmd = Command::new(&mp_bin);
    cmd.arg("--smtp")
        .arg(format!("127.0.0.1:{}", project.mailpit.smtp_port))
        .arg("--listen")
        .arg(format!("127.0.0.1:{}", project.mailpit.ui_port))
        .arg("--database")
        .arg(&db_path)
        .env("GOMEMLIMIT", go_mem)
        .env("GOGC", go_gc);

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
        .ok_or_else(|| anyhow::anyhow!("PHP not found. PHP is required for phpMyAdmin (brew install php)."))?;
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
    cmd.arg("-d")
        .arg("memory_limit=64M")
        .arg("-d")
        .arg("opcache.enable=0")
        .arg("-S")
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

pub fn start_minio(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "minio");
    if let Some(pid) = read_pid_file(&pfile) {
        if pid_matches_service_live(pid, "minio") {
            return Ok(pid);
        }
    }

    if is_port_busy(project.minio.port) {
        bail!(
            "Port {} is already in use. Change MinIO API port in project settings.",
            project.minio.port
        );
    }
    if is_port_busy(project.minio.console_port) {
        bail!(
            "Port {} is already in use. Change MinIO Console port in project settings.",
            project.minio.console_port
        );
    }

    let minio_info = detect_minio();
    if !minio_info.installed {
        bail!("MinIO not found. Install it via Homebrew: brew install minio");
    }

    let lfile = log_file(&dirs.logs_dir, "minio");
    let host = bind_host();
    let api_addr = format!("{}:{}", host, project.minio.port);
    let console_addr = format!("{}:{}", host, project.minio.console_port);

    let (go_mem, go_gc) = match current_ram_profile() {
        "eco" => ("48MiB", "20"),
        "performance" => ("128MiB", "50"),
        _ => ("64MiB", "25"),
    };
    let mut cmd = Command::new(&minio_info.path);
    cmd.args([
        "server",
        "--address",
        &api_addr,
        "--console-address",
        &console_addr,
    ])
    .arg(&dirs.minio_dir)
    .env("MINIO_ROOT_USER", &project.minio.access_key)
    .env("MINIO_ROOT_PASSWORD", &project.minio.secret_key)
    .env("GOMEMLIMIT", go_mem)
    .env("GOGC", go_gc);

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 300, "MinIO")?;
    Ok(pid)
}

pub fn start_meilisearch(project: &ProjectConfig) -> Result<u32> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "meilisearch");
    if let Some(pid) = read_pid_file(&pfile) {
        if pid_matches_service_live(pid, "meilisearch") {
            return Ok(pid);
        }
    }

    if is_port_busy(project.meilisearch.port) {
        bail!(
            "Port {} is already in use. Change Meilisearch port in project settings.",
            project.meilisearch.port
        );
    }

    let ms_info = detect_meilisearch();
    if !ms_info.installed {
        bail!("Meilisearch not found. Install it via Homebrew: brew install meilisearch");
    }

    let lfile = log_file(&dirs.logs_dir, "meilisearch");
    let addr = format!("{}:{}", bind_host(), project.meilisearch.port);
    let db_path = dirs.meilisearch_dir.join("data.ms");

    let (max_idx_mem, max_idx_threads) = match current_ram_profile() {
        "eco" => ("48MiB", "1"),
        "performance" => ("128MiB", "2"),
        _ => ("64MiB", "2"),
    };
    let mut cmd = Command::new(&ms_info.path);
    cmd.arg("--http-addr")
        .arg(&addr)
        .arg("--db-path")
        .arg(&db_path)
        .arg("--max-indexing-memory")
        .arg(max_idx_mem)
        .arg("--max-indexing-threads")
        .arg(max_idx_threads)
        .arg("--no-analytics");
    if let Some(ref key) = project.meilisearch.master_key {
        if !key.trim().is_empty() {
            cmd.arg("--master-key").arg(key.trim());
        }
    }

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;
    touch_started_at(&dirs.pids_dir);
    verify_started(pid, &lfile, 300, "Meilisearch")?;
    Ok(pid)
}

pub(crate) fn worker_slug(name: &str) -> String {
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

