import Foundation
import SwiftUI

enum SidebarSelection: Hashable {
    case project(String)
    case runtimes
}

@MainActor
final class AppState: ObservableObject {
    @Published var globalStatus: GlobalStatus = .empty
    @Published var runtimeReport: RuntimeReport?
    @Published var selection: SidebarSelection? = .runtimes
    @Published var logsText: String = ""
    @Published var selectedLogService: String = "all"
    @Published var isBusy: Bool = false
    @Published var busyLabel: String = ""
    @Published var errorMessage: String?
    @Published var showingNewProjectSheet: Bool = false

    private var pollTask: Task<Void, Never>?

    init() {
        startPolling()
        Task {
            await refreshAll()
            if let first = globalStatus.projects.first {
                selection = .project(first.id)
                await loadLogs(for: first.id)
            }
        }
    }

    deinit {
        pollTask?.cancel()
    }

    func startPolling() {
        pollTask?.cancel()
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 3_000_000_000)
                guard let self else { break }
                if !self.isBusy {
                    await self.refreshStatus()
                }
            }
        }
    }

    func refreshAll() async {
        await refreshStatus()
        await refreshRuntimes()
    }

    func refreshStatus() async {
        do {
            let status = try await CoreBridge.shared.run(["status"], as: GlobalStatus.self)
            self.globalStatus = status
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

    func selectedProject() -> ProjectStatus? {
        guard case .project(let id) = selection else { return nil }
        return globalStatus.projects.first(where: { $0.id == id })
    }

    func startProject(_ projectId: String) async {
        await performAction("Servisler başlatılıyor...") {
            _ = try await CoreBridge.shared.run(["up", projectId], as: ProjectStatus.self)
            await self.refreshStatus()
            await self.loadLogs(for: projectId)
        }
    }

    func stopProject(_ projectId: String) async {
        await performAction("Servisler durduruluyor...") {
            _ = try await CoreBridge.shared.run(["down", projectId], as: ProjectStatus.self)
            await self.refreshStatus()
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
        }
    }

    func addProject(
        name: String,
        path: String,
        phpEnabled: Bool,
        phpVersion: String,
        phpPort: Int,
        phpMemory: String,
        docroot: String,
        mysqlEnabled: Bool,
        mysqlPort: Int,
        mysqlBufferPool: String,
        mysqlDb: String,
        redisEnabled: Bool,
        redisPort: Int,
        redisMaxmemory: String
    ) async {
        await performAction("Proje oluşturuluyor...") {
            var args = [
                "add",
                "--name", name,
                "--path", path,
                "--php", phpEnabled ? "true" : "false",
                "--php-version", phpVersion,
                "--php-port", String(phpPort),
                "--php-memory", phpMemory,
                "--mysql", mysqlEnabled ? "true" : "false",
                "--mysql-port", String(mysqlPort),
                "--mysql-buffer-pool", mysqlBufferPool,
                "--mysql-db", mysqlDb,
                "--redis", redisEnabled ? "true" : "false",
                "--redis-port", String(redisPort),
                "--redis-maxmemory", redisMaxmemory
            ]
            let trimmedDocroot = docroot.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmedDocroot.isEmpty {
                args.append(contentsOf: ["--docroot", trimmedDocroot])
            }
            let saved = try await CoreBridge.shared.run(args, as: ProjectConfig.self)
            await self.refreshStatus()
            self.selection = .project(saved.id)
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
        await performAction("Homebrew ile \(formula) kuruluyor (birkaç saniye sürebilir)...") {
            _ = try await CoreBridge.shared.runRaw(["install", formula])
            await self.refreshRuntimes()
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
