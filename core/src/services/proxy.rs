use crate::config::{bind_host, litebox_home, load_registry, routes_path};
use anyhow::{bail, Context, Result};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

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
        if let Some(ref domain) = p.domain {
            let clean = domain.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                if p.php.enabled {
                    let target_port = if p.php.port < 1024 {
                        18000u16.saturating_add(p.php.port)
                    } else {
                        p.php.port
                    };
                    routes.insert(clean.clone(), format!("127.0.0.1:{}", target_port));
                }
                if p.mailpit.enabled {
                    routes.insert(
                        format!("mail.{}", clean),
                        format!("127.0.0.1:{}", p.mailpit.ui_port),
                    );
                }
                if p.phpmyadmin.enabled {
                    routes.insert(
                        format!("pma.{}", clean),
                        format!("127.0.0.1:{}", p.phpmyadmin.port),
                    );
                }
                if p.minio.enabled {
                    routes.insert(
                        format!("s3.{}", clean),
                        format!("127.0.0.1:{}", p.minio.console_port),
                    );
                }
                if p.meilisearch.enabled {
                    routes.insert(
                        format!("search.{}", clean),
                        format!("127.0.0.1:{}", p.meilisearch.port),
                    );
                }
            }
        }
        for w in &p.workers {
            if !w.enabled {
                continue;
            }
            if let (Some(ref wdomain), Some(wport)) = (&w.domain, w.port) {
                let clean = wdomain.trim().to_ascii_lowercase();
                if !clean.is_empty() && wport > 0 {
                    routes.insert(clean, format!("127.0.0.1:{}", wport));
                }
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
        .context("Failed to update /etc/hosts")?;
    let _ = fs::remove_file(&tmp_hosts);
    if !osa.status.success() {
        bail!(
            "Failed to update /etc/hosts: {}",
            String::from_utf8_lossy(&osa.stderr)
        );
    }
    Ok(domains)
}

pub fn install_port80_helper() -> Result<()> {
    let self_bin = std::env::current_exe().context("Could not locate litebox binary")?;
    let routes_file = routes_path()?;
    let _ = sync_proxy_routes();
    let listen_addr = format!("{}:80", bind_host());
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
        <string>{2}</string>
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
        routes_file.display(),
        listen_addr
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

pub(crate) fn extract_http_host(buf: &[u8]) -> Option<String> {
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
        let _ = thread::Builder::new().stack_size(256 * 1024).spawn(move || {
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
            let Ok(t1) = thread::Builder::new().stack_size(256 * 1024).spawn(move || {
                let _ = std::io::copy(&mut client_r, &mut upstream_w);
                let _ = upstream_w.shutdown(std::net::Shutdown::Write);
            }) else {
                return;
            };
            let _ = std::io::copy(&mut upstream, &mut client_w);
            let _ = client_w.shutdown(std::net::Shutdown::Write);
            let _ = t1.join();
        });
    }
    Ok(())
}

pub const PORT443_PLIST: &str = "/Library/LaunchDaemons/com.abasaran.litebox.port443.plist";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TlsStatus {
    pub ok: bool,
    pub installed: bool,
    pub cert_exists: bool,
    pub cert_path: String,
    pub mkcert_available: bool,
}

pub fn certs_dir() -> Result<PathBuf> {
    let dir = litebox_home()?.join("certs");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn is_tls_helper_installed() -> bool {
    Path::new(PORT443_PLIST).exists()
}

fn find_mkcert() -> Option<PathBuf> {
    for p in ["/opt/homebrew/bin/mkcert", "/usr/local/bin/mkcert"] {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    None
}

fn find_openssl() -> Option<PathBuf> {
    for p in ["/opt/homebrew/bin/openssl", "/usr/local/bin/openssl", "/usr/bin/openssl"] {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    None
}

pub fn tls_status() -> Result<TlsStatus> {
    let dir = certs_dir()?;
    let cert_path = dir.join("litebox.pem");
    let key_path = dir.join("litebox-key.pem");
    Ok(TlsStatus {
        ok: true,
        installed: is_tls_helper_installed(),
        cert_exists: cert_path.is_file() && key_path.is_file(),
        cert_path: cert_path.to_string_lossy().to_string(),
        mkcert_available: find_mkcert().is_some(),
    })
}

fn collect_tls_domains() -> Vec<String> {
    let mut domains = vec!["localhost".to_string(), "*.test".to_string()];
    if let Ok(reg) = load_registry() {
        for p in reg.projects {
            if let Some(d) = p.domain {
                let clean = d.trim().to_ascii_lowercase();
                if !clean.is_empty() {
                    if !domains.contains(&clean) {
                        domains.push(clean.clone());
                    }
                    let wildcard_sub = format!("*.{}", clean);
                    if !domains.contains(&wildcard_sub) {
                        domains.push(wildcard_sub);
                    }
                }
            }
            for w in p.workers {
                if let Some(wd) = w.domain {
                    let clean = wd.trim().to_ascii_lowercase();
                    if !clean.is_empty() && !domains.contains(&clean) {
                        domains.push(clean);
                    }
                }
            }
        }
    }
    domains
}

/// Generates local TLS certificate & key in `~/.litebox/certs/`.
/// Uses `mkcert` when installed (automatically trusted across Safari, Chrome & Firefox),
/// otherwise creates a local Root CA + SAN leaf cert via `openssl`.
/// Returns `(cert_path, key_path, optional_ca_to_trust)`.
pub fn generate_local_tls_certs() -> Result<(PathBuf, PathBuf, Option<PathBuf>)> {
    let dir = certs_dir()?;
    let cert_path = dir.join("litebox.pem");
    let key_path = dir.join("litebox-key.pem");
    let domains = collect_tls_domains();

    if let Some(mkcert) = find_mkcert() {
        let _ = Command::new(&mkcert).arg("-install").status();
        let mut cmd = Command::new(&mkcert);
        cmd.arg("-cert-file")
            .arg(&cert_path)
            .arg("-key-file")
            .arg(&key_path);
        for d in &domains {
            cmd.arg(d);
        }
        cmd.arg("127.0.0.1");
        let out = cmd.output().context("mkcert failed to generate certificate")?;
        if !out.status.success() {
            bail!(
                "mkcert failed to generate certificate: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        return Ok((cert_path, key_path, None));
    }

    let openssl = find_openssl()
        .ok_or_else(|| anyhow::anyhow!("Neither mkcert nor openssl was found. Run 'brew install mkcert'."))?;
    let ca_cert = dir.join("litebox-ca.pem");
    let ca_key = dir.join("litebox-ca-key.pem");
    let csr_path = dir.join("litebox.csr");
    let ext_path = dir.join("litebox-ext.cnf");

    if !ca_cert.is_file() || !ca_key.is_file() {
        let out = Command::new(&openssl)
            .args([
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "3650",
                "-subj",
                "/CN=LiteBox Local Dev CA/O=LiteBox",
                "-keyout",
            ])
            .arg(&ca_key)
            .arg("-out")
            .arg(&ca_cert)
            .output()
            .context("Failed to generate local Root CA")?;
        if !out.status.success() {
            bail!(
                "Failed to generate local Root CA: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    let mut san_entries: Vec<String> = domains
        .iter()
        .enumerate()
        .map(|(i, d)| format!("DNS.{} = {}", i + 1, d))
        .collect();
    san_entries.push("IP.1 = 127.0.0.1".to_string());
    let ext_content = format!(
        "authorityKeyIdentifier=keyid,issuer\n\
         basicConstraints=CA:FALSE\n\
         keyUsage=digitalSignature,keyEncipherment\n\
         extendedKeyUsage=serverAuth\n\
         subjectAltName=@alt_names\n\n\
         [alt_names]\n{}\n",
        san_entries.join("\n")
    );
    fs::write(&ext_path, ext_content)?;

    let csr_out = Command::new(&openssl)
        .args([
            "req",
            "-new",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-subj",
            "/CN=localhost/O=LiteBox",
            "-keyout",
        ])
        .arg(&key_path)
        .arg("-out")
        .arg(&csr_path)
        .output()
        .context("Failed to generate TLS CSR")?;
    if !csr_out.status.success() {
        bail!(
            "Failed to generate TLS CSR: {}",
            String::from_utf8_lossy(&csr_out.stderr)
        );
    }

    let sign_out = Command::new(&openssl)
        .args(["x509", "-req", "-days", "825", "-CAcreateserial", "-in"])
        .arg(&csr_path)
        .arg("-CA")
        .arg(&ca_cert)
        .arg("-CAkey")
        .arg(&ca_key)
        .arg("-out")
        .arg(&cert_path)
        .arg("-extfile")
        .arg(&ext_path)
        .output()
        .context("Failed to sign TLS certificate")?;
    let _ = fs::remove_file(&csr_path);
    let _ = fs::remove_file(&ext_path);
    if !sign_out.status.success() {
        bail!(
            "Failed to sign TLS certificate: {}",
            String::from_utf8_lossy(&sign_out.stderr)
        );
    }

    Ok((cert_path, key_path, Some(ca_cert)))
}

pub fn install_tls_helper() -> Result<TlsStatus> {
    let self_bin = std::env::current_exe().context("Could not locate litebox binary")?;
    let routes_file = routes_path()?;
    let _ = sync_proxy_routes();
    let (cert_path, key_path, ca_to_trust) = generate_local_tls_certs()?;
    let listen_addr = format!("{}:443", bind_host());

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.abasaran.litebox.port443</string>
    <key>ProgramArguments</key>
    <array>
        <string>{0}</string>
        <string>proxy</string>
        <string>--listen</string>
        <string>{1}</string>
        <string>--target</string>
        <string>127.0.0.1:18080</string>
        <string>--routes</string>
        <string>{2}</string>
        <string>--tls-cert</string>
        <string>{3}</string>
        <string>--tls-key</string>
        <string>{4}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
</dict>
</plist>
"#,
        PORT80_HELPER_BIN,
        listen_addr,
        routes_file.display(),
        cert_path.display(),
        key_path.display(),
    );
    let tmp_plist = litebox_home()?.join("com.abasaran.litebox.port443.plist");
    fs::write(&tmp_plist, plist)?;

    let trust_part = if let Some(ref ca) = ca_to_trust {
        format!(
            " && (security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain '{}' 2>/dev/null || true)",
            ca.display().to_string().replace('\'', "'\\''")
        )
    } else {
        String::new()
    };

    let sh_cmd = format!(
        "mkdir -p /usr/local/libexec && cp '{}' '{}' && chmod 755 '{}' && cp '{}' '{}' && chown root:wheel '{}' && chmod 644 '{}'{} && (launchctl bootout system/com.abasaran.litebox.port443 2>/dev/null || true) && launchctl bootstrap system '{}'",
        self_bin.display().to_string().replace('\'', "'\\''"),
        PORT80_HELPER_BIN,
        PORT80_HELPER_BIN,
        tmp_plist.display().to_string().replace('\'', "'\\''"),
        PORT443_PLIST,
        PORT443_PLIST,
        PORT443_PLIST,
        trust_part,
        PORT443_PLIST,
    );
    let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{}\" with administrator privileges", escaped),
        ])
        .output()
        .context("Failed to install local HTTPS (Port 443) bridge")?;
    let _ = fs::remove_file(&tmp_plist);
    if !osa.status.success() {
        bail!(
            "Failed to install local HTTPS (Port 443) bridge: {}",
            String::from_utf8_lossy(&osa.stderr)
        );
    }
    thread::sleep(Duration::from_millis(300));
    tls_status()
}

pub fn uninstall_tls_helper() -> Result<TlsStatus> {
    let sh_cmd = format!(
        "(launchctl bootout system/com.abasaran.litebox.port443 2>/dev/null || true) && rm -f '{}'",
        PORT443_PLIST
    );
    let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{}\" with administrator privileges", escaped),
        ])
        .output()
        .context("Failed to uninstall local HTTPS (Port 443) bridge")?;
    if !osa.status.success() {
        bail!(
            "Failed to uninstall local HTTPS (Port 443) bridge: {}",
            String::from_utf8_lossy(&osa.stderr)
        );
    }
    tls_status()
}

fn load_tls_server_config(cert_path: &Path, key_path: &Path) -> Result<Arc<rustls::ServerConfig>> {
    let cert_file = File::open(cert_path)
        .with_context(|| format!("TLS sertifikası açılamadı: {}", cert_path.display()))?;
    let mut cert_reader = BufReader::new(cert_file);
    let certs: Vec<CertificateDer<'static>> = rustls_pemfile::certs(&mut cert_reader)
        .collect::<std::result::Result<Vec<_>, _>>()
        .context("TLS sertifikası okunamadı")?;
    if certs.is_empty() {
        bail!("TLS sertifika dosyası boş: {}", cert_path.display());
    }

    let key_file = File::open(key_path)
        .with_context(|| format!("TLS anahtarı açılamadı: {}", key_path.display()))?;
    let mut key_reader = BufReader::new(key_file);
    let key: PrivateKeyDer<'static> = rustls_pemfile::private_key(&mut key_reader)
        .context("TLS anahtarı okunamadı")?
        .ok_or_else(|| anyhow::anyhow!("TLS özel anahtarı bulunamadı: {}", key_path.display()))?;

    let config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .context("TLS ServerConfig oluşturulamadı")?;
    Ok(Arc::new(config))
}

fn handle_tls_client(
    mut client: std::net::TcpStream,
    tls_cfg: Arc<rustls::ServerConfig>,
    default_tgt: String,
    rpath: Option<PathBuf>,
    cache: Arc<Mutex<RouteCache>>,
) {
    let Ok(mut conn) = rustls::ServerConnection::new(tls_cfg) else {
        return;
    };
    let _ = client.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(5)));
    while conn.is_handshaking() {
        if conn.complete_io(&mut client).is_err() {
            return;
        }
    }

    let sni_host = conn.server_name().map(|s| s.to_ascii_lowercase());
    let mut initial_buf = [0u8; 4096];
    let mut n = 0usize;
    let _ = client.set_read_timeout(Some(Duration::from_millis(400)));
    {
        let mut tls_stream = rustls::Stream::new(&mut conn, &mut client);
        if let Ok(read_n) = tls_stream.read(&mut initial_buf) {
            n = read_n;
        }
    }

    let host_candidate = if n > 0 {
        extract_http_host(&initial_buf[..n]).or(sni_host)
    } else {
        sni_host
    };

    let mut resolved_tgt = default_tgt;
    if let Some(host) = host_candidate {
        if let Some(mapped) = resolve_cached_route(&cache, rpath.as_deref(), &host) {
            resolved_tgt = mapped;
        }
    }

    let Ok(mut upstream) = std::net::TcpStream::connect(&resolved_tgt) else {
        return;
    };
    if n > 0 && upstream.write_all(&initial_buf[..n]).is_err() {
        return;
    }

    let _ = client.set_read_timeout(None);
    let _ = client.set_write_timeout(None);
    if client.set_nonblocking(true).is_err() || upstream.set_nonblocking(true).is_err() {
        return;
    }

    let client_fd = client.as_raw_fd();
    let upstream_fd = upstream.as_raw_fd();
    let mut buf = [0u8; 16384];

    loop {
        let mut pfds = [
            libc::pollfd {
                fd: client_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: upstream_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: pfds is a valid 2-element array of pollfd structs.
        let rc = unsafe { libc::poll(pfds.as_mut_ptr(), 2, 30_000) };
        if rc <= 0 {
            break;
        }

        if (pfds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0 {
            match conn.read_tls(&mut client) {
                Ok(0) => break,
                Ok(_) => {
                    if conn.process_new_packets().is_err() {
                        break;
                    }
                    loop {
                        match conn.reader().read(&mut buf) {
                            Ok(0) => break,
                            Ok(k) => {
                                if write_all_nonblocking(&mut upstream, &buf[..k]).is_err() {
                                    return;
                                }
                            }
                            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(_) => return,
                        }
                    }
                }
                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }

        if (pfds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0 {
            match upstream.read(&mut buf) {
                Ok(0) => {
                    conn.send_close_notify();
                    let _ = flush_tls_nonblocking(&mut conn, &mut client);
                    break;
                }
                Ok(k) => {
                    if conn.writer().write_all(&buf[..k]).is_err()
                        || flush_tls_nonblocking(&mut conn, &mut client).is_err()
                    {
                        break;
                    }
                }
                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }

        if conn.wants_write() && flush_tls_nonblocking(&mut conn, &mut client).is_err() {
            break;
        }
    }
}

fn write_all_nonblocking(stream: &mut std::net::TcpStream, mut data: &[u8]) -> io::Result<()> {
    while !data.is_empty() {
        match stream.write(data) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "write zero")),
            Ok(n) => data = &data[n..],
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn flush_tls_nonblocking(
    conn: &mut rustls::ServerConnection,
    client: &mut std::net::TcpStream,
) -> io::Result<()> {
    while conn.wants_write() {
        match conn.write_tls(client) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "tls write zero")),
            Ok(_) => {}
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Host/SNI-aware TLS reverse proxy for local HTTPS (`.test` on Port 443).
pub fn run_tls_proxy(
    listen: &str,
    target: &str,
    routes_file: Option<&str>,
    cert_path: &Path,
    key_path: &Path,
) -> Result<()> {
    let tls_cfg = load_tls_server_config(cert_path, key_path)?;
    let listener = std::net::TcpListener::bind(listen)
        .with_context(|| format!("Failed to bind TLS proxy on {}", listen))?;
    let target_owned = target.to_string();
    let routes_path_owned = routes_file.map(PathBuf::from);
    let route_cache = Arc::new(Mutex::new(RouteCache {
        mtime: None,
        routes: HashMap::new(),
    }));
    for stream in listener.incoming().flatten() {
        let cfg = Arc::clone(&tls_cfg);
        let default_tgt = target_owned.clone();
        let rpath = routes_path_owned.clone();
        let cache = Arc::clone(&route_cache);
        let _ = thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || handle_tls_client(stream, cfg, default_tgt, rpath, cache));
    }
    Ok(())
}

