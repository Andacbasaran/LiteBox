import SwiftUI

@main
struct LiteBoxApp: App {
    @StateObject private var appState = AppState()

    var body: some Scene {
        WindowGroup("LiteBox", id: "main") {
            ContentView()
                .environmentObject(appState)
                .frame(minWidth: 880, minHeight: 580)
        }
        .windowStyle(.titleBar)
        .defaultSize(width: 1020, height: 660)

        MenuBarExtra {
            MenuBarView()
                .environmentObject(appState)
        } label: {
            HStack(spacing: 4) {
                Image(systemName: appState.globalStatus.running_projects > 0 ? "shippingbox.fill" : "shippingbox")
                if appState.globalStatus.total_ram_mb > 0 {
                    Text(String(format: "%.0f MB", appState.globalStatus.total_ram_mb))
                }
            }
        }
        .menuBarExtraStyle(.window)
    }
}
