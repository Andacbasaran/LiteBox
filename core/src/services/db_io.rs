use crate::config::{ensure_project_dirs, ProjectConfig};
use crate::detect::{find_mysql_client, find_mysqldump, resolve_postgres_bin_dir};
use anyhow::{bail, Context, Result};
use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};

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

fn pick_db_engine(project: &ProjectConfig, requested: Option<&str>) -> Result<&'static str> {
    if let Some(eng) = requested {
        let lower = eng.trim().to_ascii_lowercase();
        return match lower.as_str() {
            "mysql" | "mariadb" => {
                if project.mysql.enabled {
                    Ok("mysql")
                } else {
                    bail!("Bu projede MySQL servisi etkin değil.");
                }
            }
            "postgres" | "postgresql" | "pgsql" => {
                if project.postgres.enabled {
                    Ok("postgres")
                } else {
                    bail!("Bu projede PostgreSQL servisi etkin değil.");
                }
            }
            _ => bail!("Desteklenmeyen veritabanı motoru: {} (mysql veya postgres kullanın)", eng),
        };
    }
    if project.mysql.enabled {
        Ok("mysql")
    } else if project.postgres.enabled {
        Ok("postgres")
    } else {
        bail!("Bu projede etkin MySQL veya PostgreSQL veritabanı bulunamadı.");
    }
}

pub fn db_dump(project: &ProjectConfig, out_path: &Path, engine: Option<&str>) -> Result<String> {
    let selected = pick_db_engine(project, engine)?;
    if selected == "mysql" {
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

    let bin_dir = resolve_postgres_bin_dir(project.postgres.version.as_deref())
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
    if let Some(ref pw) = project.postgres.password {
        if !pw.is_empty() {
            cmd.env("PGPASSWORD", pw);
        }
    }
    let bytes = stream_dump_to_file(cmd, out_path, "PostgreSQL")?;
    Ok(format!(
        "PostgreSQL '{}' veritabanı yedeklendi ({:.1} KB)",
        project.postgres.database,
        bytes as f64 / 1024.0
    ))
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

pub fn db_import(project: &ProjectConfig, sql_path: &Path, engine: Option<&str>) -> Result<String> {
    if !sql_path.is_file() {
        bail!("SQL dosyası bulunamadı: {}", sql_path.display());
    }

    let selected = pick_db_engine(project, engine)?;
    if selected == "mysql" {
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

    let bin_dir = resolve_postgres_bin_dir(project.postgres.version.as_deref())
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
    if let Some(ref pw) = project.postgres.password {
        if !pw.is_empty() {
            cmd.env("PGPASSWORD", pw);
        }
    }
    stream_import_from_file(cmd, sql_path, "PostgreSQL")?;
    Ok(format!(
        "'{}' PostgreSQL '{}' veritabanına aktarıldı",
        sql_path.file_name().and_then(|s| s.to_str()).unwrap_or("dump.sql"),
        project.postgres.database
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        MailpitConfig, MysqlConfig, PhpConfig, PhpMyAdminConfig, PostgresConfig, RedisConfig,
    };

    fn sample_project(mysql_on: bool, pg_on: bool) -> ProjectConfig {
        ProjectConfig {
            id: "demo".to_string(),
            name: "Demo".to_string(),
            path: "/tmp/demo".to_string(),
            domain: None,
            auto_sleep_minutes: 0,
            php: PhpConfig::default(),
            mysql: MysqlConfig {
                enabled: mysql_on,
                ..MysqlConfig::default()
            },
            postgres: PostgresConfig {
                enabled: pg_on,
                ..PostgresConfig::default()
            },
            redis: RedisConfig::default(),
            mailpit: MailpitConfig::default(),
            phpmyadmin: PhpMyAdminConfig::default(),
            minio: Default::default(),
            meilisearch: Default::default(),
            workers: Vec::new(),
        }
    }

    #[test]
    fn test_pick_db_engine_dual_and_explicit() {
        let both = sample_project(true, true);
        assert_eq!(pick_db_engine(&both, None).unwrap(), "mysql");
        assert_eq!(pick_db_engine(&both, Some("mysql")).unwrap(), "mysql");
        assert_eq!(pick_db_engine(&both, Some("postgres")).unwrap(), "postgres");
        assert_eq!(pick_db_engine(&both, Some("pgsql")).unwrap(), "postgres");
        assert!(pick_db_engine(&both, Some("sqlite")).is_err());

        let pg_only = sample_project(false, true);
        assert_eq!(pick_db_engine(&pg_only, None).unwrap(), "postgres");
        assert!(pick_db_engine(&pg_only, Some("mysql")).is_err());

        let none = sample_project(false, false);
        assert!(pick_db_engine(&none, None).is_err());
    }
}

