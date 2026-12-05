use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhpConfig {
    pub enabled: bool,
    pub version: String, // "auto", "8.4", "8.3", etc.
    pub port: u16,
    #[serde(default = "default_php_memory")]
    pub memory_limit: String,
    #[serde(default)]
    pub docroot: Option<String>,
    #[serde(default)]
    pub xdebug: bool,
    #[serde(default)]
    pub custom_ini: Option<String>,
}

fn default_php_memory() -> String {
    "128M".to_string()
}

impl Default for PhpConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            version: "auto".to_string(),
            port: 8000,
            memory_limit: default_php_memory(),
            docroot: None,
            xdebug: false,
            custom_ini: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MysqlConfig {
    pub enabled: bool,
    pub port: u16,
    #[serde(default = "default_mysql_buffer_pool")]
    pub buffer_pool_size: String,
    #[serde(default = "default_db_name")]
    pub database: String,
    #[serde(default)]
    pub datadir: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub root_password: Option<String>,
}

fn default_mysql_buffer_pool() -> String {
    "64M".to_string()
}

fn default_db_name() -> String {
    "app".to_string()
}

impl Default for MysqlConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            port: 3306,
            buffer_pool_size: default_mysql_buffer_pool(),
            database: default_db_name(),
            datadir: None,
            version: None,
            root_password: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostgresConfig {
    pub enabled: bool,
    pub port: u16,
    #[serde(default = "default_pg_shared_buffers")]
    pub shared_buffers: String,
    #[serde(default = "default_db_name")]
    pub database: String,
    #[serde(default = "default_pg_user")]
    pub user: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

fn default_pg_shared_buffers() -> String {
    "32MB".to_string()
}

fn default_pg_user() -> String {
    "postgres".to_string()
}

impl Default for PostgresConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 5432,
            shared_buffers: default_pg_shared_buffers(),
            database: default_db_name(),
            user: default_pg_user(),
            version: None,
            password: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedisConfig {
    pub enabled: bool,
    pub port: u16,
    #[serde(default = "default_redis_maxmemory")]
    pub maxmemory: String,
}

fn default_redis_maxmemory() -> String {
    "32mb".to_string()
}

impl Default for RedisConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 6379,
            maxmemory: default_redis_maxmemory(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailpitConfig {
    pub enabled: bool,
    pub smtp_port: u16,
    pub ui_port: u16,
}

impl Default for MailpitConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            smtp_port: 1025,
            ui_port: 8025,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhpMyAdminConfig {
    pub enabled: bool,
    pub port: u16,
}

impl Default for PhpMyAdminConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 8080,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinioConfig {
    pub enabled: bool,
    pub port: u16,
    #[serde(default = "default_minio_console_port")]
    pub console_port: u16,
    #[serde(default = "default_minio_access_key")]
    pub access_key: String,
    #[serde(default = "default_minio_secret_key")]
    pub secret_key: String,
}

fn default_minio_console_port() -> u16 {
    9001
}

fn default_minio_access_key() -> String {
    "minioadmin".to_string()
}

fn default_minio_secret_key() -> String {
    "minioadmin".to_string()
}

impl Default for MinioConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 9000,
            console_port: default_minio_console_port(),
            access_key: default_minio_access_key(),
            secret_key: default_minio_secret_key(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeilisearchConfig {
    pub enabled: bool,
    pub port: u16,
    #[serde(default)]
    pub master_key: Option<String>,
}

impl Default for MeilisearchConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 7700,
            master_key: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerConfig {
    pub name: String,
    pub command: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub domain: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_ram_profile() -> String {
    "balanced".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalSettings {
    /// Defaults to false (127.0.0.1) so unauthenticated dev databases/services are never
    /// accidentally exposed on public Wi-Fi. Users can opt-in to 0.0.0.0 LAN access in Settings.
    #[serde(default)]
    pub allow_lan_access: bool,
    /// Global memory profile: "eco", "balanced" (default), or "performance".
    #[serde(default = "default_ram_profile")]
    pub ram_profile: String,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            allow_lan_access: false,
            ram_profile: default_ram_profile(),
        }
    }
}

pub fn normalize_ram_profile(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "eco" | "low" | "ultra-low" => "eco",
        "performance" | "perf" | "high" => "performance",
        _ => "balanced",
    }
}

pub fn current_ram_profile() -> &'static str {
    normalize_ram_profile(&load_settings().ram_profile)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub auto_sleep_minutes: u32, // 0 = disabled
    #[serde(default)]
    pub php: PhpConfig,
    #[serde(default)]
    pub mysql: MysqlConfig,
    #[serde(default)]
    pub postgres: PostgresConfig,
    #[serde(default)]
    pub redis: RedisConfig,
    #[serde(default)]
    pub mailpit: MailpitConfig,
    #[serde(default)]
    pub phpmyadmin: PhpMyAdminConfig,
    #[serde(default)]
    pub minio: MinioConfig,
    #[serde(default)]
    pub meilisearch: MeilisearchConfig,
    #[serde(default)]
    pub workers: Vec<WorkerConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Registry {
    pub projects: Vec<ProjectConfig>,
}

pub fn litebox_home() -> Result<PathBuf> {
    let home = dirs::home_dir().context("Could not determine home directory")?;
    let dir = home.join(".litebox");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn registry_path() -> Result<PathBuf> {
    Ok(litebox_home()?.join("registry.json"))
}

pub fn settings_path() -> Result<PathBuf> {
    Ok(litebox_home()?.join("settings.json"))
}

pub fn routes_path() -> Result<PathBuf> {
    Ok(litebox_home()?.join("routes.json"))
}

pub fn load_settings() -> GlobalSettings {
    let Ok(path) = settings_path() else {
        return GlobalSettings::default();
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn atomic_write(path: &Path, content: &str) -> Result<()> {
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, content)
        .with_context(|| format!("Failed to write temp file {}", tmp.display()))?;
    fs::rename(&tmp, path)
        .with_context(|| format!("Failed to commit {}", path.display()))?;
    Ok(())
}

pub fn save_settings(settings: &GlobalSettings) -> Result<()> {
    let path = settings_path()?;
    let json = serde_json::to_string_pretty(settings)?;
    atomic_write(&path, &json)?;
    Ok(())
}

pub fn bind_host() -> &'static str {
    if load_settings().allow_lan_access {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    }
}

pub fn normalize_domain(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .to_ascii_lowercase()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        .collect();
    let trimmed = cleaned.trim_matches('.').trim_matches('-').to_string();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains('.') {
        Some(trimmed)
    } else {
        Some(format!("{}.test", trimmed))
    }
}

pub fn project_data_dir(project_id: &str) -> Result<PathBuf> {
    let dir = litebox_home()?.join("projects").join(project_id);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn project_dirs_readonly(project_id: &str) -> Result<ProjectDirs> {
    let home = dirs::home_dir().context("Could not determine home directory")?;
    let base = home.join(".litebox").join("projects").join(project_id);
    let mysql_dir = base.join("mysql");
    let mysql_data = mysql_dir.join("data");
    let postgres_dir = base.join("postgres");
    let postgres_data = postgres_dir.join("data");
    let redis_dir = base.join("redis");
    let php_dir = base.join("php");
    let mailpit_dir = base.join("mailpit");
    let phpmyadmin_dir = base.join("phpmyadmin");
    let minio_dir = base.join("minio");
    let meilisearch_dir = base.join("meilisearch");
    let snapshots_dir = base.join("snapshots");
    let logs_dir = base.join("logs");
    let pids_dir = base.join("pids");

    Ok(ProjectDirs {
        base,
        mysql_dir,
        mysql_data,
        postgres_dir,
        postgres_data,
        redis_dir,
        php_dir,
        mailpit_dir,
        phpmyadmin_dir,
        minio_dir,
        meilisearch_dir,
        snapshots_dir,
        logs_dir,
        pids_dir,
    })
}

pub fn ensure_project_dirs(project_id: &str) -> Result<ProjectDirs> {
    let base = project_data_dir(project_id)?;
    let mysql_dir = base.join("mysql");
    let mysql_data = mysql_dir.join("data");
    let postgres_dir = base.join("postgres");
    let postgres_data = postgres_dir.join("data");
    let redis_dir = base.join("redis");
    let php_dir = base.join("php");
    let mailpit_dir = base.join("mailpit");
    let phpmyadmin_dir = base.join("phpmyadmin");
    let minio_dir = base.join("minio");
    let meilisearch_dir = base.join("meilisearch");
    let snapshots_dir = base.join("snapshots");
    let logs_dir = base.join("logs");
    let pids_dir = base.join("pids");

    for d in [
        &mysql_dir,
        &mysql_data,
        &postgres_dir,
        &postgres_data,
        &redis_dir,
        &php_dir,
        &mailpit_dir,
        &phpmyadmin_dir,
        &minio_dir,
        &meilisearch_dir,
        &snapshots_dir,
        &logs_dir,
        &pids_dir,
    ] {
        fs::create_dir_all(d)?;
    }

    Ok(ProjectDirs {
        base,
        mysql_dir,
        mysql_data,
        postgres_dir,
        postgres_data,
        redis_dir,
        php_dir,
        mailpit_dir,
        phpmyadmin_dir,
        minio_dir,
        meilisearch_dir,
        snapshots_dir,
        logs_dir,
        pids_dir,
    })
}

#[derive(Debug, Clone)]
pub struct ProjectDirs {
    pub base: PathBuf,
    pub mysql_dir: PathBuf,
    pub mysql_data: PathBuf,
    pub postgres_dir: PathBuf,
    pub postgres_data: PathBuf,
    pub redis_dir: PathBuf,
    pub php_dir: PathBuf,
    pub mailpit_dir: PathBuf,
    pub phpmyadmin_dir: PathBuf,
    pub minio_dir: PathBuf,
    pub meilisearch_dir: PathBuf,
    pub snapshots_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub pids_dir: PathBuf,
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "project".to_string()
    } else {
        trimmed
    }
}

pub fn load_registry() -> Result<Registry> {
    let path = registry_path()?;
    if !path.exists() {
        return Ok(Registry::default());
    }
    let raw = fs::read_to_string(&path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let reg: Registry = serde_json::from_str(&raw)
        .with_context(|| format!("Failed to parse {}", path.display()))?;
    Ok(reg)
}

pub fn save_registry(reg: &Registry) -> Result<()> {
    let path = registry_path()?;
    let json = serde_json::to_string_pretty(reg)?;
    atomic_write(&path, &json)?;
    Ok(())
}

pub fn write_project_toml(project: &ProjectConfig) -> Result<()> {
    // Keep user's project directory 100% clean (no untracked files in git).
    // Store the human-readable TOML copy inside ~/.litebox/projects/<id>/config.toml.
    let data_dir = project_data_dir(&project.id)?;
    let toml_path = data_dir.join("config.toml");
    let content = toml::to_string_pretty(project)?;
    let _ = fs::write(toml_path, content);
    Ok(())
}

pub fn find_project<'a>(reg: &'a Registry, id_or_name: &str) -> Result<&'a ProjectConfig> {
    reg.projects
        .iter()
        .find(|p| p.id == id_or_name || p.name.eq_ignore_ascii_case(id_or_name))
        .ok_or_else(|| anyhow::anyhow!("Project '{}' not found", id_or_name))
}

pub fn add_or_update_project(mut project: ProjectConfig) -> Result<ProjectConfig> {
    if project.id.trim().is_empty() {
        project.id = slugify(&project.name);
    }
    let p = Path::new(&project.path);
    if !p.exists() {
        bail!("Project path does not exist: {}", project.path);
    }

    let mut reg = load_registry()?;
    if let Some(existing) = reg.projects.iter_mut().find(|x| x.id == project.id) {
        *existing = project.clone();
    } else {
        reg.projects.push(project.clone());
    }
    save_registry(&reg)?;
    ensure_project_dirs(&project.id)?;
    write_project_toml(&project)?;
    Ok(project)
}

pub fn remove_project(id: &str, delete_data: bool) -> Result<()> {
    let mut reg = load_registry()?;
    let before = reg.projects.len();
    reg.projects.retain(|p| p.id != id);
    if reg.projects.len() == before {
        bail!("Project '{}' not found", id);
    }
    save_registry(&reg)?;

    if delete_data {
        let data_dir = litebox_home()?.join("projects").join(id);
        if data_dir.exists() {
            fs::remove_dir_all(&data_dir)?;
        }
    }
    Ok(())
}

pub fn collect_registered_ports(reg: &Registry, exclude_id: Option<&str>) -> HashSet<u16> {
    let mut ports = HashSet::new();
    for p in &reg.projects {
        if exclude_id == Some(p.id.as_str()) {
            continue;
        }
        if p.php.enabled {
            ports.insert(p.php.port);
        }
        if p.mysql.enabled {
            ports.insert(p.mysql.port);
        }
        if p.postgres.enabled {
            ports.insert(p.postgres.port);
        }
        if p.redis.enabled {
            ports.insert(p.redis.port);
        }
        if p.mailpit.enabled {
            ports.insert(p.mailpit.smtp_port);
            ports.insert(p.mailpit.ui_port);
        }
        if p.phpmyadmin.enabled {
            ports.insert(p.phpmyadmin.port);
        }
        if p.minio.enabled {
            ports.insert(p.minio.port);
            ports.insert(p.minio.console_port);
        }
        if p.meilisearch.enabled {
            ports.insert(p.meilisearch.port);
        }
    }
    ports
}

pub fn find_free_port(preferred: u16, reserved: &HashSet<u16>) -> u16 {
    let mut port = preferred;
    for _ in 0..200 {
        if !reserved.contains(&port) && TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
        port = port.saturating_add(1);
    }
    preferred
}

pub fn generate_env_snippet(project: &ProjectConfig) -> String {
    let mut lines = Vec::new();
    lines.push(format!("# LiteBox .env for {}", project.name));
    if project.php.enabled {
        if let Some(ref domain) = project.domain {
            if !domain.trim().is_empty() {
                lines.push(format!("APP_URL=http://{}", domain.trim()));
            } else {
                lines.push(format!("APP_URL=http://127.0.0.1:{}", project.php.port));
            }
        } else {
            lines.push(format!("APP_URL=http://127.0.0.1:{}", project.php.port));
        }
    }
    if project.mysql.enabled {
        lines.push("DB_CONNECTION=mysql".to_string());
        lines.push("DB_HOST=127.0.0.1".to_string());
        lines.push(format!("DB_PORT={}", project.mysql.port));
        lines.push(format!("DB_DATABASE={}", project.mysql.database));
        lines.push("DB_USERNAME=root".to_string());
        lines.push("DB_PASSWORD=".to_string());
    } else if project.postgres.enabled {
        lines.push("DB_CONNECTION=pgsql".to_string());
        lines.push("DB_HOST=127.0.0.1".to_string());
        lines.push(format!("DB_PORT={}", project.postgres.port));
        lines.push(format!("DB_DATABASE={}", project.postgres.database));
        lines.push(format!("DB_USERNAME={}", project.postgres.user));
        lines.push("DB_PASSWORD=".to_string());
    }
    if project.redis.enabled {
        lines.push("REDIS_HOST=127.0.0.1".to_string());
        lines.push(format!("REDIS_PORT={}", project.redis.port));
        lines.push("REDIS_PASSWORD=null".to_string());
    }
    if project.mailpit.enabled {
        lines.push("MAIL_MAILER=smtp".to_string());
        lines.push("MAIL_HOST=127.0.0.1".to_string());
        lines.push(format!("MAIL_PORT={}", project.mailpit.smtp_port));
    }
    if project.minio.enabled {
        lines.push("FILESYSTEM_DISK=s3".to_string());
        lines.push(format!("AWS_ENDPOINT=http://127.0.0.1:{}", project.minio.port));
        lines.push(format!("AWS_ACCESS_KEY_ID={}", project.minio.access_key));
        lines.push(format!("AWS_SECRET_ACCESS_KEY={}", project.minio.secret_key));
        lines.push("AWS_USE_PATH_STYLE_ENDPOINT=true".to_string());
    }
    if project.meilisearch.enabled {
        lines.push("SCOUT_DRIVER=meilisearch".to_string());
        lines.push(format!("MEILISEARCH_HOST=http://127.0.0.1:{}", project.meilisearch.port));
        if let Some(ref key) = project.meilisearch.master_key {
            if !key.trim().is_empty() {
                lines.push(format!("MEILISEARCH_KEY={}", key.trim()));
            }
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_slugify_handles_unicode_and_spaces() {
        assert_eq!(slugify("E-Ticaret API v2"), "e-ticaret-api-v2");
        assert_eq!(slugify("   ---My__App!  "), "my-app");
        assert_eq!(slugify("!!!"), "project");
    }

    #[test]
    fn test_generate_env_snippet_mysql_and_redis() {
        let proj = ProjectConfig {
            id: "shop".to_string(),
            name: "Shop".to_string(),
            path: "/tmp".to_string(),
            domain: None,
            auto_sleep_minutes: 0,
            php: PhpConfig {
                enabled: true,
                port: 8081,
                ..PhpConfig::default()
            },
            mysql: MysqlConfig {
                enabled: true,
                port: 3307,
                database: "shop_db".to_string(),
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
            minio: MinioConfig::default(),
            meilisearch: MeilisearchConfig::default(),
            workers: Vec::new(),
        };
        let env = generate_env_snippet(&proj);
        assert!(env.contains("APP_URL=http://127.0.0.1:8081"));
        assert!(env.contains("DB_CONNECTION=mysql"));
        assert!(env.contains("DB_PORT=3307"));
        assert!(env.contains("DB_DATABASE=shop_db"));
        assert!(env.contains("REDIS_PORT=6380"));
    }

    #[test]
    fn test_normalize_domain() {
        assert_eq!(normalize_domain("myapp"), Some("myapp.test".to_string()));
        assert_eq!(normalize_domain("https://Shop.TEST/admin"), Some("shop.test".to_string()));
        assert_eq!(normalize_domain("   "), None);
    }

    #[test]
    fn test_global_settings_safe_default() {
        let defaults = GlobalSettings::default();
        assert!(!defaults.allow_lan_access);
        let parsed: GlobalSettings = serde_json::from_str("{}").unwrap();
        assert!(!parsed.allow_lan_access);
    }
}
