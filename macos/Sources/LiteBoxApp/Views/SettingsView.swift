import SwiftUI
import AppKit
import ServiceManagement

struct SettingsView: View {
    var body: some View {
        TabView {
            GeneralSettingsView()
                .tabItem { Label("Genel", systemImage: "gearshape") }
            AboutView()
                .tabItem { Label("Hakkında", systemImage: "info.circle") }
        }
        .frame(width: 520, height: 500)
    }
}

struct GeneralSettingsView: View {
    @EnvironmentObject var updater: UpdateManager
    @AppStorage("autoSleepEnabled") private var autoSleepEnabled = false
    @AppStorage("stopServicesOnQuit") private var stopServicesOnQuit = false
    @AppStorage("showMenuBarIcon") private var showMenuBarIcon = true
    @State private var launchAtLogin = SMAppService.mainApp.status == .enabled
    @State private var loginError: String?
    @State private var port80HelperEnabled = FileManager.default.fileExists(atPath: "/Library/LaunchDaemons/com.abasaran.litebox.port80.plist")
    @State private var port80Outdated = false
    @State private var port80Busy = false
    @State private var port80Error: String?
    @State private var dockerCompatEnabled = true
    @State private var dockerCompatBusy = false
    @State private var dockerCompatError: String?
    @State private var allowLanAccess = true
    @State private var lanBusy = false

