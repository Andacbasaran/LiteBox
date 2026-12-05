import Foundation

struct PhpConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var version: String
    var port: Int
    var memory_limit: String
    var docroot: String?
    var xdebug: Bool?
    var custom_ini: String?
}

struct WorkerConfig: Codable, Sendable, Hashable, Identifiable {
    var id: String { "\(name)-\(command)" }
    var name: String
    var command: String
    var enabled: Bool
    var port: Int?
    var domain: String?
}

struct GlobalSettings: Codable, Sendable, Equatable {
    var allow_lan_access: Bool
    var ram_profile: String?
}

struct MysqlConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
    var buffer_pool_size: String
    var database: String
    var datadir: String?
    var version: String?
    var root_password: String?
}

struct PostgresConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
    var shared_buffers: String
    var database: String
    var user: String
    var version: String?
    var password: String?
}

struct RedisConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
    var maxmemory: String
}

struct MailpitConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var smtp_port: Int
    var ui_port: Int
}

struct PhpMyAdminConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
}

struct MinioConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
    var console_port: Int
    var access_key: String
    var secret_key: String
}

struct MeilisearchConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
    var master_key: String?
}

struct ProjectConfig: Codable, Sendable, Identifiable, Hashable {
    var id: String
    var name: String
    var path: String
    var domain: String?
    var auto_sleep_minutes: Int
    var php: PhpConfig
    var mysql: MysqlConfig
    var postgres: PostgresConfig
    var redis: RedisConfig
    var mailpit: MailpitConfig
    var phpmyadmin: PhpMyAdminConfig
    var minio: MinioConfig?
    var meilisearch: MeilisearchConfig?
    var workers: [WorkerConfig]?
}

struct ProcessMetrics: Codable, Sendable, Hashable {
    var running: Bool
    var pid: Int?
    var rss_mb: Double
    var cpu_percent: Double
    var uptime: String
}

struct HostVmUsage: Codable, Sendable, Hashable {
    var running: Bool
    var runtime_name: String
    var rss_mb: Double
    var process_count: Int

    static let empty = HostVmUsage(running: false, runtime_name: "", rss_mb: 0, process_count: 0)
}

struct ServiceStatus: Codable, Sendable, Identifiable, Hashable {
    var id: String { name }
    var name: String
    var enabled: Bool
    var port: Int
    var memory_limit: String
    var endpoint: String
    var port_conflict: Bool
    var port_conflict_owner: String?
    var metrics: ProcessMetrics
}

struct ProjectStatus: Codable, Sendable, Identifiable, Hashable {
    var id: String { config.id }
    var config: ProjectConfig
    var data_dir: String
    var disk_mb: Double
    var total_ram_mb: Double
    var running_services: Int
    var env_snippet: String
    var framework: String?
    var services: [ServiceStatus]
}

struct GlobalStatus: Codable, Sendable, Equatable {
    var total_ram_mb: Double
    var total_disk_mb: Double
    var running_projects: Int
    var host_vm: HostVmUsage
    var projects: [ProjectStatus]

    static let empty = GlobalStatus(
        total_ram_mb: 0,
        total_disk_mb: 0,
        running_projects: 0,
        host_vm: .empty,
        projects: []
    )
}

struct BinaryInfo: Codable, Sendable, Identifiable, Hashable {
    var id: String { "\(name)-\(brew_formula)-\(path)" }
    var name: String
    var version: String
    var path: String
    var installed: Bool
    var brew_formula: String
}

struct RuntimeReport: Codable, Sendable {
    var brew_installed: Bool
    var brew_path: String?
    var php_versions: [BinaryInfo]
    var php_extensions: [String]?
    var mysql: BinaryInfo
    var mysql_versions: [BinaryInfo]?
    var postgres: BinaryInfo
    var postgres_versions: [BinaryInfo]?
    var redis: BinaryInfo
    var mailpit: BinaryInfo
    var phpmyadmin: BinaryInfo
    var minio: BinaryInfo?
    var meilisearch: BinaryInfo?
    var cloudflared: BinaryInfo?
}

struct SyncHostsResponse: Codable, Sendable {
    var ok: Bool
    var domains: [String]
}

struct DockerCompatStatus: Codable, Sendable {
    var installed: Bool
    var bin_dir: String
    var in_path: Bool
}

struct McpClientStatus: Codable, Sendable, Identifiable, Hashable {
    var id: String
    var name: String
    var config_path: String
    var detected: Bool
    var installed: Bool
}

struct McpInstallStatus: Codable, Sendable {
    var installed: Bool
    var command: String
    var installed_count: Int
    var detected_count: Int
    var clients: [McpClientStatus]
}

struct Port80HelperStatus: Codable, Sendable {
    var ok: Bool
    var installed: Bool
    var outdated: Bool?
}

struct TlsHelperStatus: Codable, Sendable {
    var ok: Bool
    var installed: Bool
    var cert_exists: Bool
    var cert_path: String
    var mkcert_available: Bool
}

struct DnsHelperStatus: Codable, Sendable {
    var ok: Bool
    var installed: Bool
    var resolver_configured: Bool
    var listen_addr: String
    var tld: String
}

struct SnapshotInfo: Codable, Sendable, Identifiable, Hashable {
    var id: String
    var filename: String
    var path: String
    var engine: String
    var label: String
    var size_bytes: UInt64
    var created_unix: UInt64
}

struct ShareStatus: Codable, Sendable, Hashable {
    var active: Bool
    var url: String?
    var pid: Int?
    var target_url: String
    var cloudflared_installed: Bool
}

struct LogsResponse: Codable, Sendable {
    var ok: Bool
    var logs: String
}

struct DbActionResponse: Codable, Sendable {
    var ok: Bool
    var message: String
}

struct ErrorEnvelope: Codable, Sendable {
    var ok: Bool?
    var error: String?
}

struct DockerContainerRef: Codable, Sendable, Identifiable, Hashable {
    var id: String
    var name: String
    var image: String
    var service_kind: String
    var running: Bool
    var host_port: Int?
    var db_name: String?
}

struct DockerMigrationCandidate: Codable, Sendable, Identifiable, Hashable {
    var id: String
    var name: String
    var config: ProjectConfig
    var containers: [DockerContainerRef]
    var has_live_db: Bool
    var notes: [String]
}

struct SkippedContainer: Codable, Sendable, Identifiable, Hashable {
    var id: String { "\(name)-\(image)" }
    var name: String
    var image: String
    var reason: String
}

struct DockerScanReport: Codable, Sendable {
    var docker_available: Bool
    var runtime_name: String
    var runtime_ram_mb: Double
    var candidates: [DockerMigrationCandidate]
    var skipped: [SkippedContainer]
}

struct DockerMigrationResult: Codable, Sendable {
    var ok: Bool
    var migrated_ids: [String]
    var db_imported: [String]
    var env_updated: [String]?
    var stopped_vm: Bool
    var started_ids: [String]
    var warnings: [String]
}
