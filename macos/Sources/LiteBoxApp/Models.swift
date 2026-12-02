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

struct RedisConfig: Codable, Sendable, Hashable {
    var enabled: Bool
    var port: Int
    var maxmemory: String
}

struct ProjectConfig: Codable, Sendable, Identifiable, Hashable {
    var id: String
    var name: String
    var path: String
    var auto_sleep_minutes: Int
    var php: PhpConfig
    var mysql: MysqlConfig
    var redis: RedisConfig
}

struct ProcessMetrics: Codable, Sendable, Hashable {
    var running: Bool
    var pid: Int?
    var rss_mb: Double
    var cpu_percent: Double
    var uptime: String
}

struct ServiceStatus: Codable, Sendable, Identifiable, Hashable {
    var id: String { name }
    var name: String
    var enabled: Bool
    var port: Int
    var memory_limit: String
    var endpoint: String
    var metrics: ProcessMetrics
}

struct ProjectStatus: Codable, Sendable, Identifiable, Hashable {
    var id: String { config.id }
    var config: ProjectConfig
    var data_dir: String
    var disk_mb: Double
    var total_ram_mb: Double
    var running_services: Int
    var services: [ServiceStatus]
}

struct GlobalStatus: Codable, Sendable {
    var total_ram_mb: Double
    var total_disk_mb: Double
    var running_projects: Int
    var projects: [ProjectStatus]

    static let empty = GlobalStatus(
        total_ram_mb: 0,
        total_disk_mb: 0,
        running_projects: 0,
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
    var redis: BinaryInfo
}

struct LogsResponse: Codable, Sendable {
    var ok: Bool
    var logs: String
}

struct ErrorEnvelope: Codable, Sendable {
    var ok: Bool?
    var error: String?
}
