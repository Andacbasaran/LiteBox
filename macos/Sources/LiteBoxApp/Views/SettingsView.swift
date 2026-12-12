import SwiftUI
import AppKit
import ServiceManagement

struct SettingsView: View {
    @AppStorage(L10n.storageKey) private var appLanguage: String = AppLanguage.system.rawValue

    var body: some View {
        TabView {
            GeneralSettingsTab()
                .tabItem { Label(L10n.t("Genel", en: "General"), systemImage: "gearshape") }
            NetworkAndDockerTab()
                .tabItem { Label(L10n.t("Ağ & Docker", en: "Network & Docker"), systemImage: "network") }
            UpdatesAndDataTab()
                .tabItem { Label(L10n.t("Güncellemeler", en: "Updates"), systemImage: "arrow.down.circle") }
            AboutView()
                .tabItem { Label(L10n.t("Hakkında", en: "About"), systemImage: "info.circle") }
        }
        .id(appLanguage)
        .frame(width: 540, height: 545)
    }
}

// MARK: - Reusable Native macOS Settings Row

private struct SettingsToggleRow: View {
    let title: String
    let subtitle: String
    let symbol: String
    let tint: Color
    @Binding var isOn: Bool
    var isDisabled: Bool = false

    var body: some View {
        HStack(spacing: 12) {
            IconTile(symbol: symbol, tint: tint, size: 26)
            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .font(.body)
                Text(subtitle)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 12)
            Toggle("", isOn: $isOn)
                .toggleStyle(.switch)
                .labelsHidden()
                .controlSize(.small)
                .disabled(isDisabled)
        }
        .padding(.vertical, 2)
    }
}

// MARK: - Tab 1: General

private struct GeneralSettingsTab: View {
    @AppStorage("autoSleepEnabled") private var autoSleepEnabled = false
    @AppStorage("stopServicesOnQuit") private var stopServicesOnQuit = false
    @AppStorage(WindowCloseBehavior.menuBarStorageKey) private var showMenuBarIcon = true
    @AppStorage(WindowCloseBehavior.startInBackgroundStorageKey) private var startInBackground = false
    @AppStorage(WindowCloseBehavior.storageKey) private var windowCloseBehaviorRaw: String = WindowCloseBehavior.hideToMenuBar.rawValue
    @AppStorage(L10n.storageKey) private var appLanguage: String = AppLanguage.system.rawValue
    @State private var launchAtLogin = SMAppService.mainApp.status == .enabled
    @State private var loginError: String?
    @State private var ramProfile: String = "balanced"
    @State private var ramProfileBusy = false

