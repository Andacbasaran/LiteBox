import SwiftUI
import AppKit

struct MenuBarView: View {
    @EnvironmentObject var appState: AppState
    @Environment(\.openWindow) var openWindow

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("LiteBox", systemImage: "shippingbox.fill")
                    .font(.headline)
                Spacer()
                Text(String(format: "%.1f MB RAM", appState.globalStatus.total_ram_mb))
                    .font(.caption.monospaced().bold())
                    .foregroundStyle(appState.globalStatus.total_ram_mb > 0 ? .green : .secondary)
            }

            Divider()

            if appState.globalStatus.projects.isEmpty {
                Text("Henüz proje eklenmedi.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 6)
            } else {
                ForEach(appState.globalStatus.projects) { project in
                    HStack {
                        Circle()
                            .fill(project.running_services > 0 ? Color.green : Color.gray.opacity(0.4))
                            .frame(width: 8, height: 8)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(project.config.name)
                                .font(.subheadline.weight(.medium))
                                .lineLimit(1)
                            Text(project.running_services > 0
                                 ? String(format: "%.1f MB • %d servis", project.total_ram_mb, project.running_services)
                                 : "Durduruldu")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button(project.running_services > 0 ? "Durdur" : "Başlat") {
                            Task {
                                if project.running_services > 0 {
                                    await appState.stopProject(project.id)
                                } else {
                                    await appState.startProject(project.id)
                                }
                            }
                        }
                        .controlSize(.small)
                        .buttonStyle(.bordered)
                        .disabled(appState.isBusy)
                    }
                }
            }

            Divider()

            HStack {
                Button("LiteBox'ı Aç") {
                    openWindow(id: "main")
                    NSApp.activate(ignoringOtherApps: true)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)

                if appState.globalStatus.running_projects > 0 {
                    Button("Tümünü Durdur") {
                        Task { await appState.stopAll() }
                    }
                    .controlSize(.small)
                }

                Spacer()

                Button("Çıkış") {
                    NSApp.terminate(nil)
                }
                .controlSize(.small)
            }
        }
        .padding(12)
        .frame(width: 300)
    }
}
