use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProcessMetrics {
    pub running: bool,
    pub pid: Option<u32>,
    pub rss_mb: f64,
    pub cpu_percent: f64,
    pub uptime: String,
}

pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: libc::kill with signal 0 only checks process existence without sending a signal.
    let res = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if res == 0 {
        return true;
    }
    let err = std::io::Error::last_os_error();
    err.raw_os_error() == Some(libc::EPERM)
}

pub fn read_pid_file(path: &Path) -> Option<u32> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
}

pub fn get_process_metrics(pid: u32) -> ProcessMetrics {
    if !is_pid_alive(pid) {
        return ProcessMetrics::default();
    }

    let output = Command::new("/bin/ps")
        .args(["-o", "rss=,pcpu=,etime=", "-p", &pid.to_string()])
        .output();

    if let Ok(out) = output {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let line = text.trim();
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 {
                let rss_kb: f64 = parts[0].parse().unwrap_or(0.0);
                let cpu: f64 = parts[1].parse().unwrap_or(0.0);
                let etime = parts[2].to_string();
                return ProcessMetrics {
                    running: true,
                    pid: Some(pid),
                    rss_mb: (rss_kb / 1024.0 * 10.0).round() / 10.0,
                    cpu_percent: (cpu * 10.0).round() / 10.0,
                    uptime: etime,
                };
            }
        }
    }

    ProcessMetrics {
        running: true,
        pid: Some(pid),
        rss_mb: 0.0,
        cpu_percent: 0.0,
        uptime: "00:00".to_string(),
    }
}

pub fn dir_size_bytes(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    total += dir_size_bytes(&p);
                } else {
                    total += meta.len();
                }
            }
        }
    }
    total
}

pub fn dir_size_mb(path: &Path) -> f64 {
    let bytes = dir_size_bytes(path) as f64;
    (bytes / (1024.0 * 1024.0) * 10.0).round() / 10.0
}
