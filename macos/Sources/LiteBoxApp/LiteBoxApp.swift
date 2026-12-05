import SwiftUI

@main
struct LiteBoxApp: App {
    @StateObject private var appState = AppState()
    @StateObject private var updater = UpdateManager()
    @AppStorage("showMenuBarIcon") private var showMenuBarIcon: Bool = true

    var body: some Scene {
        Window("LiteBox", id: "main") {
            ContentView()
                .environmentObject(appState)
                .environmentObject(updater)
                .frame(minWidth: 900, minHeight: 600)
        }
        .windowToolbarStyle(.unified)
        .defaultSize(width: 1100, height: 720)
        .commands {
            CommandGroup(after: .appInfo) {
                Button("Güncellemeleri Denetle…") {
                    Task { await updater.checkForUpdates(silent: false) }
                }
                .disabled(updater.isChecking || updater.isInstalling)
            }
            CommandGroup(replacing: .newItem) {
                Button("Yeni Proje…") {
                    appState.showingNewProjectSheet = true
                }
                .keyboardShortcut("n")

                Button("Docker / OrbStack'tan Aktar…") {
                    appState.showingDockerImportSheet = true
                }
                .keyboardShortcut("d", modifiers: [.command, .shift])

                Button("docker-compose.yml İçe Aktar…") {
                    appState.importDockerCompose()
                }
                .keyboardShortcut("i", modifiers: [.command, .shift])
            }
            CommandMenu("Projeler") {
                Button("Yenile") {
                    Task { await appState.refreshAll() }
                }
                .keyboardShortcut("r")

                Divider()

                Button("Tüm Servisleri Durdur") {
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
