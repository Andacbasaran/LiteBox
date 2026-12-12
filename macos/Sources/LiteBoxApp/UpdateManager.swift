import Foundation
import SwiftUI
import AppKit
import CryptoKit

struct ReleaseUpdate: Sendable, Equatable {
    let version: String
    let title: String
    let notes: String
    let zipURL: URL
    let zipName: String
    let sha256SumsURL: URL?
    let htmlURL: URL
}

enum UpdateCheckInterval: Int, CaseIterable, Identifiable {
    case hourly = 1
    case fourHours = 4
    case twelveHours = 12
    case daily = 24

    var id: Int { rawValue }

    var title: String {
        switch self {
        case .hourly:
            return L10n.t("Saatlik", en: "Every hour")
        case .fourHours:
            return L10n.t("4 saatte bir", en: "Every 4 hours")
        case .twelveHours:
            return L10n.t("12 saatte bir", en: "Every 12 hours")
        case .daily:
            return L10n.t("Günlük", en: "Daily")
        }
    }

    var seconds: TimeInterval {
        TimeInterval(rawValue * 3600)
    }
}

private struct GHRelease: Decodable {
    let tag_name: String
    let name: String?
    let body: String?
    let html_url: String
    let assets: [GHAsset]
}

private struct GHAsset: Decodable {
    let name: String
    let browser_download_url: String
}

@MainActor
final class UpdateManager: ObservableObject {
    @Published var availableUpdate: ReleaseUpdate?
    @Published var isChecking: Bool = false
    @Published var isInstalling: Bool = false
    @Published var statusText: String?
    @Published var lastError: String?

    @AppStorage("autoCheckUpdates") var autoCheckUpdates: Bool = true {
        didSet { restartPeriodicChecks(runInitialCheck: false) }
    }
    @AppStorage("showUpdatePopup") var showUpdatePopup: Bool = true
    @AppStorage("updateCheckIntervalHours") var updateCheckIntervalHours: Int = UpdateCheckInterval.fourHours.rawValue {
        didSet { restartPeriodicChecks(runInitialCheck: false) }
    }
    @AppStorage("skippedUpdateVersion") var skippedUpdateVersion: String = ""
    @AppStorage("snoozedUpdateUntil") var snoozedUpdateUntil: Double = 0
    @AppStorage("lastUpdateCheckTimestamp") var lastUpdateCheckTimestamp: Double = 0

    private let repo = "Andacbasaran/LiteBox"
    private var promptedVersionInSession: String?
    private var periodicTask: Task<Void, Never>?
    private var wakeObserver: NSObjectProtocol?

