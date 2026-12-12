import Foundation
import SwiftUI
import AppKit

enum SidebarSelection: Hashable {
    case overview
    case project(String)
    case runtimes
}

struct RamSample: Identifiable {
    let id = UUID()
    let date: Date
    let litebox: Double
    let vm: Double
}

@MainActor
final class AppState: ObservableObject {
    static weak var shared: AppState?

    @Published var globalStatus: GlobalStatus = .empty
    @Published var runtimeReport: RuntimeReport?
    @Published var selection: SidebarSelection? = .overview {
        didSet { updateLogWatcher() }
    }
    @Published var logsText: String = ""
    @Published var selectedLogService: String = "all" {
        didSet { updateLogWatcher() }
    }
    @Published var autoRefreshLogs: Bool = false {
        didSet { updateLogWatcher() }
    }
    @Published var isBusy: Bool = false
    @Published var busyLabel: String = ""
    @Published var errorMessage: String?
    @Published var toastMessage: String?
    @Published var showingNewProjectSheet: Bool = false
    @Published var showingDockerImportSheet: Bool = false
    @Published var showingCommandPalette: Bool = false
    @Published var editingProject: ProjectConfig?
    @Published var snapshotsByProject: [String: [SnapshotInfo]] = [:]
    @Published var shareStatusByProject: [String: ShareStatus] = [:]
    @Published var ramHistory: [RamSample] = []
    @AppStorage("autoSleepEnabled") var autoSleepEnabled: Bool = false
    @AppStorage("stopServicesOnQuit") var stopServicesOnQuit: Bool = false
    @AppStorage("didAutoSetupDockerCompat") var didAutoSetupDockerCompat: Bool = false
    @AppStorage("didAutoSetupMcp") var didAutoSetupMcp: Bool = false

    private var pollTask: Task<Void, Never>?
    private var tickCounter: Int = 0
    private var isRefreshingStatus: Bool = false
    private let logWatcher = LogFileWatcher()
    private var activeObserver: NSObjectProtocol?
    private var terminateObserver: NSObjectProtocol?

