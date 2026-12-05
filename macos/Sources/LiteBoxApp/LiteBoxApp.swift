import SwiftUI

@main
struct LiteBoxApp: App {
    @StateObject private var appState = AppState()
    @StateObject private var updater = UpdateManager()
    @AppStorage("showMenuBarIcon") private var showMenuBarIcon: Bool = true
    @AppStorage(L10n.storageKey) private var appLanguage: String = AppLanguage.system.rawValue

    var body: some Scene {
        Window("LiteBox", id: "main") {
            ContentView()
                .id(appLanguage)
                .environmentObject(appState)
                .environmentObject(updater)
                .frame(minWidth: 900, minHeight: 600)
        }
        .windowToolbarStyle(.unified)
        .defaultSize(width: 1100, height: 720)
        .commands {
            CommandGroup(after: .appInfo) {
                Button(L10n.t("Güncellemeleri Denetle…", en: "Check for Updates…")) {
                    Task { await updater.checkForUpdates(silent: false) }
                }
                .disabled(updater.isChecking || updater.isInstalling)
            }
            CommandGroup(replacing: .newItem) {
                Button(L10n.t("Yeni Proje…", en: "New Project…")) {
                    appState.showingNewProjectSheet = true
                }
                .keyboardShortcut("n")

                Button(L10n.t("Docker / OrbStack'tan Aktar…", en: "Migrate from Docker / OrbStack…")) {
                    appState.showingDockerImportSheet = true
                }
                .keyboardShortcut("d", modifiers: [.command, .shift])

                Button(L10n.t("docker-compose.yml İçe Aktar…", en: "Import docker-compose.yml…")) {
                    appState.importDockerCompose()
                }
                .keyboardShortcut("i", modifiers: [.command, .shift])
            }
            CommandMenu(L10n.t("Projeler", en: "Projects")) {
                Button(L10n.t("Komut Paleti…", en: "Command Palette…")) {
                    appState.showingCommandPalette.toggle()
                }
                .keyboardShortcut("k")

                Button(L10n.t("Yenile", en: "Refresh")) {
                    Task { await appState.refreshAll() }
                }
                .keyboardShortcut("r")

                Divider()

                Button(L10n.t("Tüm Servisleri Durdur", en: "Stop All Services")) {
                    Task { await appState.stopAll() }
                }
                .keyboardShortcut(".", modifiers: [.command, .shift])
            }
        }

        MenuBarExtra(isInserted: $showMenuBarIcon) {
            MenuBarView()
                .environmentObject(appState)
                .environmentObject(updater)
        } label: {
            Image(systemName: appState.globalStatus.running_projects > 0 ? "shippingbox.fill" : "shippingbox")
            if appState.globalStatus.total_ram_mb > 0 {
                Text(formatMB(appState.globalStatus.total_ram_mb))
            }
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView()
                .environmentObject(appState)
                .environmentObject(updater)
        }
    }
}