    var currentVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.6.8"
    }

    var selectedInterval: UpdateCheckInterval {
        UpdateCheckInterval(rawValue: updateCheckIntervalHours) ?? .fourHours
    }

    init() {
        wakeObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.autoCheckUpdates else { return }
                let elapsed = Date().timeIntervalSince1970 - self.lastUpdateCheckTimestamp
                guard elapsed >= self.selectedInterval.seconds else { return }
                // Wait briefly after wake so Wi-Fi/network reconnects
                try? await Task.sleep(for: .seconds(5))
                guard !Task.isCancelled, self.autoCheckUpdates else { return }
                await self.checkForUpdates(silent: true)
            }
        }

        if autoCheckUpdates {
            restartPeriodicChecks(runInitialCheck: true)
        }
    }

    deinit {
        periodicTask?.cancel()
        if let wakeObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(wakeObserver)
        }
    }

    func restartPeriodicChecks(runInitialCheck: Bool) {
        periodicTask?.cancel()
        periodicTask = nil
        guard autoCheckUpdates else { return }

        let intervalSeconds = selectedInterval.seconds
        periodicTask = Task { [weak self] in
            if runInitialCheck {
                // Wait briefly after launch so startup stays instantaneous
                try? await Task.sleep(for: .seconds(2))
                guard !Task.isCancelled else { return }
                await self?.checkForUpdates(silent: true)
            }

            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(intervalSeconds))
                guard !Task.isCancelled else { return }
                guard let self, self.autoCheckUpdates else { return }
                await self.checkForUpdates(silent: true)
            }
        }
    }

    func checkForUpdates(silent: Bool = false) async {
        guard !isChecking && !isInstalling else { return }
        isChecking = true
        lastError = nil
        if !silent {
            statusText = L10n.t("Güncellemeler denetleniyor…", en: "Checking for updates…")
        }
        defer { isChecking = false }

        do {
            guard let url = URL(string: "https://api.github.com/repos/\(repo)/releases/latest") else { return }
            var req = URLRequest(url: url)
            req.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
            req.setValue("LiteBox/\(currentVersion)", forHTTPHeaderField: "User-Agent")
            req.timeoutInterval = 15

            let (data, resp) = try await URLSession.shared.data(for: req)
            lastUpdateCheckTimestamp = Date().timeIntervalSince1970

            if let http = resp as? HTTPURLResponse, http.statusCode != 200 {
                if !silent {
                    lastError = L10n.t(
                        "GitHub yanıt vermedi (HTTP \(http.statusCode)).",
                        en: "GitHub did not respond (HTTP \(http.statusCode))."
                    )
                    statusText = nil
                }
                return
            }

            let release = try JSONDecoder().decode(GHRelease.self, from: data)
            let remoteVersion = release.tag_name.trimmingCharacters(in: CharacterSet(charactersIn: "vV"))

            if Self.isNewer(remote: remoteVersion, current: currentVersion) {
                #if arch(arm64)
                let preferredArch = "arm64"
                #else
                let preferredArch = "x86_64"
                #endif
                let zipAsset = release.assets.first {
                    let name = $0.name.lowercased()
                    return name.hasSuffix(".zip") && name.contains("macos") && name.contains(preferredArch)
                } ?? release.assets.first {
                    $0.name.lowercased().hasSuffix(".zip") && $0.name.lowercased().contains("macos")
                } ?? release.assets.first { $0.name.lowercased().hasSuffix(".zip") }

                if let asset = zipAsset,
                   let zipURL = URL(string: asset.browser_download_url),
                   let htmlURL = URL(string: release.html_url) {
                    let sumsURL = release.assets
                        .first { $0.name.uppercased().contains("SHA256") }
                        .flatMap { URL(string: $0.browser_download_url) }
                    let update = ReleaseUpdate(
                        version: remoteVersion,
                        title: release.name ?? "LiteBox v\(remoteVersion)",
                        notes: release.body ?? "",
                        zipURL: zipURL,
                        zipName: asset.name,
                        sha256SumsURL: sumsURL,
                        htmlURL: htmlURL
                    )
                    availableUpdate = update
                    statusText = L10n.t("Yeni sürüm hazır: v\(remoteVersion)", en: "Update available: v\(remoteVersion)")

                    if !silent {
                        promptedVersionInSession = update.version
                        presentUpdatePrompt()
                    } else {
                        let snoozeDate = snoozedUpdateUntil > 0 ? Date(timeIntervalSince1970: snoozedUpdateUntil) : nil
                        if Self.shouldAutoPrompt(
                            version: update.version,
                            showPopup: showUpdatePopup,
                            skippedVersion: skippedUpdateVersion,
                            snoozedUntil: snoozeDate,
                            promptedInSession: promptedVersionInSession
                        ) {
                            promptedVersionInSession = update.version
                            presentUpdatePrompt()
                        }
                    }
                } else if !silent {
                    statusText = L10n.t(
                        "v\(remoteVersion) bulundu ancak .zip paketi henüz yüklenmemiş.",
                        en: "v\(remoteVersion) found, but .zip asset is not uploaded yet."
                    )
                }
            } else {
                availableUpdate = nil
                if !silent {
                    statusText = L10n.t("LiteBox güncel (v\(currentVersion)).", en: "LiteBox is up to date (v\(currentVersion)).")
                }
            }
        } catch {
            if !silent {
                lastError = L10n.t(
                    "Güncelleme kontrolü başarısız: \(error.localizedDescription)",
                    en: "Update check failed: \(error.localizedDescription)"
                )
                statusText = nil
            }
        }
    }

    func presentUpdatePrompt() {
        guard availableUpdate != nil else { return }
        UpdatePromptWindowController.shared.show(updater: self)
    }

    func snoozeCurrentUpdate(hours: Double = 24) {
        snoozedUpdateUntil = Date().addingTimeInterval(hours * 3600).timeIntervalSince1970
        UpdatePromptWindowController.shared.close()
    }

    func skipCurrentUpdate() {
        if let version = availableUpdate?.version {
            skippedUpdateVersion = version
        }
        UpdatePromptWindowController.shared.close()
    }

    func clearSkippedVersion() {
        skippedUpdateVersion = ""
        snoozedUpdateUntil = 0
        promptedVersionInSession = nil
    }

    func installAvailableUpdate() async {
        guard let update = availableUpdate, !isInstalling else { return }
        let bundleURL = Bundle.main.bundleURL

        guard bundleURL.pathExtension == "app" else {
            lastError = L10n.t(
                "Otomatik güncelleme yalnızca paketlenmiş LiteBox.app içinden çalışır.",
                en: "Automatic updates only work from the packaged LiteBox.app bundle."
            )
            return
        }

        isInstalling = true
        lastError = nil
        statusText = L10n.t("LiteBox v\(update.version) indiriliyor…", en: "Downloading LiteBox v\(update.version)…")

        do {
            let (tempZip, resp) = try await URLSession.shared.download(from: update.zipURL)
            if let http = resp as? HTTPURLResponse, http.statusCode != 200 {
                throw NSError(domain: "LiteBoxUpdater", code: http.statusCode,
                              userInfo: [NSLocalizedDescriptionKey: L10n.t("İndirme başarısız (HTTP \(http.statusCode)).", en: "Download failed (HTTP \(http.statusCode)).")])
            }

            let fm = FileManager.default
            let workDir = fm.temporaryDirectory.appendingPathComponent("LiteBoxUpdate-\(UUID().uuidString)")
            try fm.createDirectory(at: workDir, withIntermediateDirectories: true)

            let zipFile = workDir.appendingPathComponent("update.zip")
            try fm.moveItem(at: tempZip, to: zipFile)

            // Enforce SHA256 checksum verification against release SHA256SUMS.txt
            guard let sumsURL = update.sha256SumsURL else {
                throw NSError(
                    domain: "LiteBoxUpdater",
                    code: 4,
                    userInfo: [NSLocalizedDescriptionKey: L10n.t(
                        "Bu sürümde SHA256SUMS.txt bulunamadı; güvenlik nedeniyle otomatik kurulum durduruldu.",
                        en: "SHA256SUMS.txt not found in this release; automatic install aborted for security."
                    )]
                )
            }
            statusText = L10n.t("SHA256 bütünlüğü doğrulanıyor…", en: "Verifying SHA256 checksum…")
            let (sumsData, sumsResp) = try await URLSession.shared.data(from: sumsURL)
            guard let http = sumsResp as? HTTPURLResponse, http.statusCode == 200,
                  let sumsText = String(data: sumsData, encoding: .utf8),
                  let expectedHash = Self.extractExpectedSHA256(from: sumsText, filename: update.zipName) else {
                throw NSError(
                    domain: "LiteBoxUpdater",
                    code: 4,
                    userInfo: [NSLocalizedDescriptionKey: L10n.t(
                        "SHA256SUMS.txt doğrulanamadı veya paket imzası bulunamadı.",
                        en: "Could not verify SHA256SUMS.txt or package signature."
                    )]
                )
            }
            let actualHash = try Self.sha256Hex(of: zipFile)
            guard actualHash.lowercased() == expectedHash.lowercased() else {
                throw NSError(
                    domain: "LiteBoxUpdater",
                    code: 4,
                    userInfo: [NSLocalizedDescriptionKey: L10n.t(
                        "SHA256 doğrulaması başarısız! İndirilen paket bozuk veya değiştirilmiş olabilir.",
                        en: "SHA256 verification failed! The downloaded package may be corrupted or tampered with."
                    )]
                )
            }

            let parentDir = bundleURL.deletingLastPathComponent()
            guard fm.isWritableFile(atPath: parentDir.path) else {
                throw NSError(
                    domain: "LiteBoxUpdater",
                    code: 5,
                    userInfo: [NSLocalizedDescriptionKey: L10n.t(
                        "\(parentDir.path) klasörüne yazma izni yok. Homebrew ile kurduysanız 'brew upgrade --cask litebox' kullanın.",
                        en: "No write permission for \(parentDir.path). If installed via Homebrew, run 'brew upgrade --cask litebox'."
                    )]
                )
            }

            statusText = L10n.t("Paket açılıyor…", en: "Extracting update…")
            let extractDir = workDir.appendingPathComponent("extracted")
            try fm.createDirectory(at: extractDir, withIntermediateDirectories: true)

            let ditto = Process()
            ditto.executableURL = URL(fileURLWithPath: "/usr/bin/ditto")
            ditto.arguments = ["-xk", zipFile.path, extractDir.path]
            try ditto.run()
            ditto.waitUntilExit()
            guard ditto.terminationStatus == 0 else {
                throw NSError(domain: "LiteBoxUpdater", code: 2,
                              userInfo: [NSLocalizedDescriptionKey: L10n.t("Güncelleme arşivi açılamadı.", en: "Failed to extract update archive.")])
            }

            let stagedApp = extractDir.appendingPathComponent("LiteBox.app")
            let execCheck = stagedApp.appendingPathComponent("Contents/MacOS/LiteBoxApp")
            guard fm.isExecutableFile(atPath: execCheck.path) else {
                throw NSError(domain: "LiteBoxUpdater", code: 3,
                              userInfo: [NSLocalizedDescriptionKey: L10n.t("İndirilen pakette LiteBox.app bulunamadı.", en: "LiteBox.app not found in downloaded archive.")])
            }

            statusText = L10n.t("Güncelleniyor ve yeniden başlatılıyor…", en: "Installing and restarting…")

            let pid = ProcessInfo.processInfo.processIdentifier
            let scriptPath = workDir.appendingPathComponent("swap.sh")
            let targetPath = bundleURL.path.replacingOccurrences(of: "'", with: "'\\''")
            let sourcePath = stagedApp.path.replacingOccurrences(of: "'", with: "'\\''")
            let workPath = workDir.path.replacingOccurrences(of: "'", with: "'\\''")

            let backupPath = "\(targetPath).backup.\(pid)"
            let script = """
            #!/bin/sh
            set -e
            while kill -0 \(pid) 2>/dev/null; do sleep 0.2; done
            mv '\(targetPath)' '\(backupPath)'
            if mv '\(sourcePath)' '\(targetPath)'; then
                rm -rf '\(backupPath)'
                xattr -dr com.apple.quarantine '\(targetPath)' 2>/dev/null || true
                open '\(targetPath)'
            else
                mv '\(backupPath)' '\(targetPath)' 2>/dev/null || true
            fi
            rm -rf '\(workPath)'
            """
            try script.write(to: scriptPath, atomically: true, encoding: .utf8)
            try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: scriptPath.path)

            let launcher = Process()
            launcher.executableURL = URL(fileURLWithPath: "/bin/sh")
            launcher.arguments = [scriptPath.path]
            try launcher.run()

            NSApp.terminate(nil)
        } catch {
            isInstalling = false
            lastError = error.localizedDescription
            statusText = nil
        }
    }

    nonisolated static func shouldAutoPrompt(
        version: String,
        showPopup: Bool,
        skippedVersion: String,
        snoozedUntil: Date?,
        promptedInSession: String?,
        now: Date = Date()
    ) -> Bool {
        guard showPopup else { return false }
        guard skippedVersion != version else { return false }
        guard promptedInSession != version else { return false }
        if let snoozedUntil, now < snoozedUntil {
            return false
        }
        return true
    }

    nonisolated static func sha256Hex(of fileURL: URL) throws -> String {
        let handle = try FileHandle(forReadingFrom: fileURL)
        defer { try? handle.close() }
        var hasher = SHA256()
        while true {
            let chunk = try handle.read(upToCount: 1024 * 1024) ?? Data()
            if chunk.isEmpty { break }
            hasher.update(data: chunk)
        }
        let digest = hasher.finalize()
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    nonisolated static func extractExpectedSHA256(from sumsText: String, filename: String) -> String? {
        for line in sumsText.components(separatedBy: .newlines) {
            let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty { continue }
            let parts = trimmed.split(whereSeparator: { $0.isWhitespace })
            guard parts.count >= 2 else { continue }
            let hash = String(parts[0])
            let name = String(parts[1]).trimmingCharacters(in: CharacterSet(charactersIn: "*"))
            if name == filename || name.hasSuffix("/\(filename)") {
                return hash
            }
        }
        return nil
    }

    nonisolated static func isNewer(remote: String, current: String) -> Bool {
        let r = remote.split(separator: ".").compactMap { Int($0) }
        let c = current.split(separator: ".").compactMap { Int($0) }
        let count = max(r.count, c.count)
        for i in 0..<count {
            let rv = i < r.count ? r[i] : 0
            let cv = i < c.count ? c[i] : 0
            if rv != cv { return rv > cv }
        }
        return false
    }
}