    var body: some View {
        Form {
            Section(L10n.t("Başlangıç ve Görünüm", en: "Startup & Appearance")) {
                HStack(spacing: 12) {
                    IconTile(symbol: "globe", tint: .indigo, size: 26)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(L10n.t("Dil", en: "Language"))
                            .font(.body)
                        Text(L10n.t("Arayüz dili (anında uygulanır).", en: "Interface language (applied immediately)."))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 12)
                    Picker("", selection: $appLanguage) {
                        ForEach(AppLanguage.allCases) { lang in
                            Text(lang.displayName).tag(lang.rawValue)
                        }
                    }
                    .labelsHidden()
                    .frame(width: 140)
                }
                .padding(.vertical, 2)

                SettingsToggleRow(
                    title: L10n.t("Oturum açıldığında başlat", en: "Launch at login"),
                    subtitle: L10n.t("Giriş yaptığınızda arka planda hazır bekler.", en: "Start LiteBox automatically when you log in."),
                    symbol: "power",
                    tint: .green,
                    isOn: Binding(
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
                    )
                )
                if let loginError {
                    Text(loginError)
                        .font(.caption)
                        .foregroundStyle(.red)
                }

                SettingsToggleRow(
                    title: L10n.t("Açılışta menü çubuğunda başlat", en: "Start hidden in menu bar"),
                    subtitle: L10n.t("Uygulama açıldığında pencere göstermez, üst menü çubuğunda başlar.", en: "Launch silently in the menu bar without opening the main window."),
                    symbol: "eye.slash",
                    tint: .teal,
                    isOn: Binding(
                        get: { startInBackground },
                        set: { enabled in
                            startInBackground = enabled
                            if enabled && !showMenuBarIcon {
                                showMenuBarIcon = true
                            }
                        }
                    )
                )

                SettingsToggleRow(
                    title: L10n.t("Üst menü çubuğunda göster", en: "Show menu bar icon"),
                    subtitle: L10n.t("Hızlı başlat/durdur ve canlı bellek göstergesi.", en: "Quick start/stop and live memory indicator."),
                    symbol: "menubar.rectangle",
                    tint: .blue,
                    isOn: Binding(
                        get: { showMenuBarIcon },
                        set: { enabled in
                            showMenuBarIcon = enabled
                            if !enabled {
                                if selectedCloseBehavior == .hideToMenuBar {
                                    windowCloseBehaviorRaw = WindowCloseBehavior.quitApp.rawValue
                                }
                                if startInBackground {
                                    startInBackground = false
                                }
                            }
                        }
                    )
                )

                HStack(spacing: 12) {
                    IconTile(symbol: "xmark.square", tint: .orange, size: 26)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(L10n.t("Pencere kapatıldığında (×)", en: "When closing the window (×)"))
                            .font(.body)
                        Text(selectedCloseBehavior.caption)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                    }
                    Spacer(minLength: 12)
                    Picker("", selection: Binding(
                        get: { selectedCloseBehavior },
                        set: { next in
                            windowCloseBehaviorRaw = next.rawValue
                            if next == .hideToMenuBar && !showMenuBarIcon {
                                showMenuBarIcon = true
                            }
                        }
                    )) {
                        ForEach(WindowCloseBehavior.allCases) { behavior in
                            Text(behavior.title).tag(behavior)
                        }
                    }
                    .labelsHidden()
                    .frame(width: 175)
                }
                .padding(.vertical, 2)

                SettingsToggleRow(
                    title: L10n.t("Kapatılırken servisleri durdur", en: "Stop services on quit"),
                    subtitle: L10n.t("LiteBox'tan çıkıldığında çalışan tüm projeleri kapatır.", en: "Shut down all running projects when quitting LiteBox."),
                    symbol: "stop.circle",
                    tint: .red,
                    isOn: $stopServicesOnQuit
                )
            }

            Section(L10n.t("Güç ve Bellek", en: "Power & Memory")) {
                HStack(spacing: 12) {
                    IconTile(symbol: "memorychip", tint: .mint, size: 26)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(L10n.t("RAM Profili", en: "RAM Profile"))
                            .font(.body)
                        Text(ramProfileCaption)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 12)
                    Picker("", selection: Binding(
                        get: { ramProfile },
                        set: { next in
                            ramProfile = next
                            ramProfileBusy = true
                            Task {
                                if let updated = try? await CoreBridge.shared.run(
                                    ["settings", "--ram-profile", next],
                                    as: GlobalSettings.self
                                ) {
                                    ramProfile = updated.ram_profile ?? next
                                }
                                ramProfileBusy = false
                            }
                        }
                    )) {
                        Text(L10n.t("Eco (Ultra Düşük)", en: "Eco (Ultra-Low)")).tag("eco")
                        Text(L10n.t("Dengeli", en: "Balanced")).tag("balanced")
                        Text(L10n.t("Performans", en: "Performance")).tag("performance")
                    }
                    .labelsHidden()
                    .frame(width: 155)
                    .disabled(ramProfileBusy)
                }
                .padding(.vertical, 2)

