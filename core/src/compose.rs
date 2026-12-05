use crate::config::{
    collect_registered_ports, find_free_port, load_registry, slugify, MailpitConfig,
    MeilisearchConfig, MinioConfig, MysqlConfig, PhpConfig, PhpMyAdminConfig, PostgresConfig,
    ProjectConfig, RedisConfig,
};
use anyhow::{bail, Context, Result};
use serde_yaml::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

fn find_compose_file(input: &Path) -> Option<PathBuf> {
    if input.is_file() {
        return Some(input.to_path_buf());
    }
    for name in [
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "compose.yaml",
    ] {
        let candidate = input.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn parse_host_port(port_val: &Value) -> Option<u16> {
    if let Some(n) = port_val.as_u64() {
        return u16::try_from(n).ok();
    }
    if let Some(s) = port_val.as_str() {
        // Formats: "8080:80", "127.0.0.1:3307:3306", "6379:6379/tcp", "8000", "${APP_PORT:-8090}:80"
        let clean = s.split('/').next().unwrap_or(s);
        // Split on ':' while respecting ${...} blocks so ":-" inside env defaults isn't split
        let mut parts: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut brace_depth = 0usize;
        for ch in clean.chars() {
            match ch {
                '{' => {
                    brace_depth += 1;
                    cur.push(ch);
                }
                '}' => {
                    brace_depth = brace_depth.saturating_sub(1);
                    cur.push(ch);
                }
                ':' if brace_depth == 0 => {
                    parts.push(std::mem::take(&mut cur));
                }
                _ => cur.push(ch),
            }
        }
        parts.push(cur);

        let candidate = match parts.len() {
            1 => parts[0].as_str(),
            2 => parts[0].as_str(),
            3 => parts[1].as_str(),
            _ => return None,
        };
        // Handle ${PORT:-8080} syntax
        if let Some((_, after)) = candidate.split_once(":-") {
            let digits = after.trim_end_matches('}');
            return digits.parse::<u16>().ok();
        }
        return candidate.parse::<u16>().ok();
    }
    if let Some(map) = port_val.as_mapping() {
        if let Some(pub_port) = map.get(Value::String("published".to_string())) {
            return parse_host_port(pub_port);
        }
    }
    None
}

fn extract_ports(svc: &Value) -> Vec<u16> {
    let mut out = Vec::new();
    if let Some(seq) = svc.get("ports").and_then(|v| v.as_sequence()) {
        for item in seq {
            if let Some(p) = parse_host_port(item) {
                out.push(p);
            }
        }
    }
    out
}

fn extract_env(svc: &Value) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(env) = svc.get("environment") else {
        return map;
    };
    if let Some(m) = env.as_mapping() {
        for (k, v) in m {
            if let Some(ks) = k.as_str() {
                let vs = v
                    .as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
                    .unwrap_or_default();
                map.insert(ks.to_string(), vs);
            }
        }
    } else if let Some(seq) = env.as_sequence() {
        for item in seq {
            if let Some(s) = item.as_str() {
                if let Some((k, v)) = s.split_once('=') {
                    map.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
    }
    map
}

fn extract_mysql_version(image: &str) -> Option<String> {
    let lower = image.to_ascii_lowercase();
    if lower.contains("mariadb") {
        return Some("mariadb".to_string());
    }
    if lower.contains(":8.0") || lower.contains("mysql@8.0") {
        return Some("8.0".to_string());
    }
    if lower.contains(":8.4") || lower.contains("mysql@8.4") {
        return Some("8.4".to_string());
    }
    None
}

fn extract_mysql_bind_datadir(svc: &Value, project_dir: &Path) -> Option<String> {
    let seq = svc.get("volumes").and_then(|v| v.as_sequence())?;
    for item in seq {
        let s = item.as_str()?;
        let (host, container) = s.split_once(':')?;
        let container_clean = container.split(':').next().unwrap_or(container).trim();
        let is_mysql_target = container_clean == "/var/lib/mysql"
            || container_clean == "/bitnami/mysql/data"
            || container_clean.ends_with("/mysql/data");
        if !is_mysql_target {
            continue;
        }
        let host_trimmed = host.trim();
        // Skip named Docker volumes (no path separator and doesn't start with '.')
        if !host_trimmed.contains('/') && !host_trimmed.starts_with('.') {
            continue;
        }
        let resolved = if host_trimmed.starts_with('/') {
            PathBuf::from(host_trimmed)
        } else {
            project_dir.join(host_trimmed)
        };
        if resolved.is_dir() {
            return Some(resolved.to_string_lossy().to_string());
        }
    }
    None
}

fn extract_php_version(image: &str) -> String {
    // e.g. "php:8.3-fpm", "laravelsail/php83-composer", "serversideup/php:8.2-fpm"
    let lower = image.to_ascii_lowercase();
    for ver in ["8.4", "8.3", "8.2", "8.1", "8.0", "7.4"] {
        let compact = ver.replace('.', "");
        if lower.contains(ver) || lower.contains(&format!("php{}", compact)) {
            return ver.to_string();
        }
    }
    "auto".to_string()
}

pub fn parse_compose_project(path: &Path) -> Result<ProjectConfig> {
    let compose_file = find_compose_file(path).ok_or_else(|| {
        anyhow::anyhow!(
            "No docker-compose.yml or compose.yaml found in {}",
            path.display()
        )
    })?;

    let project_dir = compose_file
        .parent()
        .unwrap_or(path)
        .canonicalize()
        .unwrap_or_else(|_| compose_file.parent().unwrap_or(path).to_path_buf());

    let project_name = project_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("imported-app")
        .to_string();

    let raw = fs::read_to_string(&compose_file)
        .with_context(|| format!("Failed to read {}", compose_file.display()))?;
    let doc: Value = serde_yaml::from_str(&raw)
        .with_context(|| format!("Invalid YAML in {}", compose_file.display()))?;

    let Some(services) = doc.get("services").and_then(|v| v.as_mapping()) else {
        bail!("No 'services:' section found in {}", compose_file.display());
    };

    let reg = load_registry().unwrap_or_default();
    let proj_slug = slugify(&project_name);
    let mut reserved = collect_registered_ports(&reg, Some(&proj_slug));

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
    let mut minio = MinioConfig::default();
    let mut meilisearch = MeilisearchConfig::default();

    for (svc_key, svc_val) in services {
        let key = svc_key.as_str().unwrap_or("").to_ascii_lowercase();
        let image = svc_val
            .get("image")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let ports = extract_ports(svc_val);
        let env = extract_env(svc_val);

        if image.contains("mysql") || image.contains("mariadb") || key.contains("mysql") || key.contains("mariadb") {
            mysql.enabled = true;
            let preferred = ports.first().copied().unwrap_or(3306);
            mysql.port = find_free_port(preferred, &reserved);
            reserved.insert(mysql.port);
            mysql.version = extract_mysql_version(&image);
            mysql.datadir = extract_mysql_bind_datadir(svc_val, &project_dir);
            if let Some(db) = env.get("MYSQL_DATABASE").or_else(|| env.get("MARIADB_DATABASE")) {
                if !db.is_empty() && !db.starts_with('$') {
                    mysql.database = db.clone();
                }
            }
            if let Some(pw) = env
                .get("MYSQL_ROOT_PASSWORD")
                .or_else(|| env.get("MARIADB_ROOT_PASSWORD"))
            {
                if !pw.is_empty() && !pw.starts_with('$') {
                    mysql.root_password = Some(pw.clone());
                }
            }
        } else if image.contains("postgres") || key.contains("postgres") || key.contains("pgsql") {
            postgres.enabled = true;
            let preferred = ports.first().copied().unwrap_or(5432);
            postgres.port = find_free_port(preferred, &reserved);
            reserved.insert(postgres.port);
            if let Some(db) = env.get("POSTGRES_DB") {
                if !db.is_empty() && !db.starts_with('$') {
                    postgres.database = db.clone();
                }
            }
            if let Some(user) = env.get("POSTGRES_USER") {
                if !user.is_empty() && !user.starts_with('$') {
                    postgres.user = user.clone();
                }
            }
        } else if image.contains("redis") || image.contains("valkey") || key.contains("redis") {
            redis.enabled = true;
            let preferred = ports.first().copied().unwrap_or(6379);
            redis.port = find_free_port(preferred, &reserved);
            reserved.insert(redis.port);
        } else if image.contains("mailpit") || image.contains("mailhog") || key.contains("mail") {
            mailpit.enabled = true;
            let smtp_pref = ports.iter().copied().find(|&p| p == 1025 || p < 2000).unwrap_or(1025);
            let ui_pref = ports.iter().copied().find(|&p| p >= 8000).unwrap_or(8025);
            mailpit.smtp_port = find_free_port(smtp_pref, &reserved);
            reserved.insert(mailpit.smtp_port);
            mailpit.ui_port = find_free_port(ui_pref, &reserved);
            reserved.insert(mailpit.ui_port);
        } else if image.contains("minio") || key.contains("minio") {
            minio.enabled = true;
            let api_pref = ports.iter().copied().find(|&p| p == 9000 || p % 10 == 0).unwrap_or(9000);
            let ui_pref = ports.iter().copied().find(|&p| p != api_pref).unwrap_or(9001);
            minio.port = find_free_port(api_pref, &reserved);
            reserved.insert(minio.port);
            minio.console_port = find_free_port(ui_pref, &reserved);
            reserved.insert(minio.console_port);
            if let Some(user) = env.get("MINIO_ROOT_USER") {
                if !user.is_empty() && !user.starts_with('$') {
                    minio.access_key = user.clone();
                }
            }
            if let Some(pw) = env.get("MINIO_ROOT_PASSWORD") {
                if !pw.is_empty() && !pw.starts_with('$') {
                    minio.secret_key = pw.clone();
                }
            }
        } else if image.contains("meilisearch") || key.contains("meilisearch") {
            meilisearch.enabled = true;
            let preferred = ports.first().copied().unwrap_or(7700);
            meilisearch.port = find_free_port(preferred, &reserved);
            reserved.insert(meilisearch.port);
            if let Some(mk) = env.get("MEILI_MASTER_KEY") {
                if !mk.is_empty() && !mk.starts_with('$') {
                    meilisearch.master_key = Some(mk.clone());
                }
            }
        } else if image.contains("phpmyadmin") || key.contains("phpmyadmin") || key == "pma" {
            phpmyadmin.enabled = true;
            let preferred = ports.first().copied().unwrap_or(8080);
            phpmyadmin.port = find_free_port(preferred, &reserved);
            reserved.insert(phpmyadmin.port);
            if mysql.root_password.is_none() {
                if let Some(pw) = env.get("PMA_PASSWORD") {
                    if !pw.is_empty() && !pw.starts_with('$') {
                        mysql.root_password = Some(pw.clone());
                    }
                }
            }
        } else if image.contains("php")
            || image.contains("laravel")
            || image.contains("nginx")
            || key.contains("php")
            || key == "app"
            || key == "web"
            || key == "laravel.test"
        {
            php.enabled = true;
            let ver = extract_php_version(&image);
            if ver != "auto" {
                php.version = ver;
            }
            if let Some(&p) = ports.first() {
                php.port = find_free_port(p, &reserved);
                reserved.insert(php.port);
            }
        }
    }

    if php.enabled && !reserved.contains(&php.port) {
        php.port = find_free_port(php.port, &reserved);
    }

    // If nothing matched PHP specifically but project contains index.php or artisan/composer.json, enable PHP
    if !php.enabled
        && (project_dir.join("composer.json").exists()
            || project_dir.join("artisan").exists()
            || project_dir.join("index.php").exists()
            || project_dir.join("public/index.php").exists())
    {
        php.enabled = true;
        php.port = find_free_port(8000, &reserved);
    }

    Ok(ProjectConfig {
        id: slugify(&project_name),
        name: project_name,
        path: project_dir.to_string_lossy().to_string(),
        domain: None,
        auto_sleep_minutes: 0,
        php,
        mysql,
        postgres,
        redis,
        mailpit,
        phpmyadmin,
        minio,
        meilisearch,
        workers: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_host_port_variants() {
        assert_eq!(parse_host_port(&Value::String("8080:80".into())), Some(8080));
        assert_eq!(parse_host_port(&Value::String("127.0.0.1:3307:3306".into())), Some(3307));
        assert_eq!(parse_host_port(&Value::String("${APP_PORT:-8090}:80".into())), Some(8090));
        assert_eq!(parse_host_port(&Value::String("6379:6379/tcp".into())), Some(6379));
    }

    #[test]
    fn test_extract_php_version_variants() {
        assert_eq!(extract_php_version("php:8.3-fpm"), "8.3");
        assert_eq!(extract_php_version("laravelsail/php82-composer:latest"), "8.2");
        assert_eq!(extract_php_version("nginx:alpine"), "auto");
    }

    #[test]
    fn test_extract_mysql_version_and_compose_parse() {
        assert_eq!(extract_mysql_version("bitnami/mysql:8.0.31"), Some("8.0".to_string()));
        assert_eq!(extract_mysql_version("mysql:8.4"), Some("8.4".to_string()));
        assert_eq!(extract_mysql_version("mariadb:11"), Some("mariadb".to_string()));
        assert_eq!(extract_mysql_version("mysql:latest"), None);

        let dir = std::env::temp_dir().join(format!("litebox_compose_test_{}", std::process::id()));
        let mysql_dir = dir.join("mysql_data");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&mysql_dir).unwrap();
        let yaml = format!(
            "services:\n  db:\n    image: bitnami/mysql:8.0.31\n    environment:\n      - MYSQL_ROOT_PASSWORD=secret\n      - MYSQL_DATABASE=shop\n    ports:\n      - \"3399:3306\"\n    volumes:\n      - \"{}:/bitnami/mysql/data\"\n  phpmyadmin:\n    image: phpmyadmin/phpmyadmin:latest\n    ports:\n      - \"8099:80\"\n",
            mysql_dir.display()
        );
        fs::write(dir.join("docker-compose.yml"), yaml).unwrap();
        let parsed = parse_compose_project(&dir).unwrap();
        assert!(parsed.mysql.enabled);
        assert_eq!(parsed.mysql.version.as_deref(), Some("8.0"));
        assert_eq!(parsed.mysql.root_password.as_deref(), Some("secret"));
        assert_eq!(parsed.mysql.database, "shop");
        assert_eq!(
            parsed.mysql.datadir.as_deref(),
            Some(mysql_dir.to_string_lossy().as_ref())
        );
        assert!(parsed.phpmyadmin.enabled);
        let _ = fs::remove_dir_all(&dir);
    }
}
