use crate::config::{ensure_project_dirs, ProjectConfig};
use crate::detect::detect_cloudflared;
use crate::metrics::{pid_matches_service_live, read_pid_file};
use crate::services::{log_file, pid_file, spawn_detached, stop_service, tail_file};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::process::Command;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareStatus {
    pub active: bool,
    pub url: Option<String>,
    pub pid: Option<u32>,
    pub target_url: String,
    pub cloudflared_installed: bool,
}

fn extract_trycloudflare_url(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| matches!(c, '|' | '"' | '\'' | '(' | ')' | ',' | ';'));
        if cleaned.starts_with("https://") && cleaned.contains(".trycloudflare.com") {
            return Some(cleaned.to_string());
        }
    }
    None
}

fn project_share_target(project: &ProjectConfig) -> String {
    let port = if project.php.enabled {
        if project.php.port < 1024 {
            18000u16.saturating_add(project.php.port)
        } else {
            project.php.port
        }
    } else {
        project
            .workers
            .iter()
            .find_map(|w| if w.enabled { w.port } else { None })
            .unwrap_or(8000)
    };
    format!("http://127.0.0.1:{}", port)
}

pub fn share_status(project: &ProjectConfig) -> Result<ShareStatus> {
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "share");
    let lfile = log_file(&dirs.logs_dir, "share");
    let cf = detect_cloudflared();
    let target_url = project_share_target(project);

    if let Some(pid) = read_pid_file(&pfile) {
        if pid_matches_service_live(pid, "share") {
            let log_tail = tail_file(&lfile, 120);
            let url = extract_trycloudflare_url(&log_tail);
            return Ok(ShareStatus {
                active: true,
                url,
                pid: Some(pid),
                target_url,
                cloudflared_installed: cf.installed,
            });
        }
    }

    Ok(ShareStatus {
        active: false,
        url: None,
        pid: None,
        target_url,
        cloudflared_installed: cf.installed,
    })
}

pub fn start_share(project: &ProjectConfig) -> Result<ShareStatus> {
    let cf = detect_cloudflared();
    if !cf.installed {
        bail!("cloudflared is not installed. Install it via Homebrew: brew install cloudflared");
    }

    let current = share_status(project)?;
    if current.active && current.url.is_some() {
        return Ok(current);
    }

    let _ = stop_service(&project.id, "share");
    let dirs = ensure_project_dirs(&project.id)?;
    let pfile = pid_file(&dirs.pids_dir, "share");
    let lfile = log_file(&dirs.logs_dir, "share");
    // Truncate previous tunnel log so we never pick up a stale URL
    let _ = fs::write(&lfile, "");

    let target_url = project_share_target(project);
    let mut cmd = Command::new(&cf.path);
    cmd.args(["tunnel", "--no-autoupdate", "--url", &target_url]);
    if let Some(ref domain) = project.domain {
        if !domain.trim().is_empty() {
            cmd.args(["--http-host-header", domain.trim()]);
        }
    }

    let pid = spawn_detached(cmd, &lfile)?;
    fs::write(&pfile, pid.to_string())?;

    // Wait up to 8 seconds for cloudflared to emit the public trycloudflare.com URL
    let mut public_url: Option<String> = None;
    for _ in 0..32 {
        thread::sleep(Duration::from_millis(250));
        let text = tail_file(&lfile, 80);
        if let Some(found) = extract_trycloudflare_url(&text) {
            public_url = Some(found);
            break;
        }
        if !pid_matches_service_live(pid, "share") {
            let recent = tail_file(&lfile, 20);
            bail!("cloudflared exited unexpectedly:\n{}", recent);
        }
    }

    Ok(ShareStatus {
        active: true,
        url: public_url,
        pid: Some(pid),
        target_url,
        cloudflared_installed: true,
    })
}

pub fn stop_share(project: &ProjectConfig) -> Result<ShareStatus> {
    let _ = stop_service(&project.id, "share");
    share_status(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_cloudflare_quick_tunnel_url() {
        let sample = "2026-12-05 INF |  https://bright-forest-1234.trycloudflare.com  |";
        assert_eq!(
            extract_trycloudflare_url(sample),
            Some("https://bright-forest-1234.trycloudflare.com".to_string())
        );
    }
}