    var body: some View {
        Form {
            Section {
                Toggle("Oturum açıldığında LiteBox'ı başlat", isOn: Binding(
                    get: { launchAtLogin },
                    set: { newValue in
                        do {
                            if newValue {
                                try SMAppService.mainApp.register()
                            } else {
                                try SMAppService.mainApp.unregister()
                            }
                            launchAtLogin = newValue
                            loginError = nil
                        } catch {
                            loginError = error.localizedDescription
                        }
                    }
                ))
                if let loginError {
                    Text(loginError)
                        .font(.caption)
                        .foregroundStyle(.red)
                }
                Toggle("macOS üst menü çubuğunda göster", isOn: $showMenuBarIcon)
                Toggle("LiteBox kapatılırken tüm servisleri durdur", isOn: $stopServicesOnQuit)
            } footer: {
                Text("LiteBox menü çubuğunda bekler; projeler siz başlatana kadar bellek kullanmaz.")
            }

            Section {
                Toggle("Docker & Compose CLI Uyumluluk Modu (AI / Vibecoding)", isOn: Binding(
                    get: { dockerCompatEnabled },
                    set: { enable in
                        dockerCompatBusy = true
                        dockerCompatError = nil
                        Task {
                            do {
                                let st = try await CoreBridge.shared.run(
                                    ["docker-compat", enable ? "install" : "uninstall"],
                                    as: DockerCompatStatus.self
                                )
                                dockerCompatEnabled = st.installed
                            } catch {
                                dockerCompatError = error.localizedDescription
                            }
                            dockerCompatBusy = false
                        }
                    }
                ))
                .disabled(dockerCompatBusy)
                if let dockerCompatError {
                    Text(dockerCompatError)
                        .font(.caption)
                        .foregroundStyle(.red)
                }
            } header: {
                Text("Docker Komut Uyumluluğu")
            } footer: {
                Text("Etkinleştirildiğinde terminalde ve AI kodlama ajanlarında (Cursor, Claude Code, Antigravity) çalışan docker compose up/down/ps/logs/exec ve docker ps/exec/logs komutları sıfır VM ile doğrudan LiteBox üzerinden çalışır.")
            }

            Section {
                Toggle("Port 80 şifresiz mod (tek seferlik kurulum)", isOn: Binding(
                    get: { port80HelperEnabled },
                    set: { enable in
                        port80Busy = true
                        port80Error = nil
                        Task {
                            do {
                                _ = try await CoreBridge.shared.runRaw(["port80-helper", enable ? "install" : "uninstall"])
                                port80HelperEnabled = FileManager.default.fileExists(atPath: "/Library/LaunchDaemons/com.abasaran.litebox.port80.plist")
                                port80Outdated = false
                            } catch {
                                port80Error = error.localizedDescription
                            }
                            port80Busy = false
                        }
                    }
                ))
                .disabled(port80Busy)
                if port80Outdated {
                    HStack {
                        Label("Köprü eski sürümde (.test yönlendirmesi için güncelleyin)", systemImage: "exclamationmark.triangle.fill")
                            .font(.caption)
                            .foregroundStyle(.orange)
                        Spacer()
                        Button("Güncelle") {
                            port80Busy = true
                            Task {
                                do {
                                    _ = try await CoreBridge.shared.runRaw(["port80-helper", "install"])
                                    port80Outdated = false
                                } catch {
                                    port80Error = error.localizedDescription
                                }
                                port80Busy = false
                            }
                        }
                        .controlSize(.small)
                        .disabled(port80Busy)
                    }
                }
                if let port80Error {
                    Text(port80Error)
                        .font(.caption)
                        .foregroundStyle(.red)
                }
            } header: {
                Text("Port 80")
            } footer: {
                Text("Etkinleştirildiğinde tek seferlik yönetici izniyle hafif bir sistem köprüsü kurar; port 80 projelerini başlatıp durdururken bir daha şifre istemez.")
            }

            Section {
                Toggle("Yerel ağ (LAN) erişimine izin ver (0.0.0.0)", isOn: Binding(
                    get: { allowLanAccess },
                    set: { enable in
                        lanBusy = true
                        Task {
                            if let updated = try? await CoreBridge.shared.run(
                                ["settings", "--allow-lan", enable ? "true" : "false"],
                                as: GlobalSettings.self
                            ) {
                                allowLanAccess = updated.allow_lan_access
                            }
                            lanBusy = false
                        }
                    }
                ))
                .disabled(lanBusy)
            } header: {
                Text("Ağ Güvenliği")
            } footer: {
                Text("Varsayılan olarak açıktır (Docker uyumlu 0.0.0.0). Kapatıldığında PHP, MySQL ve Redis yalnızca bu Mac'ten (127.0.0.1) erişilebilir (yeniden başlatma gerekir).")
            }

            Section {
                Toggle("Otomatik uyku (Auto-Sleep) etkin", isOn: $autoSleepEnabled)
            } header: {
                Text("Otomatik Uyku")
            } footer: {
                Text("Varsayılan olarak kapalıdır. Yalnızca siz açarsanız ve proje ayarlarında süre seçiliyse boşta kalan projeleri otomatik durdurur.")
            }

            Section {
                Toggle("Otomatik güncelleme denetimi", isOn: $updater.autoCheckUpdates)
                LabeledContent("Mevcut sürüm") {
                    HStack(spacing: 10) {
                        Text("v\(updater.currentVersion)")
                            .font(.callout.monospacedDigit())
                            .foregroundStyle(.secondary)
                        Button(updater.isChecking ? "Denetleniyor…" : "Şimdi Denetle") {
                            Task { await updater.checkForUpdates(silent: false) }
                        }
                        .disabled(updater.isChecking || updater.isInstalling)
                    }
                }
                if let update = updater.availableUpdate {
                    HStack {
                        Label("Yeni sürüm hazır: v\(update.version)", systemImage: "sparkles")
                            .foregroundStyle(.green)
                        Spacer()
                        Button(updater.isInstalling ? "Güncelleniyor…" : "Güncelle ve Yeniden Başlat") {
                            Task { await updater.installAvailableUpdate() }
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(updater.isInstalling)
                    }
                } else if let status = updater.statusText {
                    Text(status)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                if let err = updater.lastError {
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(.red)
                }
            } header: {
                Text("Güncellemeler")
            }

            Section("Veriler") {
                LabeledContent("Proje verileri") {
                    Button("Finder'da Göster") {
                        let dir = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".litebox")
                        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                        NSWorkspace.shared.open(dir)
                    }
                }
                LabeledContent("Komut satırı aracı") {
                    Text(CoreBridge.shared.resolveBinaryURL()?.path.replacingOccurrences(of: NSHomeDirectory(), with: "~") ?? "Bulunamadı")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                }
            }
        }
        .formStyle(.grouped)
        .task {
            if let s = try? await CoreBridge.shared.run(["settings"], as: GlobalSettings.self) {
                allowLanAccess = s.allow_lan_access
            }
            if let dc = try? await CoreBridge.shared.run(["docker-compat", "status"], as: DockerCompatStatus.self) {
                dockerCompatEnabled = dc.installed
            }
            if let p80 = try? await CoreBridge.shared.run(["port80-helper", "status"], as: Port80HelperStatus.self) {
                port80HelperEnabled = p80.installed
                port80Outdated = p80.outdated ?? false
            }
        }
    }
}

struct AboutView: View {
    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "dev"
    }

    var body: some View {
        VStack(spacing: 10) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: 88, height: 88)
            Text("LiteBox")
                .font(.title.weight(.semibold))
            Text("Sürüm \(version)")
                .font(.callout)
                .foregroundStyle(.secondary)
            Text("Mac için sanal makinesiz, ultra hafif geliştirme ortamı.")
                .font(.callout)
                .multilineTextAlignment(.center)
                .padding(.top, 2)
            HStack(spacing: 16) {
                Link("Web Sitesi", destination: URL(string: "https://litebox.andacbasaran.com")!)
                Link("GitHub", destination: URL(string: "https://github.com/Andacbasaran/LiteBox")!)
            }
            .padding(.top, 4)
            Text("© 2026 Andaç Başaran · MIT Lisansı")
                .font(.caption)
                .foregroundStyle(.tertiary)
                .padding(.top, 6)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
