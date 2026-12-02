use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhpConfig {
    pub enabled: bool,
    pub version: String, // "auto", "8.4", "8.3", etc.
    pub port: u16,
    #[serde(default = "default_php_memory")]
    pub memory_limit: String, // e.g. "128M"
    #[serde(default)]
    pub docroot: Option<String>, // relative to project root, e.g. "public"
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
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MysqlConfig {
    pub enabled: bool,
    pub port: u16,
    #[serde(default = "default_mysql_buffer_pool")]
    pub buffer_pool_size: String, // e.g. "64M"
    #[serde(default = "default_mysql_database")]
    pub database: String,
}

fn default_mysql_buffer_pool() -> String {
    "64M".to_string()
}

fn default_mysql_database() -> String {
    "app".to_string()
}

impl Default for MysqlConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            port: 3306,
            buffer_pool_size: default_mysql_buffer_pool(),
            database: default_mysql_database(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedisConfig {
    pub enabled: bool,
    pub port: u16,
    #[serde(default = "default_redis_maxmemory")]
    pub maxmemory: String, // e.g. "32mb"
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
pub struct ProjectConfig {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub auto_sleep_minutes: u32, // 0 = disabled
    #[serde(default)]
    pub php: PhpConfig,
    #[serde(default)]
    pub mysql: MysqlConfig,
    #[serde(default)]
    pub redis: RedisConfig,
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

pub fn project_data_dir(project_id: &str) -> Result<PathBuf> {
    let dir = litebox_home()?.join("projects").join(project_id);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn ensure_project_dirs(project_id: &str) -> Result<ProjectDirs> {
    let base = project_data_dir(project_id)?;
    let mysql_dir = base.join("mysql");
    let mysql_data = mysql_dir.join("data");
    let redis_dir = base.join("redis");
    let php_dir = base.join("php");
    let logs_dir = base.join("logs");
    let pids_dir = base.join("pids");

    for d in [
        &mysql_dir,
        &mysql_data,
        &redis_dir,
        &php_dir,
        &logs_dir,
        &pids_dir,
    ] {
        fs::create_dir_all(d)?;
    }

    Ok(ProjectDirs {
        base,
        mysql_dir,
        mysql_data,
        redis_dir,
        php_dir,
        logs_dir,
        pids_dir,
    })
}

#[derive(Debug, Clone)]
pub struct ProjectDirs {
    pub base: PathBuf,
    pub mysql_dir: PathBuf,
    pub mysql_data: PathBuf,
    pub redis_dir: PathBuf,
    pub php_dir: PathBuf,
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
    fs::write(&path, json).with_context(|| format!("Failed to write {}", path.display()))?;
    Ok(())
}

pub fn write_project_toml(project: &ProjectConfig) -> Result<()> {
    let project_path = Path::new(&project.path);
    if project_path.exists() && project_path.is_dir() {
        let toml_path = project_path.join("litebox.toml");
        let content = toml::to_string_pretty(project)?;
        let _ = fs::write(toml_path, content);
    }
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
