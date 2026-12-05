import SwiftUI
import AppKit

struct MenuBarView: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var updater: UpdateManager
    @Environment(\.openWindow) var openWindow

    var body: some View {
        let status = appState.globalStatus

        VStack(alignment: .leading, spacing: 0) {
            // Header
            HStack(spacing: 10) {
                Image(nsImage: NSApp.applicationIconImage)
                    .resizable()
                    .frame(width: 34, height: 34)
                VStack(alignment: .leading, spacing: 1) {
                    Text("LiteBox")
                        .font(.headline)
                    Text(status.running_projects > 0
                         ? "\(status.running_projects) proje çalışıyor"
                         : "Tüm projeler uykuda")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                VStack(alignment: .trailing, spacing: 0) {
                    Text(formatMB(status.total_ram_mb))
                        .font(.system(.title3, design: .rounded).weight(.semibold))
                        .monospacedDigit()
                        .foregroundStyle(status.total_ram_mb > 0 ? Color.green : Color.secondary)
                    Text("Bellek")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
            }
            .padding(12)

            if let update = updater.availableUpdate {
                Button {
                    Task { await updater.installAvailableUpdate() }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "arrow.down.circle.fill")
                        Text(updater.isInstalling ? (updater.statusText ?? "Güncelleniyor…") : "v\(update.version) Güncelle ve Yeniden Başlat")
                            .font(.caption.weight(.semibold))
                        Spacer()
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .foregroundStyle(.white)
                    .background(Color.accentColor.gradient, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                }
                .buttonStyle(.plain)
                .disabled(updater.isInstalling)
                .padding(.horizontal, 12)
                .padding(.bottom, 10)
            }

            if status.host_vm.running {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange)
                    Text("\(status.host_vm.runtime_name) \(formatMB(status.host_vm.rss_mb)) kullanıyor")
                        .font(.caption)
                    Spacer()
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .padding(.horizontal, 12)
                .padding(.bottom, 10)
            }

            Divider()

            // Projects
            if status.projects.isEmpty {
                Text("Henüz proje eklenmedi.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 18)
            } else {
                VStack(spacing: 0) {
                    ForEach(status.projects) { project in
                        let running = project.running_services > 0
                        HStack(spacing: 10) {
                            Button {
                                appState.selection = .project(project.id)
                                openWindow(id: "main")
                                NSApp.activate(ignoringOtherApps: true)
                            } label: {
                                HStack(spacing: 10) {
                                    ProjectAvatar(name: project.config.name, size: 26, active: running)
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(project.config.name)
                                            .font(.callout.weight(.medium))
                                            .lineLimit(1)
                                        Text(running ? "\(formatMB(project.total_ram_mb)) · \(project.running_services) servis" : "Uykuda")
                                            .font(.caption)
                                            .foregroundStyle(running ? .green : .secondary)
                                    }
                                    Spacer()
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)

                            if running && project.config.php.enabled {
                                Button {
                                    if let url = URL(string: "http://127.0.0.1:\(project.config.php.port)") {
                                        NSWorkspace.shared.open(url)
                                    }
                                } label: {
                                    Image(systemName: "arrow.up.forward.app")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                                .buttonStyle(.borderless)
                                .help("Tarayıcıda aç (:\(project.config.php.port))")
                            }

                            Toggle("", isOn: Binding(
                                get: { running },
                                set: { on in
                                    Task {
                                        if on {
                                            await appState.startProject(project.id)
                                        } else {
                                            await appState.stopProject(project.id)
                                        }
                                    }
                                }
                            ))
                            .toggleStyle(.switch)
                            .labelsHidden()
                            .controlSize(.small)
                            .disabled(appState.isBusy)
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                    }
                }
                .padding(.vertical, 4)
            }

            Divider()

            // Footer
            HStack(spacing: 14) {
                Button("LiteBox'ı Aç") {
                    openWindow(id: "main")
                    NSApp.activate(ignoringOtherApps: true)
                }
                if status.running_projects > 0 {
                    Button("Tümünü Durdur") {
                        Task { await appState.stopAll() }
                    }
                }
                Spacer()
                Button {
                    NSApp.terminate(nil)
                } label: {
                    Image(systemName: "power")
                }
                .help("LiteBox'tan çık")
            }
            .buttonStyle(.borderless)
            .font(.callout)
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
        }
        .frame(width: 320)
    }
}
