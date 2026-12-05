use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BinaryInfo {
    pub name: String,
    pub version: String,
    pub path: String,
    pub installed: bool,
    pub brew_formula: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeReport {
    pub brew_installed: bool,
    pub brew_path: Option<String>,
    pub php_versions: Vec<BinaryInfo>,
    #[serde(default)]
    pub php_extensions: Vec<String>,
    pub mysql: BinaryInfo,
    #[serde(default)]
    pub mysql_versions: Vec<BinaryInfo>,
    pub postgres: BinaryInfo,
    #[serde(default)]
    pub postgres_versions: Vec<BinaryInfo>,
    pub redis: BinaryInfo,
    pub mailpit: BinaryInfo,
    pub phpmyadmin: BinaryInfo,
    #[serde(default)]
    pub minio: BinaryInfo,
    #[serde(default)]
    pub meilisearch: BinaryInfo,
    #[serde(default)]
    pub cloudflared: BinaryInfo,
}

pub fn homebrew_prefix() -> PathBuf {
    if Path::new("/opt/homebrew").exists() {
        PathBuf::from("/opt/homebrew")
    } else {
        PathBuf::from("/usr/local")
    }
}

pub fn find_brew() -> Option<PathBuf> {
    let candidates = [
        homebrew_prefix().join("bin/brew"),
        PathBuf::from("/opt/homebrew/bin/brew"),
        PathBuf::from("/usr/local/bin/brew"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

fn run_version(bin: &Path, args: &[&str]) -> String {
    Command::new(bin)
        .args(args)
        .output()
        .ok()
        .and_then(|o| {
            let stdout = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
            let text = if !stdout.is_empty() { stdout } else { stderr };
            text.lines().next().map(|s| s.to_string())
        })
        .unwrap_or_else(|| "unknown".to_string())
}

fn parse_php_short_version(line: &str) -> String {
    for token in line.split_whitespace() {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() >= 2
            && parts[0].chars().all(|c| c.is_ascii_digit())
            && parts[1].chars().all(|c| c.is_ascii_digit())
        {
            return format!("{}.{}", parts[0], parts[1]);
        }
    }
    "unknown".to_string()
}

pub fn detect_php_versions() -> Vec<BinaryInfo> {
    let prefix = homebrew_prefix();
    let mut found: Vec<BinaryInfo> = Vec::new();
    let mut seen_paths: Vec<String> = Vec::new();

    let default_php = prefix.join("bin/php");
    if default_php.exists() {
        let line = run_version(&default_php, &["-v"]);
        let short = parse_php_short_version(&line);
        let path_str = default_php.to_string_lossy().to_string();
        let canonical = std::fs::canonicalize(&default_php)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| path_str.clone());
        seen_paths.push(canonical);
        found.push(BinaryInfo {
            name: format!("php {}", short),
            version: line,
            path: path_str,
            installed: true,
            brew_formula: "php".to_string(),
        });
    }

    let opt_dir = prefix.join("opt");
    if let Ok(entries) = std::fs::read_dir(&opt_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with("php@") {
                let bin = entry.path().join("bin/php");
                if bin.exists() {
                    let path_str = bin.to_string_lossy().to_string();
                    let canonical = std::fs::canonicalize(&bin)
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_else(|_| path_str.clone());
                    if !seen_paths.contains(&canonical) {
                        let line = run_version(&bin, &["-v"]);
                        let short = fname.trim_start_matches("php@").to_string();
                        seen_paths.push(canonical);
                        found.push(BinaryInfo {
                            name: format!("php {}", short),
                            version: line,
                            path: path_str,
                            installed: true,
                            brew_formula: fname,
                        });
                    }
                }
            }
        }
    }

    if found.is_empty() {
        found.push(BinaryInfo {
            name: "php".to_string(),
            version: "Not installed".to_string(),
            path: String::new(),
            installed: false,
            brew_formula: "php".to_string(),
        });
    }

    found
}

pub fn resolve_php_binary(requested_version: &str) -> Option<PathBuf> {
    let versions = detect_php_versions();
    if requested_version == "auto" || requested_version.is_empty() {
        return versions
            .into_iter()
            .find(|v| v.installed)
            .map(|v| PathBuf::from(v.path));
    }

    versions
        .into_iter()
        .find(|v| {
            v.installed
                && (v.name.contains(requested_version)
                    || v.version.contains(requested_version)
                    || v.brew_formula.ends_with(requested_version))
        })
        .map(|v| PathBuf::from(v.path))
        .or_else(|| {
            let prefix = homebrew_prefix();
            let direct = prefix.join(format!("opt/php@{}/bin/php", requested_version));
            if direct.exists() {
                Some(direct)
            } else {
                None
            }
        })
}

pub fn resolve_mysql_binary(requested_version: Option<&str>) -> Option<PathBuf> {
    let prefix = homebrew_prefix();
    if let Some(ver) = requested_version {
        let v = ver.trim();
        if v == "8.0" || v.starts_with("8.0.") {
            let p = prefix.join("opt/mysql@8.0/bin/mysqld");
            if p.exists() {
                return Some(p);
            }
        } else if v == "8.4" || v.starts_with("8.4.") {
            let p = prefix.join("opt/mysql@8.4/bin/mysqld");
            if p.exists() {
                return Some(p);
            }
        } else if v.eq_ignore_ascii_case("mariadb") {
            let p = prefix.join("opt/mariadb/bin/mariadbd");
            if p.exists() {
                return Some(p);
            }
        }
    }
    let info = detect_mysql();
    if info.installed && !info.path.is_empty() {
        Some(PathBuf::from(info.path))
    } else {
        None
    }
}

pub fn detect_mysql() -> BinaryInfo {
    let prefix = homebrew_prefix();
    let candidates = [
        prefix.join("bin/mysqld"),
        prefix.join("opt/mysql/bin/mysqld"),
        prefix.join("opt/mysql@8.4/bin/mysqld"),
        prefix.join("opt/mysql@8.0/bin/mysqld"),
        prefix.join("opt/mariadb/bin/mariadbd"),
    ];
    for c in candidates {
        if c.exists() {
            let ver = run_version(&c, &["--version"]);
            return BinaryInfo {
                name: "MySQL".to_string(),
                version: ver,
                path: c.to_string_lossy().to_string(),
                installed: true,
                brew_formula: "mysql".to_string(),
            };
        }
    }
    BinaryInfo {
        name: "MySQL".to_string(),
        version: "Not installed".to_string(),
        path: String::new(),
        installed: false,
        brew_formula: "mysql".to_string(),
    }
}

pub fn find_mysql_client() -> Option<PathBuf> {
    let prefix = homebrew_prefix();
    let candidates = [
        prefix.join("bin/mysql"),
        prefix.join("opt/mysql/bin/mysql"),
        prefix.join("opt/mysql@8.4/bin/mysql"),
        prefix.join("opt/mysql@8.0/bin/mysql"),
        prefix.join("opt/mariadb/bin/mariadb"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

pub fn find_mysqldump() -> Option<PathBuf> {
    let prefix = homebrew_prefix();
    let candidates = [
        prefix.join("bin/mysqldump"),
        prefix.join("opt/mysql/bin/mysqldump"),
        prefix.join("opt/mysql@8.4/bin/mysqldump"),
        prefix.join("opt/mysql@8.0/bin/mysqldump"),
        prefix.join("opt/mariadb/bin/mariadb-dump"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

pub fn detect_postgres() -> BinaryInfo {
    let prefix = homebrew_prefix();
    let mut candidates = vec![
        prefix.join("bin/postgres"),
        prefix.join("opt/postgresql@17/bin/postgres"),
        prefix.join("opt/postgresql@16/bin/postgres"),
        prefix.join("opt/postgresql@15/bin/postgres"),
        prefix.join("opt/postgresql@14/bin/postgres"),
    ];
    let opt_dir = prefix.join("opt");
    if let Ok(entries) = std::fs::read_dir(&opt_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with("postgresql") {
                candidates.push(entry.path().join("bin/postgres"));
            }
        }
    }
    for c in candidates {
        if c.exists() {
            let ver = run_version(&c, &["--version"]);
            return BinaryInfo {
                name: "PostgreSQL".to_string(),
                version: ver,
                path: c.to_string_lossy().to_string(),
                installed: true,
                brew_formula: "postgresql@16".to_string(),
            };
        }
    }
    BinaryInfo {
        name: "PostgreSQL".to_string(),
        version: "Not installed".to_string(),
        path: String::new(),
        installed: false,
        brew_formula: "postgresql@16".to_string(),
    }
}

pub fn find_postgres_bin_dir() -> Option<PathBuf> {
    let info = detect_postgres();
    if !info.installed {
        return None;
    }
    PathBuf::from(info.path).parent().map(|p| p.to_path_buf())
}

pub fn detect_redis() -> BinaryInfo {
    let prefix = homebrew_prefix();
    let candidates = [
        prefix.join("bin/redis-server"),
        prefix.join("opt/redis/bin/redis-server"),
    ];
    for c in candidates {
        if c.exists() {
            let ver = run_version(&c, &["--version"]);
            return BinaryInfo {
                name: "Redis".to_string(),
                version: ver,
                path: c.to_string_lossy().to_string(),
                installed: true,
                brew_formula: "redis".to_string(),
            };
        }
    }
    BinaryInfo {
        name: "Redis".to_string(),
        version: "Not installed".to_string(),
        path: String::new(),
        installed: false,
        brew_formula: "redis".to_string(),
    }
}

pub fn detect_mailpit() -> BinaryInfo {
    let prefix = homebrew_prefix();
    let candidates = [
        prefix.join("bin/mailpit"),
        prefix.join("opt/mailpit/bin/mailpit"),
    ];
    for c in candidates {
        if c.exists() {
            let ver = run_version(&c, &["version"]);
            return BinaryInfo {
                name: "Mailpit".to_string(),
                version: ver,
                path: c.to_string_lossy().to_string(),
                installed: true,
                brew_formula: "mailpit".to_string(),
            };
        }
    }
    BinaryInfo {
        name: "Mailpit".to_string(),
        version: "Not installed".to_string(),
        path: String::new(),
        installed: false,
        brew_formula: "mailpit".to_string(),
    }
}

pub fn detect_phpmyadmin() -> BinaryInfo {
    if let Some(home) = dirs::home_dir() {
        let local = home.join(".litebox/tools/phpmyadmin");
        if local.join("index.php").exists() {
            return BinaryInfo {
                name: "phpMyAdmin".to_string(),
                version: "LiteBox Built-in (5.2.2)".to_string(),
                path: local.to_string_lossy().to_string(),
                installed: true,
                brew_formula: "phpmyadmin".to_string(),
            };
        }
    }
    let prefix = homebrew_prefix();
    let brew_dir = prefix.join("share/phpmyadmin");
    if brew_dir.join("index.php").exists() {
        return BinaryInfo {
            name: "phpMyAdmin".to_string(),
            version: "Homebrew phpMyAdmin".to_string(),
            path: brew_dir.to_string_lossy().to_string(),
            installed: true,
            brew_formula: "phpmyadmin".to_string(),
        };
    }
    BinaryInfo {
        name: "phpMyAdmin".to_string(),
        version: "İlk başlatmada otomatik indirilir".to_string(),
        path: String::new(),
        installed: false,
        brew_formula: "phpmyadmin".to_string(),
    }
}

pub fn detect_php_extensions(php_versions: &[BinaryInfo]) -> Vec<String> {
    let Some(first) = php_versions.iter().find(|v| v.installed && !v.path.is_empty()) else {
        return Vec::new();
    };
    let Ok(out) = Command::new(&first.path).arg("-m").output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut exts: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('['))
        .collect();
    exts.sort_by_key(|a| a.to_ascii_lowercase());
    exts.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    exts
}

pub fn detect_mysql_versions() -> Vec<BinaryInfo> {
    let prefix = homebrew_prefix();
    let specs = [
        ("MySQL (default)", "mysql", prefix.join("bin/mysqld")),
        ("MySQL", "mysql", prefix.join("opt/mysql/bin/mysqld")),
        ("MySQL 8.4", "mysql@8.4", prefix.join("opt/mysql@8.4/bin/mysqld")),
        ("MySQL 8.0", "mysql@8.0", prefix.join("opt/mysql@8.0/bin/mysqld")),
        ("MariaDB", "mariadb", prefix.join("opt/mariadb/bin/mariadbd")),
    ];
    let mut found = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (label, formula, path) in specs {
        if path.exists() {
            let path_str = path.to_string_lossy().to_string();
            let canonical = std::fs::canonicalize(&path)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| path_str.clone());
            if !seen.contains(&canonical) {
                seen.push(canonical);
                found.push(BinaryInfo {
                    name: label.to_string(),
                    version: run_version(&path, &["--version"]),
                    path: path_str,
                    installed: true,
                    brew_formula: formula.to_string(),
                });
            }
        }
    }
    found
}

pub fn detect_postgres_versions() -> Vec<BinaryInfo> {
    let prefix = homebrew_prefix();
    let mut candidates: Vec<(String, String, PathBuf)> = vec![
        ("PostgreSQL (default)".to_string(), "postgresql@16".to_string(), prefix.join("bin/postgres")),
        ("PostgreSQL 17".to_string(), "postgresql@17".to_string(), prefix.join("opt/postgresql@17/bin/postgres")),
        ("PostgreSQL 16".to_string(), "postgresql@16".to_string(), prefix.join("opt/postgresql@16/bin/postgres")),
        ("PostgreSQL 15".to_string(), "postgresql@15".to_string(), prefix.join("opt/postgresql@15/bin/postgres")),
        ("PostgreSQL 14".to_string(), "postgresql@14".to_string(), prefix.join("opt/postgresql@14/bin/postgres")),
    ];
    let opt_dir = prefix.join("opt");
    if let Ok(entries) = std::fs::read_dir(&opt_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with("postgresql@") {
                let ver = fname.trim_start_matches("postgresql@");
                candidates.push((
                    format!("PostgreSQL {}", ver),
                    fname.clone(),
                    entry.path().join("bin/postgres"),
                ));
            }
        }
    }
    let mut found = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (label, formula, path) in candidates {
        if path.exists() {
            let path_str = path.to_string_lossy().to_string();
            let canonical = std::fs::canonicalize(&path)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| path_str.clone());
            if !seen.contains(&canonical) {
                seen.push(canonical);
                found.push(BinaryInfo {
                    name: label,
                    version: run_version(&path, &["--version"]),
                    path: path_str,
                    installed: true,
                    brew_formula: formula,
                });
            }
        }
    }
    found
}

pub fn resolve_postgres_bin_dir(requested_version: Option<&str>) -> Option<PathBuf> {
    let prefix = homebrew_prefix();
    if let Some(ver) = requested_version {
        let v = ver.trim();
        if !v.is_empty() && v != "auto" {
            let major = v.split('.').next().unwrap_or(v);
            let direct = prefix.join(format!("opt/postgresql@{}/bin", major));
            if direct.join("postgres").exists() {
                return Some(direct);
            }
        }
    }
    find_postgres_bin_dir()
}

pub fn detect_minio() -> BinaryInfo {
    let prefix = homebrew_prefix();
    let candidates = [
        prefix.join("bin/minio"),
        prefix.join("opt/minio/bin/minio"),
        PathBuf::from("/opt/homebrew/bin/minio"),
        PathBuf::from("/usr/local/bin/minio"),
    ];
    for bin in candidates {
        if bin.exists() {
            return BinaryInfo {
                name: "minio".to_string(),
                version: run_version(&bin, &["--version"]),
                path: bin.to_string_lossy().to_string(),
                installed: true,
                brew_formula: "minio".to_string(),
            };
        }
    }
    BinaryInfo {
        name: "minio".to_string(),
        version: "Not installed".to_string(),
        path: String::new(),
        installed: false,
        brew_formula: "minio".to_string(),
    }
}

pub fn detect_meilisearch() -> BinaryInfo {
    let prefix = homebrew_prefix();
    let candidates = [
        prefix.join("bin/meilisearch"),
        prefix.join("opt/meilisearch/bin/meilisearch"),
        PathBuf::from("/opt/homebrew/bin/meilisearch"),
        PathBuf::from("/usr/local/bin/meilisearch"),
    ];
    for bin in candidates {
        if bin.exists() {
            return BinaryInfo {
                name: "meilisearch".to_string(),
                version: run_version(&bin, &["--version"]),
                path: bin.to_string_lossy().to_string(),
                installed: true,
                brew_formula: "meilisearch".to_string(),
            };
        }
    }
    BinaryInfo {
        name: "meilisearch".to_string(),
        version: "Not installed".to_string(),
        path: String::new(),
        installed: false,
        brew_formula: "meilisearch".to_string(),
    }
}

pub fn detect_cloudflared() -> BinaryInfo {
    let prefix = homebrew_prefix();
    let candidates = [
        prefix.join("bin/cloudflared"),
        PathBuf::from("/opt/homebrew/bin/cloudflared"),
        PathBuf::from("/usr/local/bin/cloudflared"),
    ];
    for bin in candidates {
        if bin.exists() {
            return BinaryInfo {
                name: "cloudflared".to_string(),
                version: run_version(&bin, &["--version"]),
                path: bin.to_string_lossy().to_string(),
                installed: true,
                brew_formula: "cloudflared".to_string(),
            };
        }
    }
    BinaryInfo {
        name: "cloudflared".to_string(),
        version: "Not installed".to_string(),
        path: String::new(),
        installed: false,
        brew_formula: "cloudflared".to_string(),
    }
}

pub fn detect_all() -> RuntimeReport {
    let brew = find_brew();
    let php_versions = detect_php_versions();
    let php_extensions = detect_php_extensions(&php_versions);
    RuntimeReport {
        brew_installed: brew.is_some(),
        brew_path: brew.map(|p| p.to_string_lossy().to_string()),
        php_versions,
        php_extensions,
        mysql: detect_mysql(),
        mysql_versions: detect_mysql_versions(),
        postgres: detect_postgres(),
        postgres_versions: detect_postgres_versions(),
        redis: detect_redis(),
        mailpit: detect_mailpit(),
        phpmyadmin: detect_phpmyadmin(),
        minio: detect_minio(),
        meilisearch: detect_meilisearch(),
        cloudflared: detect_cloudflared(),
    }
}

pub fn install_formula(formula: &str) -> Result<String> {
    let allowed = [
        "php",
        "php@8.4",
        "php@8.3",
        "php@8.2",
        "php@8.1",
        "mysql",
        "mysql@8.4",
        "mysql@8.0",
        "mariadb",
        "postgresql@16",
        "postgresql@17",
        "postgresql",
        "redis",
        "mailpit",
        "phpmyadmin",
        "minio",
        "meilisearch",
        "cloudflared",
        "mkcert",
    ];
    if !allowed.contains(&formula) {
        bail!("Unsupported Homebrew formula: {}", formula);
    }
    let brew = find_brew().ok_or_else(|| anyhow::anyhow!("Homebrew is not installed"))?;
    let output = Command::new(brew)
        .env("HOMEBREW_NO_ASK", "1")
        .args(["install", "--yes", formula])
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if !output.status.success() {
        bail!("brew install {} failed:\n{}\n{}", formula, stdout, stderr);
    }
    Ok(format!("{}\n{}", stdout, stderr))
}
