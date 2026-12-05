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
    @AppStorage("autoCheckUpdates") var autoCheckUpdates: Bool = true

    private let repo = "Andacbasaran/LiteBox"

    var currentVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.6.8"
    }

    init() {
        if autoCheckUpdates {
            Task {
                // Wait briefly after launch so startup stays instantaneous
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                await checkForUpdates(silent: true)
            }
        }
    }

    func checkForUpdates(silent: Bool = false) async {
        guard !isChecking && !isInstalling else { return }
        isChecking = true
        lastError = nil
        if !silent { statusText = L10n.t("Güncellemeler denetleniyor…", en: "Checking for updates…") }
        defer { isChecking = false }

        do {
            guard let url = URL(string: "https://api.github.com/repos/\(repo)/releases/latest") else { return }
            var req = URLRequest(url: url)
            req.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
            req.setValue("LiteBox/\(currentVersion)", forHTTPHeaderField: "User-Agent")
            req.timeoutInterval = 15

            let (data, resp) = try await URLSession.shared.data(for: req)
            if let http = resp as? HTTPURLResponse, http.statusCode != 200 {
                if !silent {
                    lastError = "GitHub yanıt vermedi (HTTP \(http.statusCode))."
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
                    availableUpdate = ReleaseUpdate(
                        version: remoteVersion,
                        title: release.name ?? "LiteBox v\(remoteVersion)",
                        notes: release.body ?? "",
                        zipURL: zipURL,
                        zipName: asset.name,
                        sha256SumsURL: sumsURL,
                        htmlURL: htmlURL
                    )
                    statusText = L10n.t("Yeni sürüm hazır: v\(remoteVersion)", en: "Update available: v\(remoteVersion)")
                } else if !silent {
                    statusText = L10n.t("v\(remoteVersion) bulundu ancak .zip paketi henüz yüklenmemiş.", en: "v\(remoteVersion) found, but .zip asset is not uploaded yet.")
                }
            } else {
                availableUpdate = nil
                if !silent {
                    statusText = L10n.t("LiteBox güncel (v\(currentVersion)).", en: "LiteBox is up to date (v\(currentVersion)).")
                }
            }
        } catch {
            if !silent {
                lastError = "Güncelleme kontrolü başarısız: \(error.localizedDescription)"
                statusText = nil
            }
        }
    }

    func installAvailableUpdate() async {
        guard let update = availableUpdate, !isInstalling else { return }
        let bundleURL = Bundle.main.bundleURL

        guard bundleURL.pathExtension == "app" else {
            lastError = "Otomatik güncelleme yalnızca paketlenmiş LiteBox.app içinden çalışır."
            return
        }

        isInstalling = true
        lastError = nil
        statusText = "LiteBox v\(update.version) indiriliyor…"

        do {
            let (tempZip, resp) = try await URLSession.shared.download(from: update.zipURL)
            if let http = resp as? HTTPURLResponse, http.statusCode != 200 {
                throw NSError(domain: "LiteBoxUpdater", code: http.statusCode,
                              userInfo: [NSLocalizedDescriptionKey: "İndirme başarısız (HTTP \(http.statusCode))."])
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
                    userInfo: [NSLocalizedDescriptionKey: "Bu sürümde SHA256SUMS.txt bulunamadı; güvenlik nedeniyle otomatik kurulum durduruldu."]
                )
            }
            statusText = "SHA256 bütünlüğü doğrulanıyor…"
            let (sumsData, sumsResp) = try await URLSession.shared.data(from: sumsURL)
            guard let http = sumsResp as? HTTPURLResponse, http.statusCode == 200,
                  let sumsText = String(data: sumsData, encoding: .utf8),
                  let expectedHash = Self.extractExpectedSHA256(from: sumsText, filename: update.zipName) else {
                throw NSError(
                    domain: "LiteBoxUpdater",
                    code: 4,
                    userInfo: [NSLocalizedDescriptionKey: "SHA256SUMS.txt doğrulanamadı veya paket imzası bulunamadı."]
                )
            }
            let actualHash = try Self.sha256Hex(of: zipFile)
            guard actualHash.lowercased() == expectedHash.lowercased() else {
                throw NSError(
                    domain: "LiteBoxUpdater",
                    code: 4,
                    userInfo: [NSLocalizedDescriptionKey: "SHA256 doğrulaması başarısız! İndirilen paket bozuk veya değiştirilmiş olabilir."]
                )
            }

            let parentDir = bundleURL.deletingLastPathComponent()
            guard fm.isWritableFile(atPath: parentDir.path) else {
                throw NSError(
                    domain: "LiteBoxUpdater",
                    code: 5,
                    userInfo: [NSLocalizedDescriptionKey: "\(parentDir.path) klasörüne yazma izni yok. Homebrew ile kurduysanız 'brew upgrade --cask litebox' kullanın."]
                )
            }

            statusText = "Paket açılıyor…"
            let extractDir = workDir.appendingPathComponent("extracted")
            try fm.createDirectory(at: extractDir, withIntermediateDirectories: true)

            let ditto = Process()
            ditto.executableURL = URL(fileURLWithPath: "/usr/bin/ditto")
            ditto.arguments = ["-xk", zipFile.path, extractDir.path]
            try ditto.run()
            ditto.waitUntilExit()
            guard ditto.terminationStatus == 0 else {
                throw NSError(domain: "LiteBoxUpdater", code: 2,
                              userInfo: [NSLocalizedDescriptionKey: "Güncelleme arşivi açılamadı."])
            }

            let stagedApp = extractDir.appendingPathComponent("LiteBox.app")
            let execCheck = stagedApp.appendingPathComponent("Contents/MacOS/LiteBoxApp")
            guard fm.isExecutableFile(atPath: execCheck.path) else {
                throw NSError(domain: "LiteBoxUpdater", code: 3,
                              userInfo: [NSLocalizedDescriptionKey: "İndirilen pakette LiteBox.app bulunamadı."])
            }

            statusText = "Güncelleniyor ve yeniden başlatılıyor…"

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
