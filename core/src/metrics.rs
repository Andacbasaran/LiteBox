use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProcessMetrics {
    pub running: bool,
    pub pid: Option<u32>,
    pub rss_mb: f64,
    pub cpu_percent: f64,
    pub uptime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HostVmUsage {
    pub running: bool,
    pub runtime_name: String,
    pub rss_mb: f64,
    pub process_count: usize,
}

/// Single-pass snapshot of all running processes + detected VM hypervisor RAM.
/// Avoids spawning N separate `/bin/ps` processes on every poll cycle.
#[derive(Debug, Clone, Default)]
pub struct ProcessSnapshot {
    pub by_pid: HashMap<u32, ProcessMetrics>,
    pub comm_by_pid: HashMap<u32, String>,
    pub children_by_ppid: HashMap<u32, Vec<u32>>,
    pub host_vm: HostVmUsage,
}

impl ProcessSnapshot {
    pub fn capture() -> Self {
        let Ok(out) = Command::new("/bin/ps")
            .args(["-axo", "pid=,ppid=,rss=,pcpu=,etime=,comm="])
            .output()
        else {
            return Self::default();
        };
        if !out.status.success() {
            return Self::default();
        }

        let text = String::from_utf8_lossy(&out.stdout);
        let mut by_pid = HashMap::new();
        let mut comm_by_pid = HashMap::new();
        let mut children_by_ppid: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut total_vm_kb: f64 = 0.0;
        let mut vm_count: usize = 0;
        let mut has_docker = false;
        let mut has_orbstack = false;
        let mut has_lima = false;

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let mut parts = trimmed.split_whitespace();
            let Some(pid_str) = parts.next() else { continue };
            let Some(ppid_str) = parts.next() else { continue };
            let Some(rss_str) = parts.next() else { continue };
            let Some(cpu_str) = parts.next() else { continue };
            let Some(etime_str) = parts.next() else { continue };
            let comm: String = parts.collect::<Vec<&str>>().join(" ");

            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            let ppid = ppid_str.parse::<u32>().unwrap_or(0);
            let rss_kb: f64 = rss_str.parse().unwrap_or(0.0);
            let cpu: f64 = cpu_str.parse().unwrap_or(0.0);

            if ppid > 0 && ppid != pid {
                children_by_ppid.entry(ppid).or_default().push(pid);
            }

            comm_by_pid.insert(pid, comm.clone());

            by_pid.insert(
                pid,
                ProcessMetrics {
                    running: true,
                    pid: Some(pid),
                    rss_mb: (rss_kb / 1024.0 * 10.0).round() / 10.0,
                    cpu_percent: (cpu * 10.0).round() / 10.0,
                    uptime: etime_str.to_string(),
                },
            );

            let lower = comm.to_ascii_lowercase();
            if lower.contains("litebox") {
                continue;
            }
            let matched = if lower.contains("orbstack") {
                has_orbstack = true;
                true
            } else if lower.contains("docker")
                || lower.contains("vpnkit")
                || lower.contains("com.docker.")
            {
                has_docker = true;
                true
            } else if lower.contains("limactl")
                || lower.contains("colima")
                || lower.contains("qemu-system")
                || lower.contains("vfkit")
            {
                has_lima = true;
                true
            } else {
                false
            };

            if matched {
                total_vm_kb += rss_kb;
                vm_count += 1;
            }
        }

        let host_vm = if vm_count == 0 {
            HostVmUsage::default()
        } else {
            let mut names = Vec::new();
            if has_docker {
                names.push("Docker Desktop");
            }
            if has_orbstack {
                names.push("OrbStack");
            }
            if has_lima {
                names.push("Lima/Colima");
            }
            HostVmUsage {
                running: true,
                runtime_name: names.join(" + "),
                rss_mb: (total_vm_kb / 1024.0 * 10.0).round() / 10.0,
                process_count: vm_count,
            }
        };

        Self {
            by_pid,
            comm_by_pid,
            children_by_ppid,
            host_vm,
        }
    }

    /// Checks whether a PID matches the expected service binary name to prevent
    /// killing an unrelated macOS app if the OS recycled a stale PID after reboot/crash.
    pub fn pid_matches_service(&self, pid: u32, service: &str) -> bool {
        let Some(comm) = self.comm_by_pid.get(&pid) else {
            return false;
        };
        comm_matches_service(comm, service)
    }

    pub fn metrics_for_service(&self, pid: u32, service: &str) -> ProcessMetrics {
        if !self.by_pid.is_empty() && !self.pid_matches_service(pid, service) {
            return ProcessMetrics::default();
        }
        self.metrics_for(pid)
    }

    /// Returns metrics for `pid` aggregated with all descendant child processes
    /// (e.g. PHP_CLI_SERVER_WORKERS=4 workers, PostgreSQL backend workers).
    pub fn metrics_for(&self, pid: u32) -> ProcessMetrics {
        if let Some(root) = self.by_pid.get(&pid) {
            let mut total_rss = root.rss_mb;
            let mut total_cpu = root.cpu_percent;
            let mut stack = Vec::new();
            let mut visited = std::collections::HashSet::new();
            visited.insert(pid);
            if let Some(kids) = self.children_by_ppid.get(&pid) {
                stack.extend(kids.iter().copied());
            }
            while let Some(child_pid) = stack.pop() {
                if !visited.insert(child_pid) {
                    continue;
                }
                if let Some(cm) = self.by_pid.get(&child_pid) {
                    total_rss += cm.rss_mb;
                    total_cpu += cm.cpu_percent;
                }
                if let Some(kids) = self.children_by_ppid.get(&child_pid) {
                    stack.extend(kids.iter().copied());
                }
            }
            return ProcessMetrics {
                running: true,
                pid: Some(pid),
                rss_mb: (total_rss * 10.0).round() / 10.0,
                cpu_percent: (total_cpu * 10.0).round() / 10.0,
                uptime: root.uptime.clone(),
            };
        }
        if is_pid_alive(pid) {
            return ProcessMetrics {
                running: true,
                pid: Some(pid),
                rss_mb: 0.0,
                cpu_percent: 0.0,
                uptime: "00:00".to_string(),
            };
        }
        ProcessMetrics::default()
    }
}

