import SwiftUI
import AppKit

@main
struct LiteBoxApp: App {
    @NSApplicationDelegateAdaptor(LiteBoxAppDelegate.self) private var appDelegate
    @StateObject private var appState = AppState()
    @StateObject private var updater = UpdateManager()
    @AppStorage(WindowCloseBehavior.menuBarStorageKey) private var showMenuBarIcon: Bool = true
    @AppStorage(L10n.storageKey) private var appLanguage: String = AppLanguage.system.rawValue

    var body: some Scene {
        Window("LiteBox", id: "main") {
            ContentView()
                .id(appLanguage)
                .environmentObject(appState)
                .environmentObject(updater)
                .frame(minWidth: 900, minHeight: 600)
                .onAppear {
                    if !LiteBoxAppDelegate.isSuppressingInitialLaunch {
                        LiteBoxAppDelegate.activateForWindowPresentation()
                    }
                }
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
                .onAppear {
                    LiteBoxAppDelegate.activateForWindowPresentation()
                }
        }
    }
}

enum WindowCloseBehavior: String, CaseIterable, Identifiable {
    case hideToMenuBar = "hideToMenuBar"
    case quitApp = "quitApp"
    case keepInDock = "keepInDock"

    static let storageKey = "windowCloseBehavior"
    static let menuBarStorageKey = "showMenuBarIcon"
    static let startInBackgroundStorageKey = "startInBackground"

    var id: String { rawValue }

    var title: String {
        switch self {
        case .hideToMenuBar:
            return L10n.t("Menü çubuğuna gizle", en: "Hide to menu bar")
        case .quitApp:
            return L10n.t("Uygulamadan çık", en: "Quit application")
        case .keepInDock:
            return L10n.t("Dock'ta açık bırak", en: "Keep in Dock")
        }
    }

    var caption: String {
        switch self {
        case .hideToMenuBar:
            return L10n.t(
                "Pencere kapanır, Dock'tan kalkar ve üst menü çubuğunda çalışmaya devam eder.",
                en: "Closes the window, hides the Dock icon, and stays in the menu bar."
            )
        case .quitApp:
            return L10n.t(
                "Pencere kapatıldığında LiteBox'tan tamamen çıkar (Dock'ta nokta kalmaz).",
                en: "Quits LiteBox completely when the window closes (no Dock indicator)."
            )
        case .keepInDock:
            return L10n.t(
                "Standart macOS davranışı: pencere kapanır, uygulama Dock'ta açık kalır.",
                en: "Standard macOS behavior: closes the window and stays in the Dock."
            )
        }
    }

    static func current(defaults: UserDefaults = .standard) -> WindowCloseBehavior {
        if let raw = defaults.string(forKey: storageKey),
           let parsed = WindowCloseBehavior(rawValue: raw) {
            return parsed
        }
        return .hideToMenuBar
    }

    static func effective(behavior: WindowCloseBehavior, showMenuBarIcon: Bool) -> WindowCloseBehavior {
        if behavior == .hideToMenuBar && !showMenuBarIcon {
            return .quitApp
        }
        return behavior
    }

    static func currentEffective(defaults: UserDefaults = .standard) -> WindowCloseBehavior {
        let showMenuBar = isMenuBarIconEnabled(defaults: defaults)
        return effective(behavior: current(defaults: defaults), showMenuBarIcon: showMenuBar)
    }

    static func isMenuBarIconEnabled(defaults: UserDefaults = .standard) -> Bool {
        if defaults.object(forKey: menuBarStorageKey) == nil {
            return true
        }
        return defaults.bool(forKey: menuBarStorageKey)
    }

    static func shouldStartInBackground(defaults: UserDefaults = .standard) -> Bool {
        defaults.bool(forKey: startInBackgroundStorageKey) && isMenuBarIconEnabled(defaults: defaults)
    }
}

final class LiteBoxAppDelegate: NSObject, NSApplicationDelegate {
    @MainActor static var isSuppressingInitialLaunch: Bool = false

    private var windowCloseObserver: NSObjectProtocol?
    private var windowKeyObserver: NSObjectProtocol?

    func applicationWillFinishLaunching(_ notification: Notification) {
        if WindowCloseBehavior.shouldStartInBackground() {
            MainActor.assumeIsolated {
                Self.isSuppressingInitialLaunch = true
                NSApp.setActivationPolicy(.accessory)
            }
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        windowCloseObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.willCloseNotification,
            object: nil,
            queue: .main
        ) { [weak self] note in
            guard let closingWindow = note.object as? NSWindow else { return }
            self?.handleWindowWillClose(closingWindow)
        }

        windowKeyObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didBecomeKeyNotification,
            object: nil,
            queue: .main
        ) { note in
            guard let window = note.object as? NSWindow,
                  Self.isAppWindow(window) else { return }
            MainActor.assumeIsolated {
                guard !Self.isSuppressingInitialLaunch else { return }
                if NSApp.activationPolicy() != .regular {
                    NSApp.setActivationPolicy(.regular)
                }
            }
        }

        if WindowCloseBehavior.shouldStartInBackground() {
            DispatchQueue.main.async { [weak self] in
                self?.hideInitialMainWindowsForBackgroundLaunch()
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { [weak self] in
                MainActor.assumeIsolated {
                    if Self.isSuppressingInitialLaunch {
                        self?.hideInitialMainWindowsForBackgroundLaunch()
                        Self.isSuppressingInitialLaunch = false
                    }
                }
            }
        }
    }

