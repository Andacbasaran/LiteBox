import SwiftUI
import AppKit

struct ProjectDetailView: View {
    @EnvironmentObject var appState: AppState
    let project: ProjectStatus
    @State private var confirmDelete = false

    private var isRunning: Bool { project.running_services > 0 }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                headerSection
                telemetrySection
                servicesSection
                logsSection
            }
            .padding(20)
        }
        .onChange(of: project.id) { _, newId in
            Task { await appState.loadLogs(for: newId) }
        }
        .onAppear {
            Task { await appState.loadLogs(for: project.id) }
        }
        .confirmationDialog(
            "'\(project.config.name)' projesini kaldırmak istiyor musun?",
            isPresented: $confirmDelete,
            titleVisibility: .visible
        ) {
            Button("Sadece Listeden Kaldır (SSD verisi kalsın)") {
                Task { await appState.removeProject(project.id, deleteData: false) }
            }
            Button("Projeyi ve SSD Verilerini Sil", role: .destructive) {
                Task { await appState.removeProject(project.id, deleteData: true) }
            }
            Button("İptal", role: .cancel) {}
        }
    }

    private var headerSection: some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Circle()
                        .fill(isRunning ? Color.green : Color.gray.opacity(0.5))
                        .frame(width: 10, height: 10)
                    Text(project.config.name)
                        .font(.title2.bold())
                    Text(project.config.id)
                        .font(.caption.monospaced())
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Color.secondary.opacity(0.14), in: RoundedRectangle(cornerRadius: 4))
                }
                Text(project.config.path)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }

            Spacer()

            HStack(spacing: 8) {
                if isRunning {
                    Button {
                        Task { await appState.restartProject(project.id) }
                    } label: {
                        Label("Yeniden Başlat", systemImage: "arrow.clockwise")
                    }
                    .disabled(appState.isBusy)

                    Button(role: .destructive) {
                        Task { await appState.stopProject(project.id) }
                    } label: {
                        Label("Durdur", systemImage: "stop.fill")
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(.red)
                    .disabled(appState.isBusy)
                } else {
                    Button {
                        Task { await appState.startProject(project.id) }
                    } label: {
                        Label("Başlat", systemImage: "play.fill")
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(.green)
                    .disabled(appState.isBusy)
                }

                Menu {
                    if project.config.php.enabled {
                        Button("Tarayıcıda Aç (localhost:\(project.config.php.port))") {
                            if let url = URL(string: "http://127.0.0.1:\(project.config.php.port)") {
                                NSWorkspace.shared.open(url)
                            }
                        }
                    }
                    Button("Proje Klasörünü Finder'da Aç") {
                        NSWorkspace.shared.open(URL(fileURLWithPath: project.config.path))
                    }
                    Button("SSD Veri Klasörünü Aç (~/.litebox)") {
                        NSWorkspace.shared.open(URL(fileURLWithPath: project.data_dir))
                    }
                    Divider()
                    Button("Projeyi Kaldır...", role: .destructive) {
                        confirmDelete = true
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .menuStyle(.borderlessButton)
                .frame(width: 28)
            }
        }
    }

    private var telemetrySection: some View {
        HStack(spacing: 12) {
            metricCard(
                title: "Canlı RAM Tüketimi",
                value: String(format: "%.1f MB", project.total_ram_mb),
                subtitle: isRunning ? "Docker VM (~3,000 MB) yerine native" : "Kapalıyken 0 MB RAM",
                icon: "memorychip",
                tint: isRunning ? .green : .secondary
            )
            metricCard(
                title: "İzole SSD Depolama",
                value: String(format: "%.1f MB", project.disk_mb),
                subtitle: "MySQL + Redis + PHP config",
                icon: "internaldrive",
                tint: .blue
            )
            metricCard(
                title: "Aktif Servisler",
                value: "\(project.running_services) / \(project.services.filter { $0.enabled }.count)",
                subtitle: isRunning ? "Çalışıyor" : "Beklemede",
                icon: "bolt.horizontal.circle",
                tint: isRunning ? .orange : .secondary
            )
        }
    }

    private func metricCard(title: String, value: String, subtitle: String, icon: String, tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Image(systemName: icon)
                    .foregroundStyle(tint)
                Text(title)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Text(value)
                .font(.system(.title3, design: .monospaced).bold())
            Text(subtitle)
                .font(.caption2)
                .foregroundStyle(.secondary)
                .lineLimit(1)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
    }

    private var servicesSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Servisler")
                .font(.headline)

            ForEach(project.services) { svc in
                HStack(spacing: 14) {
                    Circle()
                        .fill(svc.metrics.running ? Color.green : (svc.enabled ? Color.orange.opacity(0.5) : Color.gray.opacity(0.3)))
                        .frame(width: 10, height: 10)

                    VStack(alignment: .leading, spacing: 3) {
                        HStack(spacing: 8) {
                            Text(svc.name.uppercased())
                                .font(.headline)
                            Text("Port \(svc.port)")
                                .font(.caption.monospaced())
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Color.secondary.opacity(0.14), in: Capsule())
                            Text("Limit: \(svc.memory_limit)")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                            if !svc.enabled {
                                Text("Devre Dışı")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                        }

                        HStack(spacing: 12) {
                            Text(svc.endpoint)
                                .font(.caption.monospaced())
                                .foregroundStyle(.secondary)
                            if let pid = svc.metrics.pid, svc.metrics.running {
                                Text("PID \(pid)")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(.secondary)
                                Text("Süre: \(svc.metrics.uptime)")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }

                    Spacer()

                    VStack(alignment: .trailing, spacing: 2) {
                        Text(String(format: "%.1f MB", svc.metrics.rss_mb))
                            .font(.system(.subheadline, design: .monospaced).bold())
                            .foregroundStyle(svc.metrics.running ? .green : .secondary)
                        Text(String(format: "CPU %.1f%%", svc.metrics.cpu_percent))
                            .font(.caption2.monospaced())
                            .foregroundStyle(.secondary)
                    }

                    HStack(spacing: 6) {
                        if svc.name == "php" && svc.metrics.running {
                            Button {
                                if let url = URL(string: svc.endpoint) {
                                    NSWorkspace.shared.open(url)
                                }
                            } label: {
                                Image(systemName: "safari")
                            }
                            .help("Tarayıcıda aç")
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        } else {
                            Button {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(svc.endpoint, forType: .string)
                            } label: {
                                Image(systemName: "doc.on.doc")
                            }
                            .help("Bağlantı adresini kopyala")
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }

                        Button {
                            Task {
                                await appState.toggleService(
                                    projectId: project.id,
                                    service: svc.name,
                                    currentlyRunning: svc.metrics.running
                                )
                            }
                        } label: {
                            Image(systemName: svc.metrics.running ? "stop.fill" : "play.fill")
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(svc.metrics.running ? .red : .green)
                        .controlSize(.small)
                        .disabled(appState.isBusy)
                    }
                }
                .padding(12)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
            }
        }
    }

    private var logsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Canlı Loglar")
                    .font(.headline)

                Picker("", selection: $appState.selectedLogService) {
                    Text("Tümü").tag("all")
                    Text("PHP").tag("php")
                    Text("MySQL").tag("mysql")
                    Text("Redis").tag("redis")
                }
                .pickerStyle(.segmented)
                .frame(width: 260)
                .onChange(of: appState.selectedLogService) { _, _ in
                    Task { await appState.loadLogs(for: project.id) }
                }

                Spacer()

                Button("Yenile") {
                    Task { await appState.loadLogs(for: project.id) }
                }
                .controlSize(.small)

                Button("Temizle") {
                    Task { await appState.clearLogs(for: project.id) }
                }
                .controlSize(.small)
            }

            ScrollView {
                Text(appState.logsText)
                    .font(.system(.caption, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
            }
            .frame(minHeight: 160, maxHeight: 240)
            .background(Color.black.opacity(0.85), in: RoundedRectangle(cornerRadius: 8))
            .foregroundStyle(Color.green.opacity(0.9))
        }
    }
}
