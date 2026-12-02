import Foundation

struct PhpConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var version: String
    var port: Int
    var memory_limit: String
    var docroot: String?
}

struct MysqlConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
    var buffer_pool_size: String
    var database: String
}

struct PostgresConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
    var shared_buffers: String
    var database: String
    var user: String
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

struct ProjectConfig: Codable, Sendable, Identifiable, Hashable {
    var id: String
    var name: String
    var path: String
    var auto_sleep_minutes: Int
    var php: PhpConfig
    var mysql: MysqlConfig
    var postgres: PostgresConfig
    var redis: RedisConfig
    var mailpit: MailpitConfig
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
    var services: [ServiceStatus]
}

struct GlobalStatus: Codable, Sendable {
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
    var mysql: BinaryInfo
    var postgres: BinaryInfo
    var redis: BinaryInfo
    var mailpit: BinaryInfo
}

struct LogsResponse: Codable, Sendable {
    var ok: Bool
    var logs: String
}

struct ErrorEnvelope: Codable, Sendable {
    var ok: Bool?
    var error: String?
}
