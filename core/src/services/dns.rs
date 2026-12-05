use crate::config::litebox_home;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::net::UdpSocket;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

pub const DNS_PLIST: &str = "/Library/LaunchDaemons/com.abasaran.litebox.dns.plist";
pub const DNS_RESOLVER_FILE: &str = "/etc/resolver/test";
pub const DNS_DEFAULT_LISTEN: &str = "127.0.0.1:15353";
pub const DNS_DEFAULT_PORT: u16 = 15353;
const HELPER_BIN: &str = "/usr/local/libexec/litebox-proxy";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsStatus {
    pub ok: bool,
    pub installed: bool,
    pub resolver_configured: bool,
    pub listen_addr: String,
    pub tld: String,
}

pub fn is_dns_helper_installed() -> bool {
    Path::new(DNS_PLIST).exists() && Path::new(DNS_RESOLVER_FILE).exists()
}

pub fn dns_status() -> DnsStatus {
    let plist_exists = Path::new(DNS_PLIST).exists();
    let resolver_exists = Path::new(DNS_RESOLVER_FILE).exists();
    DnsStatus {
        ok: true,
        installed: plist_exists && resolver_exists,
        resolver_configured: resolver_exists,
        listen_addr: DNS_DEFAULT_LISTEN.to_string(),
        tld: "test".to_string(),
    }
}

pub fn install_dns_helper() -> Result<DnsStatus> {
    let self_bin = std::env::current_exe().context("Could not locate litebox binary")?;
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.abasaran.litebox.dns</string>
    <key>ProgramArguments</key>
    <array>
        <string>{0}</string>
        <string>dns-server</string>
        <string>--listen</string>
        <string>{1}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
</dict>
</plist>
"#,
        HELPER_BIN, DNS_DEFAULT_LISTEN
    );

    let resolver_content = format!(
        "# Managed by LiteBox — resolves all *.test domains to 127.0.0.1\nnameserver 127.0.0.1\nport {}\n",
        DNS_DEFAULT_PORT
    );

    let home = litebox_home()?;
    let tmp_plist = home.join("com.abasaran.litebox.dns.plist");
    let tmp_resolver = home.join("resolver.test.tmp");
    fs::write(&tmp_plist, plist)?;
    fs::write(&tmp_resolver, resolver_content)?;

    let sh_cmd = format!(
        "mkdir -p /usr/local/libexec /etc/resolver && cp '{}' '{}' && chmod 755 '{}' && cp '{}' '{}' && chown root:wheel '{}' && chmod 644 '{}' && cp '{}' '{}' && chown root:wheel '{}' && chmod 644 '{}' && (launchctl bootout system/com.abasaran.litebox.dns 2>/dev/null || true) && launchctl bootstrap system '{}' && dscacheutil -flushcache && (killall -HUP mDNSResponder 2>/dev/null || true)",
        self_bin.display().to_string().replace('\'', "'\\''"),
        HELPER_BIN,
        HELPER_BIN,
        tmp_plist.display().to_string().replace('\'', "'\\''"),
        DNS_PLIST,
        DNS_PLIST,
        DNS_PLIST,
        tmp_resolver.display().to_string().replace('\'', "'\\''"),
        DNS_RESOLVER_FILE,
        DNS_RESOLVER_FILE,
        DNS_RESOLVER_FILE,
        DNS_PLIST,
    );
    let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{}\" with administrator privileges", escaped),
        ])
        .output()
        .context("Failed to install wildcard *.test DNS resolver")?;
    let _ = fs::remove_file(&tmp_plist);
    let _ = fs::remove_file(&tmp_resolver);

    if !osa.status.success() {
        bail!(
            "Failed to install wildcard *.test DNS resolver: {}",
            String::from_utf8_lossy(&osa.stderr)
        );
    }
    thread::sleep(Duration::from_millis(250));
    Ok(dns_status())
}

pub fn uninstall_dns_helper() -> Result<DnsStatus> {
    let sh_cmd = format!(
        "(launchctl bootout system/com.abasaran.litebox.dns 2>/dev/null || true) && rm -f '{}' '{}' && dscacheutil -flushcache && (killall -HUP mDNSResponder 2>/dev/null || true)",
        DNS_PLIST, DNS_RESOLVER_FILE
    );
    let escaped = sh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
    let osa = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            &format!("do shell script \"{}\" with administrator privileges", escaped),
        ])
        .output()
        .context("Failed to uninstall wildcard *.test DNS resolver")?;
    if !osa.status.success() {
        bail!(
            "Failed to uninstall wildcard *.test DNS resolver: {}",
            String::from_utf8_lossy(&osa.stderr)
        );
    }
    Ok(dns_status())
}

/// Parses QNAME starting at byte offset 12 in a DNS packet.
/// Returns `(lowercase_qname, next_offset)` where `next_offset` points to QTYPE.
fn parse_qname(packet: &[u8]) -> Option<(String, usize)> {
    if packet.len() < 12 {
        return None;
    }
    let mut pos = 12usize;
    let mut labels: Vec<String> = Vec::new();
    while pos < packet.len() {
        let len = packet[pos] as usize;
        pos += 1;
        if len == 0 {
            return Some((labels.join(".").to_ascii_lowercase(), pos));
        }
        // Reject compression pointers in query QNAME or out-of-bounds lengths
        if (len & 0xC0) != 0 || pos + len > packet.len() {
            return None;
        }
        let label = String::from_utf8_lossy(&packet[pos..pos + len]).to_string();
        labels.push(label);
        pos += len;
    }
    None
}