    init() {
        Self.shared = self
        startPolling()
        activeObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, !self.isBusy else { return }
                await self.refreshStatus()
            }
        }
        terminateObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.stopServicesOnQuit, self.globalStatus.running_projects > 0 else { return }
                if let bin = CoreBridge.shared.resolveBinaryURL() {
                    let proc = Process()
                    proc.executableURL = bin
                    proc.arguments = ["down-all"]
                    try? proc.run()
                    proc.waitUntilExit()
                }
            }
        }
        Task {
            if !didAutoSetupDockerCompat {
                didAutoSetupDockerCompat = true
                _ = try? await CoreBridge.shared.run(["docker-compat", "install"], as: DockerCompatStatus.self)
            }
            if !didAutoSetupMcp {
                didAutoSetupMcp = true
                _ = try? await CoreBridge.shared.run(["mcp", "install"], as: McpInstallStatus.self)
            }
            await refreshAll()
            if let first = globalStatus.projects.first {
                selection = .project(first.id)
                await loadLogs(for: first.id)
            }
        }
    }

    deinit {
        pollTask?.cancel()
        logWatcher.stop()
        if let activeObserver { NotificationCenter.default.removeObserver(activeObserver) }
        if let terminateObserver { NotificationCenter.default.removeObserver(terminateObserver) }
    }

    private func updateLogWatcher() {
        guard autoRefreshLogs, case .project(let pid) = selection else {
            logWatcher.stop()
            return
        }
        let service = selectedLogService
        logWatcher.watch(projectId: pid, service: service) { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.autoRefreshLogs, case .project(let currentPid) = self.selection, currentPid == pid else {
                    return
                }
                await self.loadLogs(for: pid)
            }
        }
    }

    func showToast(_ message: String) {
        toastMessage = message
        Task {
            try? await Task.sleep(nanoseconds: 2_500_000_000)
            if self.toastMessage == message {
                self.toastMessage = nil
            }
        }
    }

    func startPolling() {
        pollTask?.cancel()
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                let isActive = NSApp?.isActive ?? false
                let hasRunning = (self?.globalStatus.running_projects ?? 0) > 0
                let intervalNs: UInt64
                if isActive {
                    intervalNs = hasRunning ? 3_000_000_000 : 6_000_000_000
                } else {
                    // Battery-friendly background cadence when app is hidden / menu-bar only
                    intervalNs = hasRunning ? 20_000_000_000 : 45_000_000_000
                }
                try? await Task.sleep(nanoseconds: intervalNs)
                guard let self else { break }
                if !self.isBusy {
                    await self.refreshStatus()
                    self.tickCounter += 1
                    // Run auto-sleep check only when explicitly enabled in Settings
                    if self.autoSleepEnabled && self.tickCounter % 5 == 0 {
                        _ = try? await CoreBridge.shared.runRaw(["sleep-check"])
                    }
                }
            }
        }
    }

    func refreshAll() async {
        await refreshStatus()
        await refreshRuntimes()
    }

    func refreshStatus() async {
        guard !isRefreshingStatus else { return }
        isRefreshingStatus = true
        defer { isRefreshingStatus = false }
        do {
            let status = try await CoreBridge.shared.run(["status"], as: GlobalStatus.self, timeoutSeconds: 20)
            if self.globalStatus != status {
                self.globalStatus = status
            }
            ramHistory.append(RamSample(
                date: Date(),
                litebox: status.total_ram_mb,
                vm: status.host_vm.running ? status.host_vm.rss_mb : 0
            ))
            if ramHistory.count > 60 {
                ramHistory.removeFirst(ramHistory.count - 60)
            }
            if case .project(let pid) = selection,
               !status.projects.contains(where: { $0.id == pid }) {
                selection = status.projects.first.map { .project($0.id) } ?? .runtimes
            }
        } catch {
            self.errorMessage = error.localizedDescription
        }
    }

    func refreshRuntimes() async {
        do {
            let report = try await CoreBridge.shared.run(["detect"], as: RuntimeReport.self)
            self.runtimeReport = report
        } catch {
            self.errorMessage = error.localizedDescription
        }
    }

    func startProject(_ projectId: String) async {
        await performAction("Servisler başlatılıyor...") {
            _ = try await CoreBridge.shared.run(["up", projectId], as: ProjectStatus.self)
            await self.refreshStatus()
            await self.loadLogs(for: projectId)
            self.showToast("Servisler başlatıldı")
        }
    }

    func stopProject(_ projectId: String) async {
        await performAction("Servisler durduruluyor...") {
            _ = try await CoreBridge.shared.run(["down", projectId], as: ProjectStatus.self)
            await self.refreshStatus()
            self.showToast("Servisler durduruldu — 0 MB RAM")
        }
    }

    func restartProject(_ projectId: String) async {
        await performAction("Yeniden başlatılıyor...") {
            _ = try await CoreBridge.shared.run(["restart", projectId], as: ProjectStatus.self)
            await self.refreshStatus()
            await self.loadLogs(for: projectId)
        }
    }

    func toggleService(projectId: String, service: String, currentlyRunning: Bool) async {
        let label = currentlyRunning ? "\(service.uppercased()) durduruluyor..." : "\(service.uppercased()) başlatılıyor..."
        await performAction(label) {
            let cmd = currentlyRunning ? "down" : "up"
            _ = try await CoreBridge.shared.run([cmd, projectId, "--service", service], as: ProjectStatus.self)
            await self.refreshStatus()
            await self.loadLogs(for: projectId)
        }
    }

    func stopAll() async {
        await performAction("Tüm servisler durduruluyor...") {
            _ = try await CoreBridge.shared.runRaw(["down-all"])
            await self.refreshStatus()
            self.showToast("Tüm LiteBox servisleri durduruldu")
        }
    }

    func scanDocker(includeStopped: Bool = false) async throws -> DockerScanReport {
        var args = ["scan-docker"]
        if includeStopped { args.append("--all") }
        return try await CoreBridge.shared.run(args, as: DockerScanReport.self)
    }

    func migrateFromDocker(
        ids: [String],
        includeStopped: Bool,
        migrateDb: Bool,
        stopVm: Bool,
        startAfter: Bool,
        updateEnv: Bool = true,
        onProgress: (@MainActor @Sendable (String) -> Void)? = nil
    ) async -> DockerMigrationResult? {
        var result: DockerMigrationResult?
        await performAction("Docker / OrbStack projeleri aktarılıyor…") {
            var args = [
                "migrate-docker",
                "--ids", ids.joined(separator: ","),
                "--migrate-db", migrateDb ? "true" : "false",
                "--stop-vm", stopVm ? "true" : "false",
                "--start-after", startAfter ? "true" : "false",
                "--update-env", updateEnv ? "true" : "false"
            ]
            if includeStopped { args.append("--all") }
            let res: DockerMigrationResult
            if let onProgress {
                res = try await CoreBridge.shared.runStreaming(args, as: DockerMigrationResult.self) { line in
                    Task { @MainActor in
                        onProgress(line)
                    }
                }
            } else {
                res = try await CoreBridge.shared.run(args, as: DockerMigrationResult.self)
            }
            result = res
            await self.refreshStatus()
            if let first = res.migrated_ids.first {
                self.selection = .project(first)
            }
            let suffix = res.stopped_vm ? " · VM kapatıldı" : ""
            self.showToast("\(res.migrated_ids.count) proje aktarıldı\(suffix)")
        }
        return result
    }

    func importDockerCompose() {
        let panel = NSOpenPanel()
        panel.title = "docker-compose.yml içeren klasörü veya dosyayı seç"
        panel.canChooseDirectories = true
        panel.canChooseFiles = true
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            Task {
                await performAction("docker-compose.yml içe aktarılıyor...") {
                    let saved = try await CoreBridge.shared.run(
                        ["import-compose", url.path],
                        as: ProjectConfig.self
                    )
                    await self.refreshStatus()
                    self.selection = .project(saved.id)
                    self.showToast("'\(saved.name)' Docker Compose'dan aktarıldı!")
                }
            }
        }
    }

    func saveProject(
        id: String = "",
        name: String,
        path: String,
        domain: String = "",
        autoSleepMinutes: Int,
        phpEnabled: Bool,
        phpVersion: String,
        phpPort: Int,
        phpMemory: String,
        docroot: String,
        phpXdebug: Bool = false,
        phpCustomIni: String = "",
        mysqlEnabled: Bool,
        mysqlPort: Int,
        mysqlBufferPool: String,
        mysqlDb: String,
        postgresEnabled: Bool,
        postgresPort: Int,
        postgresSharedBuffers: String,
        postgresDb: String,
        postgresUser: String,
        redisEnabled: Bool,
        redisPort: Int,
        redisMaxmemory: String,
        mailpitEnabled: Bool,
        mailpitSmtpPort: Int,
        mailpitUiPort: Int,
        phpmyadminEnabled: Bool,
        phpmyadminPort: Int,
        minioEnabled: Bool = false,
        minioPort: Int = 9000,
        minioConsolePort: Int = 9001,
        meilisearchEnabled: Bool = false,
        meilisearchPort: Int = 7700,
        workers: [WorkerConfig] = []
    ) async {
        await performAction("Proje kaydediliyor...") {
            var args = [
                "add",
                "--name", name,
                "--path", path,
                "--auto-sleep", String(autoSleepMinutes),
                "--php", phpEnabled ? "true" : "false",
                "--php-version", phpVersion,
                "--php-port", String(phpPort),
                "--php-memory", phpMemory,
                "--php-xdebug", phpXdebug ? "true" : "false",
                "--mysql", mysqlEnabled ? "true" : "false",
                "--mysql-port", String(mysqlPort),
                "--mysql-buffer-pool", mysqlBufferPool,
                "--mysql-db", mysqlDb,
                "--postgres", postgresEnabled ? "true" : "false",
                "--postgres-port", String(postgresPort),
                "--postgres-shared-buffers", postgresSharedBuffers,
                "--postgres-db", postgresDb,
                "--postgres-user", postgresUser,
                "--redis", redisEnabled ? "true" : "false",
                "--redis-port", String(redisPort),
                "--redis-maxmemory", redisMaxmemory,
                "--mailpit", mailpitEnabled ? "true" : "false",
                "--mailpit-smtp-port", String(mailpitSmtpPort),
                "--mailpit-ui-port", String(mailpitUiPort),
                "--phpmyadmin", phpmyadminEnabled ? "true" : "false",
                "--phpmyadmin-port", String(phpmyadminPort),
                "--minio", minioEnabled ? "true" : "false",
                "--minio-port", String(minioPort),
                "--minio-console-port", String(minioConsolePort),
                "--meilisearch", meilisearchEnabled ? "true" : "false",
                "--meilisearch-port", String(meilisearchPort)
            ]
            if !id.isEmpty {
                args.append(contentsOf: ["--id", id])
            }
            let trimmedDomain = domain.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmedDomain.isEmpty {
                args.append(contentsOf: ["--domain", trimmedDomain])
            }
            let trimmedDocroot = docroot.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmedDocroot.isEmpty {
                args.append(contentsOf: ["--docroot", trimmedDocroot])
            }
            let trimmedIni = phpCustomIni.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmedIni.isEmpty {
                args.append(contentsOf: ["--php-custom-ini", trimmedIni])
            }
            if let workersData = try? JSONEncoder().encode(workers),
               let workersJSON = String(data: workersData, encoding: .utf8) {
                args.append(contentsOf: ["--workers-json", workersJSON])
            }
            let saved = try await CoreBridge.shared.run(args, as: ProjectConfig.self)
            await self.refreshStatus()
            self.selection = .project(saved.id)
            self.showToast("'\(saved.name)' kaydedildi")
        }
    }

    func syncHosts() async {
        await performAction("/etc/hosts ve .test rotaları güncelleniyor…") {
            let res = try await CoreBridge.shared.run(["sync-hosts"], as: SyncHostsResponse.self)
            self.showToast("\(res.domains.count) .test alan adı /etc/hosts ile senkronize edildi")
        }
    }

    func removeProject(_ projectId: String, deleteData: Bool) async {
        await performAction("Proje kaldırılıyor...") {
            var args = ["remove", projectId]
            if deleteData {
                args.append("--delete-data")
            }
            _ = try await CoreBridge.shared.runRaw(args)
            await self.refreshStatus()
        }
    }

    func installFormula(_ formula: String) async {
        await performAction("Homebrew ile \(formula) kuruluyor...") {
            _ = try await CoreBridge.shared.runRaw(["install", formula], timeoutSeconds: 600)
            await self.refreshRuntimes()
            self.showToast("\(formula) kuruldu!")
        }
    }

    func loadLogs(for projectId: String) async {
        do {
            let res = try await CoreBridge.shared.run(
                ["logs", projectId, "--service", selectedLogService, "--lines", "120"],
                as: LogsResponse.self
            )
            self.logsText = res.logs.isEmpty ? "Henüz log kaydı yok." : res.logs
        } catch {
            self.logsText = "Loglar okunamadı: \(error.localizedDescription)"
        }
    }

    func clearLogs(for projectId: String) async {
        do {
            _ = try await CoreBridge.shared.runRaw(["clear-logs", projectId, "--service", selectedLogService])
            self.logsText = "Loglar temizlendi."
        } catch {
            self.errorMessage = error.localizedDescription
        }
    }

    func fixPorts(_ projectId: String) async {
        await performAction("Çakışan portlar çözülüyor…") {
            _ = try await CoreBridge.shared.run(["fix-ports", projectId], as: ProjectConfig.self)
            await self.refreshStatus()
            self.showToast("Çakışan portlar otomatik güncellendi")
        }
    }

    func dumpDatabase(project: ProjectStatus, compressed: Bool = false, engine: String? = nil) {
        let resolvedEngine = engine ?? (project.config.mysql.enabled ? "mysql" : "postgres")
        let panel = NSSavePanel()
        panel.title = compressed ? "Sıkıştırılmış Veritabanı Yedeğini Kaydet (.sql.gz)" : "Veritabanı Yedeğini Kaydet (.sql)"
        let dbName = resolvedEngine == "postgres" ? project.config.postgres.database : project.config.mysql.database
        let stamp = ISO8601DateFormatter().string(from: Date()).prefix(10)
        let ext = compressed ? "sql.gz" : "sql"
        panel.nameFieldStringValue = "\(project.id)-\(resolvedEngine)-\(dbName)-\(stamp).\(ext)"
        panel.canCreateDirectories = true
        if panel.runModal() == .OK, let url = panel.url {
            Task {
                await performAction("Veritabanı yedekleniyor…") {
                    let res = try await CoreBridge.shared.run(
                        ["db-dump", project.id, "--out", url.path, "--engine", resolvedEngine],
                        as: DbActionResponse.self,
                        timeoutSeconds: 600
                    )
                    self.showToast(res.message)
                }
            }
        }
    }

    func importDatabase(project: ProjectStatus, engine: String? = nil) {
        let resolvedEngine = engine ?? (project.config.mysql.enabled ? "mysql" : "postgres")
        let panel = NSOpenPanel()
        panel.title = "İçe Aktarılacak .sql veya .sql.gz Dosyasını Seç"
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            Task {
                await performAction("SQL dosyası içe aktarılıyor…") {
                    let res = try await CoreBridge.shared.run(
                        ["db-import", project.id, "--file", url.path, "--engine", resolvedEngine],
                        as: DbActionResponse.self,
                        timeoutSeconds: 600
                    )
                    await self.refreshStatus()
                    self.showToast(res.message)
                }
            }
        }
    }

    func loadSnapshots(for projectId: String) async {
        if let list = try? await CoreBridge.shared.run(["snapshot", "list", projectId], as: [SnapshotInfo].self) {
            snapshotsByProject[projectId] = list
        }
    }

    func createSnapshot(projectId: String, label: String = "", engine: String? = nil) async {
        await performAction(L10n.t("Snapshot oluşturuluyor…", en: "Creating snapshot…")) {
            var args = ["snapshot", "create", projectId]
            if !label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                args.append(contentsOf: ["--label", label.trimmingCharacters(in: .whitespacesAndNewlines)])
            }
            if let engine {
                args.append(contentsOf: ["--engine", engine])
            }
            let info = try await CoreBridge.shared.run(args, as: SnapshotInfo.self, timeoutSeconds: 600)
            await self.loadSnapshots(for: projectId)
            self.showToast(L10n.t("Snapshot oluşturuldu: \(info.label)", en: "Snapshot created: \(info.label)"))
        }
    }

    func restoreSnapshot(projectId: String, snapshotId: String) async {
        await performAction(L10n.t("Snapshot geri yükleniyor…", en: "Restoring snapshot…")) {
            _ = try await CoreBridge.shared.runRaw(["snapshot", "restore", projectId, "--id", snapshotId], timeoutSeconds: 600)
            self.showToast(L10n.t("Snapshot geri yüklendi", en: "Snapshot restored"))
        }
    }

    func deleteSnapshot(projectId: String, snapshotId: String) async {
        await performAction(L10n.t("Snapshot siliniyor…", en: "Deleting snapshot…")) {
            _ = try await CoreBridge.shared.runRaw(["snapshot", "delete", projectId, "--id", snapshotId])
            await self.loadSnapshots(for: projectId)
            self.showToast(L10n.t("Snapshot silindi", en: "Snapshot deleted"))
        }
    }

    func refreshShareStatus(for projectId: String) async {
        if let st = try? await CoreBridge.shared.run(["share", "status", projectId], as: ShareStatus.self) {
            shareStatusByProject[projectId] = st
        }
    }

    func startShare(for projectId: String) async {
        await performAction(L10n.t("Genel paylaşım tüneli başlatılıyor…", en: "Starting public share tunnel…")) {
            let st = try await CoreBridge.shared.run(["share", "start", projectId], as: ShareStatus.self, timeoutSeconds: 30)
            self.shareStatusByProject[projectId] = st
            if let url = st.url {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(url, forType: .string)
                self.showToast(L10n.t("Paylaşım URL'si panoya kopyalandı", en: "Share URL copied to clipboard"))
            }
        }
    }

    func stopShare(for projectId: String) async {
        await performAction(L10n.t("Paylaşım tüneli kapatılıyor…", en: "Stopping share tunnel…")) {
            let st = try await CoreBridge.shared.run(["share", "stop", projectId], as: ShareStatus.self)
            self.shareStatusByProject[projectId] = st
            self.showToast(L10n.t("Paylaşım tüneli kapatıldı", en: "Share tunnel stopped"))
        }
    }

    func openTerminal(command: String) {
        let escaped = command
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\"", with: "\\\"")
        let script = """
        tell application "Terminal"
            activate
            do script "\(escaped)"
        end tell
        """
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        proc.arguments = ["-e", script]
        try? proc.run()
    }

    private func performAction(_ label: String, work: () async throws -> Void) async {
        isBusy = true
        busyLabel = label
        defer {
            isBusy = false
            busyLabel = ""
        }
        do {
            try await work()
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
