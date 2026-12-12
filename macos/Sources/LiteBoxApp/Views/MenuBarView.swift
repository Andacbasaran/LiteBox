import SwiftUI
import AppKit

struct MenuBarView: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var updater: UpdateManager
    @Environment(\.openWindow) var openWindow
    @AppStorage("stopServicesOnQuit") private var stopServicesOnQuit = false
    @AppStorage(L10n.storageKey) private var appLanguage: String = AppLanguage.system.rawValue

    private func quitTooltip(runningProjects: Int) -> String {
        if stopServicesOnQuit && runningProjects > 0 {
            return L10n.t(
                "LiteBox'tan çık (\(runningProjects) çalışan proje durdurulacak)",
                en: "Quit LiteBox (\(runningProjects) running project(s) will be stopped)"
            )
        }
        return L10n.t("LiteBox'tan çık", en: "Quit LiteBox")
    }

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
                         ? L10n.t("\(status.running_projects) proje çalışıyor", en: "\(status.running_projects) project(s) running")
                         : L10n.t("Tüm projeler uykuda", en: "All projects sleeping"))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                VStack(alignment: .trailing, spacing: 0) {
                    Text(formatMB(status.total_ram_mb))
                        .font(.system(.title3, design: .rounded).weight(.semibold))
                        .monospacedDigit()
                        .foregroundStyle(status.total_ram_mb > 0 ? Color.green : Color.secondary)
                    Text(L10n.t("Bellek", en: "Memory"))
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
            }
            .padding(12)

            if let update = updater.availableUpdate {
                Button {
                    updater.presentUpdatePrompt()
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "arrow.down.circle.fill")
                        Text(updater.isInstalling
                             ? (updater.statusText ?? L10n.t("Güncelleniyor…", en: "Updating…"))
                             : L10n.t("v\(update.version) Hazır · Notları Gör ve Güncelle", en: "v\(update.version) Available · View Notes & Update"))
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
                    Text(L10n.t(
                        "\(status.host_vm.runtime_name) \(formatMB(status.host_vm.rss_mb)) kullanıyor",
                        en: "\(status.host_vm.runtime_name) is using \(formatMB(status.host_vm.rss_mb))"
                    ))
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
                Text(L10n.t("Henüz proje eklenmedi.", en: "No projects added yet."))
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
                                LiteBoxAppDelegate.activateForWindowPresentation()
                                openWindow(id: "main")
                                NSApp.activate(ignoringOtherApps: true)
                            } label: {
                                HStack(spacing: 10) {
                                    ProjectAvatar(name: project.config.name, size: 26, active: running)
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(project.config.name)
                                            .font(.callout.weight(.medium))
                                            .lineLimit(1)
                                        Text(running
                                             ? L10n.t("\(formatMB(project.total_ram_mb)) · \(project.running_services) servis", en: "\(formatMB(project.total_ram_mb)) · \(project.running_services) service(s)")
                                             : L10n.t("Uykuda", en: "Sleeping"))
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
                                .help(L10n.t("Tarayıcıda aç (:\(project.config.php.port))", en: "Open in browser (:\(project.config.php.port))"))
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
                Button(L10n.t("LiteBox'ı Aç", en: "Open LiteBox")) {
                    LiteBoxAppDelegate.activateForWindowPresentation()
                    openWindow(id: "main")
                    NSApp.activate(ignoringOtherApps: true)
                }
                if status.running_projects > 0 {
                    Button(L10n.t("Tümünü Durdur", en: "Stop All")) {
                        Task { await appState.stopAll() }
                    }
                }
                Spacer()
                SettingsLink {
                    Image(systemName: "gearshape")
                }
                .simultaneousGesture(TapGesture().onEnded {
                    LiteBoxAppDelegate.activateForWindowPresentation()
                })
                .help(L10n.t("Ayarlar", en: "Settings"))

                Button {
                    NSApp.terminate(nil)
                } label: {
                    Image(systemName: "power")
                }
                .help(quitTooltip(runningProjects: status.running_projects))
            }
            .buttonStyle(.borderless)
            .font(.callout)
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
        }
        .id(appLanguage)
        .frame(width: 320)
    }
}