                SettingsToggleRow(
                    title: L10n.t("Otomatik uyku (Auto-Sleep)", en: "Auto-Sleep"),
                    subtitle: L10n.t("Süresi ayarlı boşta kalan projeleri 0 MB RAM'e indirir.", en: "Automatically stop idle projects to 0 MB RAM."),
                    symbol: "moon.zzz.fill",
                    tint: .purple,
                    isOn: $autoSleepEnabled
                )
            }
        }
        .formStyle(.grouped)
        .task {
            if let s = try? await CoreBridge.shared.run(["settings"], as: GlobalSettings.self),
               let p = s.ram_profile {
                ramProfile = p
            }
        }
    }

    private var selectedCloseBehavior: WindowCloseBehavior {
        WindowCloseBehavior(rawValue: windowCloseBehaviorRaw) ?? .hideToMenuBar
    }

    private var ramProfileCaption: String {
        switch ramProfile {
        case "eco":
            return L10n.t("2 PHP worker, 32M InnoDB/OPcache, düşük Go/Meili limiti.", en: "2 PHP workers, 32M InnoDB/OPcache, tight Go/Meili caps.")
        case "performance":
            return L10n.t("8 PHP worker, 128M OPcache, yüksek DB bağlantı limiti.", en: "8 PHP workers, 128M OPcache, higher DB connection limits.")
        default:
            return L10n.t("4 PHP worker, 64M OPcache ve dengeli DB bellek sınırları.", en: "4 PHP workers, 64M OPcache, and balanced DB memory caps.")
        }
    }
}

// MARK: - Tab 2: Network & Docker

private struct NetworkAndDockerTab: View {
    @State private var dockerCompatEnabled = true
    @State private var dockerCompatBusy = false
    @State private var dockerCompatError: String?

    @State private var port80HelperEnabled = FileManager.default.fileExists(atPath: "/Library/LaunchDaemons/com.abasaran.litebox.port80.plist")
    @State private var port80Outdated = false
    @State private var port80Busy = false
    @State private var port80Error: String?

    @State private var tlsHelperEnabled = FileManager.default.fileExists(atPath: "/Library/LaunchDaemons/com.abasaran.litebox.port443.plist")
    @State private var tlsBusy = false
    @State private var tlsError: String?

    @State private var dnsHelperEnabled = FileManager.default.fileExists(atPath: "/etc/resolver/test")
    @State private var dnsBusy = false
    @State private var dnsError: String?

    @State private var allowLanAccess = false
    @State private var lanBusy = false
    @State private var mcpEnabled = false
    @State private var mcpBusy = false
    @State private var mcpSummary: String = ""
    @State private var mcpError: String?
    @State private var copiedHint: String?

