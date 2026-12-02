import SwiftUI

struct ContentView: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        NavigationSplitView {
            sidebar
                .navigationSplitViewColumnWidth(min: 230, ideal: 255, max: 300)
        } detail: {
            detailView
        }
        .sheet(isPresented: $appState.showingNewProjectSheet) {
            NewProjectSheet()
                .environmentObject(appState)
        }
        .alert("LiteBox", isPresented: Binding(
            get: { appState.errorMessage != nil },
            set: { if !$0 { appState.errorMessage = nil } }
        )) {
            Button("Tamam", role: .cancel) {
                appState.errorMessage = nil
            }
        } message: {
            Text(appState.errorMessage ?? "")
        }
        .overlay(alignment: .bottomTrailing) {
            if appState.isBusy {
                HStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.small)
                    Text(appState.busyLabel)
                        .font(.caption)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(.ultraThinMaterial, in: Capsule())
                .shadow(radius: 4)
                .padding(16)
            }
        }
    }

    private var sidebar: some View {
        VStack(spacing: 0) {
            // Live RAM + SSD summary card
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Label("LiteBox", systemImage: "shippingbox.fill")
                        .font(.headline)
                    Spacer()
                    Text("VM Yok")
                        .font(.caption2.bold())
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Color.green.opacity(0.18), in: Capsule())
                        .foregroundStyle(.green)
                }

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Canlı RAM")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                        Text(String(format: "%.1f MB", appState.globalStatus.total_ram_mb))
                            .font(.system(.subheadline, design: .monospaced).bold())
                            .foregroundStyle(appState.globalStatus.total_ram_mb > 0 ? .green : .secondary)
                    }
                    Divider().frame(height: 24)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("SSD Veri")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                        Text(String(format: "%.1f MB", appState.globalStatus.total_disk_mb))
                            .font(.system(.subheadline, design: .monospaced).bold())
                    }
                }
            }
            .padding(12)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
            .padding(.horizontal, 12)
            .padding(.top, 10)
            .padding(.bottom, 6)

            List(selection: $appState.selection) {
                Section("Projeler (\(appState.globalStatus.projects.count))") {
                    ForEach(appState.globalStatus.projects) { project in
                        HStack(spacing: 8) {
                            Circle()
                                .fill(project.running_services > 0 ? Color.green : Color.gray.opacity(0.45))
                                .frame(width: 8, height: 8)

                            VStack(alignment: .leading, spacing: 2) {
                                Text(project.config.name)
                                    .font(.body.weight(.medium))
                                    .lineLimit(1)
                                Text(project.running_services > 0
                                     ? String(format: "%.1f MB RAM", project.total_ram_mb)
                                     : "Durduruldu")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            Spacer()
                        }
                        .tag(SidebarSelection.project(project.id))
                    }
                }

                Section("Sistem") {
                    Label("Servisler & Homebrew", systemImage: "wrench.and.screwdriver")
                        .tag(SidebarSelection.runtimes)
                }
            }
            .listStyle(.sidebar)

            Divider()

            HStack {
                Button {
                    appState.showingNewProjectSheet = true
                } label: {
                    Label("Yeni Proje", systemImage: "plus")
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)

                Spacer()

                if appState.globalStatus.running_projects > 0 {
                    Button {
                        Task { await appState.stopAll() }
                    } label: {
                        Image(systemName: "stop.circle")
                    }
                    .help("Tüm servisleri durdur")
                    .buttonStyle(.borderless)
                }

                Button {
                    Task { await appState.refreshAll() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .help("Yenile")
                .buttonStyle(.borderless)
            }
            .padding(10)
        }
    }

    @ViewBuilder
    private var detailView: some View {
        switch appState.selection {
        case .project(let id):
            if let project = appState.globalStatus.projects.first(where: { $0.id == id }) {
                ProjectDetailView(project: project)
            } else {
                emptyState
            }
        case .runtimes:
            RuntimesView()
        case .none:
            emptyState
        }
    }

    private var emptyState: some View {
        VStack(spacing: 14) {
            Image(systemName: "shippingbox")
                .font(.system(size: 46))
                .foregroundStyle(.secondary)
            Text("LiteBox'a Hoş Geldin")
                .font(.title2.bold())
            Text("VM ve Docker RAM yükü olmadan, SSD izole klasörlerle PHP, MySQL ve Redis çalıştır.")
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 400)
            Button {
                appState.showingNewProjectSheet = true
            } label: {
                Label("İlk Projeni Ekle", systemImage: "plus")
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