pub fn comm_matches_service(comm: &str, service: &str) -> bool {
    let lower = comm.to_ascii_lowercase();
    if service.starts_with("worker:") || service.starts_with("worker_") {
        return !lower.is_empty();
    }
    match service {
        "php" | "phpmyadmin" => lower.contains("php"),
        "php_proxy" => lower.contains("litebox"),
        "mysql" => lower.contains("mysqld") || lower.contains("mariadbd"),
        "postgres" => lower.contains("postgres"),
        "redis" => lower.contains("redis"),
        "mailpit" => lower.contains("mailpit"),
        "minio" => lower.contains("minio"),
        "meilisearch" => lower.contains("meilisearch"),
        "share" => lower.contains("cloudflared"),
        _ => true,
    }
}

pub fn pid_matches_service_live(pid: u32, service: &str) -> bool {
    if !is_pid_alive(pid) {
        return false;
    }
    let Ok(out) = Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
    else {
        return true;
    };
    if !out.status.success() {
        return false;
    }
    let comm = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if comm.is_empty() {
        return false;
    }
    comm_matches_service(&comm, service)
}

/// Identifies which process currently listens on `port` (e.g. "mysqld (PID 1234)").
pub fn port_owner(port: u16) -> Option<String> {
    let out = Command::new("/usr/sbin/lsof")
        .args(["-nP", &format!("-iTCP:{}", port), "-sTCP:LISTEN"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    if let Some(line) = text.lines().nth(1) {
        let mut parts = line.split_whitespace();
        let cmd = parts.next()?;
        let pid = parts.next()?;
        return Some(format!("{} (PID {})", cmd, pid));
    }
    None
}

pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: libc::kill with signal 0 only checks process existence.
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

pub fn is_port_busy(port: u16) -> bool {
    if port >= 1024 {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(_) => return false,
            Err(e) if e.kind() == ErrorKind::AddrInUse => return true,
            Err(_) => {}
        }
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(40)).is_ok()
}

/// Detects live RAM consumed by Docker Desktop, OrbStack, Colima/Lima, or Podman VMs on macOS.
pub fn detect_host_vm_usage() -> HostVmUsage {
    ProcessSnapshot::capture().host_vm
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

/// Cached SSD size lookup stored in /tmp so UI polling avoids both walking
/// thousands of InnoDB/PostgreSQL files and writing cache files into ~/.litebox.
pub fn dir_size_mb_cached(path: &Path, ttl_secs: u64) -> f64 {
    let key: String = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("default")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    let cache_file = std::env::temp_dir().join(format!("litebox_disk_{}.cache", key));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    if let Ok(raw) = fs::read_to_string(&cache_file) {
        let mut parts = raw.trim().split(':');
        if let (Some(ts_s), Some(mb_s)) = (parts.next(), parts.next()) {
            if let (Ok(ts), Ok(mb)) = (ts_s.parse::<u64>(), mb_s.parse::<f64>()) {
                if now.saturating_sub(ts) < ttl_secs {
                    return mb;
                }
            }
        }
    }

    let mb = dir_size_mb(path);
    let _ = fs::write(&cache_file, format!("{}:{:.1}", now, mb));
    mb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_process_snapshot_aggregates_child_workers() {
        let mut by_pid = HashMap::new();
        by_pid.insert(
            100,
            ProcessMetrics {
                running: true,
                pid: Some(100),
                rss_mb: 20.0,
                cpu_percent: 1.5,
                uptime: "01:23".to_string(),
            },
        );
        by_pid.insert(
            101,
            ProcessMetrics {
                running: true,
                pid: Some(101),
                rss_mb: 15.2,
                cpu_percent: 0.5,
                uptime: "01:22".to_string(),
            },
        );
        by_pid.insert(
            102,
            ProcessMetrics {
                running: true,
                pid: Some(102),
                rss_mb: 14.8,
                cpu_percent: 0.3,
                uptime: "01:22".to_string(),
            },
        );
        let mut children_by_ppid = HashMap::new();
        children_by_ppid.insert(100, vec![101, 102]);

        let snap = ProcessSnapshot {
            by_pid,
            comm_by_pid: HashMap::new(),
            children_by_ppid,
            host_vm: HostVmUsage::default(),
        };
        let agg = snap.metrics_for(100);
        assert!(agg.running);
        assert_eq!(agg.rss_mb, 50.0);
        assert_eq!(agg.cpu_percent, 2.3);
        assert_eq!(agg.uptime, "01:23");
    }
}