    var body: some View {
        Form {
            Section(L10n.t("Docker CLI Uyumluluğu", en: "Docker CLI Compatibility")) {
                SettingsToggleRow(
                    title: L10n.t("Docker & Compose komutlarını LiteBox'ta çalıştır", en: "Run Docker & Compose commands via LiteBox"),
                    subtitle: L10n.t("Terminal ve AI ajanları (Cursor, Claude Code) sıfır VM ile çalışır.", en: "Terminal & AI agents run with zero VM overhead."),
                    symbol: "shippingbox.fill",
                    tint: .indigo,
                    isOn: Binding(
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
                    ),
                    isDisabled: dockerCompatBusy
                )
                if let dockerCompatError {
                    Text(dockerCompatError)
                        .font(.caption)
                        .foregroundStyle(.red)
                }
            }

            Section(L10n.t("Port ve Ağ Erişimi", en: "Ports & Network Access")) {
                SettingsToggleRow(
                    title: L10n.t("Port 80 şifresiz köprü", en: "Passwordless Port 80 bridge"),
                    subtitle: L10n.t("Tek seferlik kurulum; Port 80 ve .test alan adlarında şifre sormaz.", en: "One-time setup for Port 80 and .test domains."),
                    symbol: "bolt.shield.fill",
                    tint: .orange,
                    isOn: Binding(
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
                    ),
                    isDisabled: port80Busy
                )

                if port80Outdated {
                    HStack(spacing: 8) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                        Text(L10n.t("Köprü eski sürümde (.test yönlendirmesi için güncelleyin).", en: "Bridge is outdated (update for .test routing)."))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Spacer()
                        Button(L10n.t("Güncelle", en: "Update")) {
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

                SettingsToggleRow(
                    title: L10n.t("Yerel HTTPS (Port 443 / .test)", en: "Local HTTPS (Port 443 / .test)"),
                    subtitle: L10n.t("Otomatik yerel TLS sertifikası (mkcert / CA) ile https://*.test desteği.", en: "Automatic local TLS certs (mkcert / CA) for https://*.test."),
                    symbol: "lock.shield.fill",
                    tint: .green,
                    isOn: Binding(
                        get: { tlsHelperEnabled },
                        set: { enable in
                            tlsBusy = true
                            tlsError = nil
                            Task {
                                do {
                                    let st = try await CoreBridge.shared.run(
                                        ["tls", enable ? "install" : "uninstall"],
                                        as: TlsHelperStatus.self
                                    )
                                    tlsHelperEnabled = st.installed
                                } catch {
                                    tlsError = error.localizedDescription
                                }
                                tlsBusy = false
                            }
                        }
                    ),
                    isDisabled: tlsBusy
                )
                if let tlsError {
                    Text(tlsError)
                        .font(.caption)
                        .foregroundStyle(.red)
                }

                SettingsToggleRow(
                    title: L10n.t("Şifresiz Wildcard *.test DNS (/etc/resolver/test)", en: "Zero-Password Wildcard *.test DNS (/etc/resolver/test)"),
                    subtitle: L10n.t("Tüm *.test ve alt domainleri (/etc/hosts düzenlemeden) otomatik 127.0.0.1'e çözer.", en: "Resolves all *.test & subdomains to 127.0.0.1 without editing /etc/hosts."),
                    symbol: "network.badge.shield.half.filled",
                    tint: .blue,
                    isOn: Binding(
                        get: { dnsHelperEnabled },
                        set: { enable in
                            dnsBusy = true
                            dnsError = nil
                            Task {
                                do {
                                    let st = try await CoreBridge.shared.run(
                                        ["dns", enable ? "install" : "uninstall"],
                                        as: DnsHelperStatus.self
                                    )
                                    dnsHelperEnabled = st.installed
                                } catch {
                                    dnsError = error.localizedDescription
                                }
                                dnsBusy = false
                            }
                        }
                    ),
                    isDisabled: dnsBusy
                )
                if let dnsError {
                    Text(dnsError)
                        .font(.caption)
                        .foregroundStyle(.red)
                }

                SettingsToggleRow(
                    title: L10n.t("Yerel ağ (LAN) erişimi (0.0.0.0)", en: "Local network (LAN) access (0.0.0.0)"),
                    subtitle: L10n.t("Kapalıyken servisler yalnızca 127.0.0.1 üzerinden erişilebilir.", en: "When off, services bind strictly to 127.0.0.1."),
                    symbol: "wifi",
                    tint: .teal,
                    isOn: Binding(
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
                    ),
                    isDisabled: lanBusy
                )
            }

            Section(L10n.t("AI Ajanları (MCP) & Otomatik PHP Shell Hook", en: "AI Agents (MCP) & Auto PHP Shell Hook")) {
                SettingsToggleRow(
                    title: L10n.t("AI Ajanları için MCP Sunucusu (`litebox mcp`)", en: "MCP Server for AI Agents (`litebox mcp`)"),
                    subtitle: mcpSummary.isEmpty
                        ? L10n.t("Claude Code, Cursor ve Antigravity'ye otomatik bağlanır (0 MB boşta RAM).", en: "Auto-configures Claude Code, Cursor & Antigravity (0 MB idle RAM).")
                        : mcpSummary,
                    symbol: "cpu",
                    tint: .purple,
                    isOn: Binding(
                        get: { mcpEnabled },
                        set: { enable in
                            mcpBusy = true
                            mcpError = nil
                            Task {
                                do {
                                    let st = try await CoreBridge.shared.run(
                                        ["mcp", enable ? "install" : "uninstall"],
                                        as: McpInstallStatus.self
                                    )
                                    applyMcpStatus(st)
                                } catch {
                                    mcpError = error.localizedDescription
                                }
                                mcpBusy = false
                            }
                        }
                    ),
                    isDisabled: mcpBusy
                )
                if let mcpError {
                    Text(mcpError)
                        .font(.caption)
                        .foregroundStyle(.red)
                }

                HStack(spacing: 12) {
                    Spacer()
                    Button(copiedHint == "mcp" ? L10n.t("Kopyalandı", en: "Copied") : L10n.t("Manuel MCP JSON Kopyala", en: "Copy Manual MCP JSON")) {
                        let mcpJson = """
                        {
                          "mcpServers": {
                            "litebox": {
                              "command": "litebox",
                              "args": ["mcp"]
                            }
                          }
                        }
                        """
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(mcpJson, forType: .string)
                        copiedHint = "mcp"
                    }
                    .controlSize(.small)
                }
                .padding(.vertical, 1)

                HStack(spacing: 12) {
                    IconTile(symbol: "terminal.fill", tint: .indigo, size: 26)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L10n.t("Otomatik CLI PHP Sürüm Geçişi", en: "Auto CLI PHP Version Switcher"))
                            .font(.body)
                        Text("eval \"$(litebox shell-init)\"  # ~/.zshrc")
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(copiedHint == "shell" ? L10n.t("Kopyalandı", en: "Copied") : L10n.t("Kopyala", en: "Copy")) {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString("eval \"$(litebox shell-init)\"", forType: .string)
                        copiedHint = "shell"
                    }
                    .controlSize(.small)
                }
                .padding(.vertical, 1)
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
            if let tls = try? await CoreBridge.shared.run(["tls", "status"], as: TlsHelperStatus.self) {
                tlsHelperEnabled = tls.installed
            }
            if let dns = try? await CoreBridge.shared.run(["dns", "status"], as: DnsHelperStatus.self) {
                dnsHelperEnabled = dns.installed
            }
            if let mcp = try? await CoreBridge.shared.run(["mcp", "status"], as: McpInstallStatus.self) {
                applyMcpStatus(mcp)
            }
        }
    }

    private func applyMcpStatus(_ st: McpInstallStatus) {
        mcpEnabled = st.installed
        let activeNames = st.clients.filter { $0.installed }.map(\.name)
        if !activeNames.isEmpty {
            mcpSummary = L10n.t(
                "Bağlı: \(activeNames.joined(separator: ", "))",
                en: "Connected: \(activeNames.joined(separator: ", "))"
            )
        } else {
            let detectedNames = st.clients.filter { $0.detected }.map(\.name)
            if !detectedNames.isEmpty {
                mcpSummary = L10n.t(
                    "Algılanan: \(detectedNames.joined(separator: ", "))",
                    en: "Detected: \(detectedNames.joined(separator: ", "))"
                )
            } else {
                mcpSummary = ""
            }
        }
    }
}

// MARK: - Tab 3: Updates & Data

private struct UpdatesAndDataTab: View {
    @EnvironmentObject var updater: UpdateManager

    var body: some View {
        Form {
            Section(L10n.t("Uygulama Güncellemeleri", en: "App Updates")) {
                SettingsToggleRow(
                    title: L10n.t("Otomatik güncelleme denetimi", en: "Automatic update checks"),
                    subtitle: L10n.t("Arka planda periyodik olarak yeni sürümleri kontrol eder.", en: "Periodically checks for new releases in the background."),
                    symbol: "sparkles",
                    tint: .blue,
                    isOn: $updater.autoCheckUpdates
                )

                SettingsToggleRow(
                    title: L10n.t("Yeni sürümde pencereyle bildir", en: "Show popup when update is available"),
                    subtitle: L10n.t("Uygulamada olmasanız bile güncelleme notlarıyla bildirim penceresi açar.", en: "Shows a release notes popup even while LiteBox is in the background."),
                    symbol: "bell.badge",
                    tint: .indigo,
                    isOn: $updater.showUpdatePopup,
                    isDisabled: !updater.autoCheckUpdates
                )

                HStack(spacing: 12) {
                    IconTile(symbol: "clock.arrow.circlepath", tint: .teal, size: 26)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(L10n.t("Denetim sıklığı", en: "Check frequency"))
                            .font(.body)
                        Text(L10n.t("Uykudan uyanınca ve seçilen aralıkla otomatik kontrol edilir.", en: "Checks automatically on wake and at the selected interval."))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 12)
                    Picker("", selection: $updater.updateCheckIntervalHours) {
                        ForEach(UpdateCheckInterval.allCases) { interval in
                            Text(interval.title).tag(interval.rawValue)
                        }
                    }
                    .labelsHidden()
                    .frame(width: 140)
                    .disabled(!updater.autoCheckUpdates)
                }
                .padding(.vertical, 2)

                if !updater.skippedUpdateVersion.isEmpty {
                    HStack {
                        Text(L10n.t("Atlanan sürüm: v\(updater.skippedUpdateVersion)", en: "Skipped version: v\(updater.skippedUpdateVersion)"))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Spacer()
                        Button(L10n.t("Sıfırla", en: "Reset")) {
                            updater.clearSkippedVersion()
                        }
                        .controlSize(.small)
                    }
                }

                HStack {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(L10n.t("Mevcut sürüm", en: "Current version"))
                        Text("v\(updater.currentVersion)")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(updater.isChecking
                           ? L10n.t("Denetleniyor…", en: "Checking…")
                           : L10n.t("Şimdi Denetle", en: "Check Now")) {
                        Task { await updater.checkForUpdates(silent: false) }
                    }
                    .controlSize(.small)
                    .disabled(updater.isChecking || updater.isInstalling)
                }

                if let update = updater.availableUpdate {
                    HStack {
                        Label(
                            L10n.t("Yeni sürüm hazır: v\(update.version)", en: "New version ready: v\(update.version)"),
                            systemImage: "arrow.down.circle.fill"
                        )
                            .font(.callout.weight(.medium))
                            .foregroundStyle(.green)
                        Spacer()
                        Button(L10n.t("Notları Gör", en: "Release Notes")) {
                            updater.presentUpdatePrompt()
                        }
                        .controlSize(.small)
                        .disabled(updater.isInstalling)
                        Button(updater.isInstalling
                               ? L10n.t("Güncelleniyor…", en: "Updating…")
                               : L10n.t("Güncelle", en: "Update")) {
                            Task { await updater.installAvailableUpdate() }
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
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
            }

            Section(L10n.t("Depolama ve CLI", en: "Storage & CLI")) {
                HStack {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(L10n.t("Proje verileri", en: "Project data"))
                        Text("~/.litebox")
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(L10n.t("Finder'da Göster", en: "Show in Finder")) {
                        let dir = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".litebox")
                        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                        NSWorkspace.shared.open(dir)
                    }
                    .controlSize(.small)
                }

                HStack {
                    Text(L10n.t("Komut satırı aracı", en: "Command-line tool"))
                    Spacer()
                    Text(CoreBridge.shared.resolveBinaryURL()?.path.replacingOccurrences(of: NSHomeDirectory(), with: "~")
                         ?? L10n.t("Bulunamadı", en: "Not found"))
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                }
            }
        }
        .formStyle(.grouped)
    }
}

// MARK: - Tab 4: About

struct AboutView: View {
    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "dev"
    }

    var body: some View {
        VStack(spacing: 10) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: 84, height: 84)
            Text("LiteBox")
                .font(.title2.weight(.semibold))
            Text(L10n.t("Sürüm \(version)", en: "Version \(version)"))
                .font(.callout.monospacedDigit())
                .foregroundStyle(.secondary)
            Text(L10n.t(
                "Mac için sanal makinesiz, ultra hafif geliştirme ortamı.",
                en: "Zero-VM, ultra-lightweight local development environment for Mac."
            ))
                .font(.callout)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .padding(.top, 2)
            HStack(spacing: 16) {
                Link(L10n.t("Web Sitesi", en: "Website"), destination: URL(string: "https://litebox.andacbasaran.com")!)
                Link("GitHub", destination: URL(string: "https://github.com/Andacbasaran/LiteBox")!)
            }
            .padding(.top, 6)
            Text(L10n.t("© 2026 Andaç Başaran · MIT Lisansı", en: "© 2026 Andaç Başaran · MIT License"))
                .font(.caption)
                .foregroundStyle(.tertiary)
                .padding(.top, 8)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