/// Builds an RFC 1035 DNS response for a single-question UDP query.
/// Resolves `*.test` (and `test`) A queries to `127.0.0.1`, returns NOERROR/NODATA
/// for AAAA or other record types on `*.test`, and NXDOMAIN for non-`.test` names.
pub fn build_dns_response(query: &[u8]) -> Option<Vec<u8>> {
    if query.len() < 12 {
        return None;
    }
    let (qname, qtype_pos) = parse_qname(query)?;
    if qtype_pos + 4 > query.len() {
        return None;
    }
    let qtype = u16::from_be_bytes([query[qtype_pos], query[qtype_pos + 1]]);
    let qclass = u16::from_be_bytes([query[qtype_pos + 2], query[qtype_pos + 3]]);
    let question_end = qtype_pos + 4;

    let is_test_domain = qname == "test" || qname.ends_with(".test");
    let rd = query[2] & 0x01; // preserve RD bit

    let mut resp = Vec::with_capacity(question_end + 16);
    // Transaction ID
    resp.extend_from_slice(&query[0..2]);

    if !is_test_domain {
        // QR=1, AA=1, RD=rd, RCODE=3 (NXDOMAIN)
        resp.push(0x84 | rd);
        resp.push(0x03);
        resp.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT
        resp.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
        resp.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
        resp.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT
        resp.extend_from_slice(&query[12..question_end]);
        return Some(resp);
    }

    if qtype == 1 && qclass == 1 {
        // Type A, Class IN -> 127.0.0.1
        resp.push(0x84 | rd);
        resp.push(0x00); // NOERROR
        resp.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT
        resp.extend_from_slice(&1u16.to_be_bytes()); // ANCOUNT
        resp.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
        resp.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT
        resp.extend_from_slice(&query[12..question_end]);

        // Answer RR: pointer to offset 12 (0xC00C)
        resp.extend_from_slice(&[0xC0, 0x0C]);
        resp.extend_from_slice(&1u16.to_be_bytes()); // TYPE A
        resp.extend_from_slice(&1u16.to_be_bytes()); // CLASS IN
        resp.extend_from_slice(&60u32.to_be_bytes()); // TTL 60s
        resp.extend_from_slice(&4u16.to_be_bytes()); // RDLENGTH 4
        resp.extend_from_slice(&[127, 0, 0, 1]); // 127.0.0.1
        Some(resp)
    } else {
        // Valid .test domain, non-A query (e.g. AAAA) -> NOERROR with 0 answers (NODATA)
        resp.push(0x84 | rd);
        resp.push(0x00);
        resp.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT
        resp.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
        resp.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
        resp.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT
        resp.extend_from_slice(&query[12..question_end]);
        Some(resp)
    }
}

/// Runs the lightweight UDP DNS server for `*.test` resolution.
pub fn run_dns_server(listen: &str) -> Result<()> {
    let socket = UdpSocket::bind(listen)
        .with_context(|| format!("Failed to bind LiteBox DNS server on {}", listen))?;
    let mut buf = [0u8; 512];
    loop {
        if let Ok((len, src)) = socket.recv_from(&mut buf) {
            if let Some(resp) = build_dns_response(&buf[..len]) {
                let _ = socket.send_to(&resp, src);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_query(domain: &str, qtype: u16) -> Vec<u8> {
        let mut pkt = vec![
            0x12, 0x34, // ID
            0x01, 0x00, // Flags (RD=1)
            0x00, 0x01, // QDCOUNT=1
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        for label in domain.split('.') {
            pkt.push(label.len() as u8);
            pkt.extend_from_slice(label.as_bytes());
        }
        pkt.push(0x00);
        pkt.extend_from_slice(&qtype.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes()); // IN
        pkt
    }

    #[test]
    fn resolves_test_and_subdomains_to_loopback() {
        let q = make_query("api.myapp.test", 1);
        let resp = build_dns_response(&q).expect("valid response");
        assert_eq!(&resp[0..2], &[0x12, 0x34]);
        assert_eq!(resp[3] & 0x0F, 0); // NOERROR
        assert_eq!(u16::from_be_bytes([resp[6], resp[7]]), 1); // ANCOUNT=1
        assert_eq!(&resp[resp.len() - 4..], &[127, 0, 0, 1]);
    }

    #[test]
    fn returns_nodata_for_aaaa_on_test() {
        let q = make_query("myapp.test", 28);
        let resp = build_dns_response(&q).expect("valid response");
        assert_eq!(resp[3] & 0x0F, 0); // NOERROR
        assert_eq!(u16::from_be_bytes([resp[6], resp[7]]), 0); // ANCOUNT=0
    }

    #[test]
    fn returns_nxdomain_for_other_tlds() {
        let q = make_query("example.com", 1);
        let resp = build_dns_response(&q).expect("valid response");
        assert_eq!(resp[3] & 0x0F, 3); // NXDOMAIN
    }
}
