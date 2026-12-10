import SwiftUI
import AppKit

@main
struct LiteBoxApp: App {
    @NSApplicationDelegateAdaptor(LiteBoxAppDelegate.self) private var appDelegate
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
            MenuBarLabel(appState: appState)
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView()
                .environmentObject(appState)
                .environmentObject(updater)
        }
    }
}

final class LiteBoxAppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag {
            for window in sender.windows where window.identifier?.rawValue == "main" || window.title == "LiteBox" {
                window.makeKeyAndOrderFront(nil)
                sender.activate(ignoringOtherApps: true)
                return false
            }
        }
        return true
    }
}

/// Isolated MenuBarExtra label that observes `AppState` directly and renders
/// the icon + live RAM badge into a template `NSImage` so macOS reliably
/// displays both the icon and the RAM readout (including while backgrounded).
struct MenuBarLabel: View {
    @ObservedObject var appState: AppState

    private var symbolName: String {
        appState.globalStatus.running_projects > 0 ? "shippingbox.fill" : "shippingbox"
    }

    private var ramText: String {
        formatMB(appState.globalStatus.total_ram_mb)
    }

    var body: some View {
        if let rendered = MenuBarLabelRenderer.image(symbol: symbolName, text: ramText) {
            Image(nsImage: rendered)
        } else {
            Image(systemName: symbolName)
        }
    }
}

@MainActor
enum MenuBarLabelRenderer {
    private static var lastKey: String?
    private static var lastImage: NSImage?

    static func image(symbol: String, text: String, scale: CGFloat? = nil) -> NSImage? {
        let backingScale = scale ?? NSScreen.main?.backingScaleFactor ?? 2.0
        let key = "\(symbol)|\(text)|\(backingScale)"
        if key == lastKey, let cached = lastImage {
            return cached
        }

        let content = HStack(spacing: 4) {
            Image(systemName: symbol)
                .font(.system(size: 13, weight: .medium))
            Text(text)
                .font(.system(size: 12, weight: .medium).monospacedDigit())
        }
        .foregroundStyle(.black)
        .fixedSize()
        .padding(.horizontal, 2)
        .frame(height: 18)

        let renderer = ImageRenderer(content: content)
        renderer.scale = backingScale
        guard let nsImage = renderer.nsImage else { return nil }
        nsImage.isTemplate = true

        lastKey = key
        lastImage = nsImage
        return nsImage
    }
}