    private func hideInitialMainWindowsForBackgroundLaunch() {
        MainActor.assumeIsolated {
            guard Self.isSuppressingInitialLaunch else { return }
            for window in NSApp.windows where Self.isAppWindow(window) {
                window.orderOut(nil)
            }
            if NSApp.activationPolicy() != .accessory {
                NSApp.setActivationPolicy(.accessory)
            }
        }
    }

    deinit {
        if let windowCloseObserver { NotificationCenter.default.removeObserver(windowCloseObserver) }
        if let windowKeyObserver { NotificationCenter.default.removeObserver(windowKeyObserver) }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        WindowCloseBehavior.currentEffective() == .quitApp
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        MainActor.assumeIsolated {
            Self.isSuppressingInitialLaunch = false
        }
        if sender.activationPolicy() != .regular {
            sender.setActivationPolicy(.regular)
        }
        if !flag {
            for window in sender.windows where window.identifier?.rawValue == "main" || window.title == "LiteBox" {
                window.makeKeyAndOrderFront(nil)
                sender.activate(ignoringOtherApps: true)
                return false
            }
        }
        sender.activate(ignoringOtherApps: true)
        return true
    }

    @MainActor
    func applicationDockMenu(_ sender: NSApplication) -> NSMenu? {
        let menu = NSMenu()

        if let appState = AppState.shared {
            let projects = appState.globalStatus.projects
            if !projects.isEmpty {
                let header = NSMenuItem(
                    title: L10n.t("Projeler", en: "Projects"),
                    action: nil,
                    keyEquivalent: ""
                )
                header.isEnabled = false
                menu.addItem(header)

                for project in projects.prefix(8) {
                    let running = project.running_services > 0
                    let dot = running ? "● " : "○ "
                    let item = NSMenuItem(
                        title: "\(dot)\(project.config.name)",
                        action: #selector(dockOpenProject(_:)),
                        keyEquivalent: ""
                    )
                    item.target = self
                    item.representedObject = project.id
                    menu.addItem(item)
                }
                menu.addItem(.separator())
            }
        }

        let newProjectItem = NSMenuItem(
            title: L10n.t("Yeni Proje…", en: "New Project…"),
            action: #selector(dockNewProject),
            keyEquivalent: ""
        )
        newProjectItem.target = self
        menu.addItem(newProjectItem)

        let stopAllItem = NSMenuItem(
            title: L10n.t("Tüm Servisleri Durdur", en: "Stop All Services"),
            action: #selector(dockStopAllServices),
            keyEquivalent: ""
        )
        stopAllItem.target = self
        stopAllItem.isEnabled = (AppState.shared?.globalStatus.running_projects ?? 0) > 0
        menu.addItem(stopAllItem)

        return menu
    }

    @objc private func dockOpenProject(_ sender: NSMenuItem) {
        guard let projectId = sender.representedObject as? String else { return }
        MainActor.assumeIsolated {
            AppState.shared?.selection = .project(projectId)
            bringMainWindowToFront()
        }
    }

    @objc private func dockNewProject() {
        MainActor.assumeIsolated {
            AppState.shared?.showingNewProjectSheet = true
            bringMainWindowToFront()
        }
    }

    @objc private func dockStopAllServices() {
        MainActor.assumeIsolated {
            guard let appState = AppState.shared else { return }
            Task { await appState.stopAll() }
        }
    }

    @MainActor
    private func bringMainWindowToFront() {
        Self.activateForWindowPresentation()
        for window in NSApp.windows where window.identifier?.rawValue == "main" || window.title == "LiteBox" {
            window.makeKeyAndOrderFront(nil)
            return
        }
    }

    @MainActor
    static func activateForWindowPresentation() {
        isSuppressingInitialLaunch = false
        if NSApp.activationPolicy() != .regular {
            NSApp.setActivationPolicy(.regular)
        }
        NSApp.activate(ignoringOtherApps: true)
    }

    static func isAppWindow(_ window: NSWindow) -> Bool {
        window.level == .normal && !window.isSheet && window.canBecomeMain
    }

    private func hasOpenAppWindows(excluding closingWindow: NSWindow?) -> Bool {
        NSApp.windows.contains { win in
            guard win !== closingWindow else { return false }
            guard Self.isAppWindow(win) else { return false }
            return win.isVisible || win.isMiniaturized
        }
    }

    private func handleWindowWillClose(_ closingWindow: NSWindow) {
        guard Self.isAppWindow(closingWindow) else { return }
        guard !hasOpenAppWindows(excluding: closingWindow) else { return }

        let behavior = WindowCloseBehavior.currentEffective()
        switch behavior {
        case .keepInDock:
            break
        case .hideToMenuBar:
            DispatchQueue.main.async { [weak self] in
                guard let self, !self.hasOpenAppWindows(excluding: nil) else { return }
                if WindowCloseBehavior.currentEffective() == .hideToMenuBar {
                    NSApp.setActivationPolicy(.accessory)
                }
            }
        case .quitApp:
            DispatchQueue.main.async { [weak self] in
                guard let self, !self.hasOpenAppWindows(excluding: nil) else { return }
                if WindowCloseBehavior.currentEffective() == .quitApp {
                    NSApp.terminate(nil)
                }
            }
        }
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
