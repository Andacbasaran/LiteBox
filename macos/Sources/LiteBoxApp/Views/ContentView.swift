import SwiftUI

struct ContentView: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        NavigationSplitView {
            SidebarView()
                .navigationSplitViewColumnWidth(min: 220, ideal: 250, max: 320)
        } detail: {
            detail
        }
        .sheet(isPresented: $appState.showingNewProjectSheet) {
            NewProjectSheet(existing: nil)
                .environmentObject(appState)
        }
        .sheet(isPresented: $appState.showingDockerImportSheet) {
            DockerImportSheet()
                .environmentObject(appState)
        }
        .sheet(item: $appState.editingProject) { proj in
            NewProjectSheet(existing: proj)
                .environmentObject(appState)
        }
        .alert("LiteBox", isPresented: Binding(
            get: { appState.errorMessage != nil },
            set: { if !$0 { appState.errorMessage = nil } }
        )) {
            Button("Tamam", role: .cancel) { appState.errorMessage = nil }
        } message: {
            Text(appState.errorMessage ?? "")
        }
        .overlay(alignment: .bottom) {
            Group {
                if appState.isBusy {
                    HUDToast(text: appState.busyLabel, symbol: "", showsSpinner: true)
                } else if let toast = appState.toastMessage {
                    HUDToast(text: toast, symbol: "checkmark.circle.fill")
                }
            }
            .padding(.bottom, 20)
            .transition(.move(edge: .bottom).combined(with: .opacity))
            .animation(.spring(duration: 0.35), value: appState.isBusy)
            .animation(.spring(duration: 0.35), value: appState.toastMessage)
        }
    }

    @ViewBuilder
    private var detail: some View {
        switch appState.selection {
        case .project(let id):
            if let project = appState.globalStatus.projects.first(where: { $0.id == id }) {
                ProjectDetailView(project: project)
            } else {
                WelcomeView()
            }
        case .runtimes:
            RuntimesView()
        case .none:
            WelcomeView()
        }
    }
}

// MARK: - Sidebar

struct SidebarView: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var updater: UpdateManager

    var body: some View {
        List(selection: $appState.selection) {
            Section("Projeler") {
                if appState.globalStatus.projects.isEmpty {
                    Text("Henüz proje yok")
                        .foregroundStyle(.secondary)
                        .font(.callout)
                }
                ForEach(appState.globalStatus.projects) { project in
                    let running = project.running_services > 0
                    Label {
                        VStack(alignment: .leading, spacing: 1) {
                            Text(project.config.name)
                                .lineLimit(1)
                            Text(running ? "\(formatMB(project.total_ram_mb)) · \(project.running_services) servis" : "Uykuda")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    } icon: {
                        ProjectAvatar(name: project.config.name, size: 26, active: running)
                    }
                    .padding(.vertical, 2)
                    .tag(SidebarSelection.project(project.id))
                    .contextMenu {
                        if running {
                            Button("Durdur", systemImage: "stop.fill") {
                                Task { await appState.stopProject(project.id) }
                            }
                            Button("Yeniden Başlat", systemImage: "arrow.clockwise") {
                                Task { await appState.restartProject(project.id) }
                            }
                        } else {
                            Button("Başlat", systemImage: "play.fill") {
                                Task { await appState.startProject(project.id) }
                            }
                        }
                        Divider()
                        Button("Düzenle…", systemImage: "slider.horizontal.3") {
                            appState.editingProject = project.config
                        }
                    }
                }
            }

            Section("Sistem") {
                Label("Servisler", systemImage: "shippingbox")
                    .tag(SidebarSelection.runtimes)
            }
        }
        .listStyle(.sidebar)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 8) {
                if let update = updater.availableUpdate {
                    Button {
                        Task { await updater.installAvailableUpdate() }
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "arrow.down.circle.fill")
                                .foregroundStyle(.white)
                            VStack(alignment: .leading, spacing: 1) {
                                Text("v\(update.version) Güncelle")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(.white)
                                Text(updater.isInstalling ? (updater.statusText ?? "İndiriliyor…") : "Tıkla ve yeniden başlat")
                                    .font(.caption2)
                                    .foregroundStyle(.white.opacity(0.85))
                            }
                            Spacer()
                        }
                        .padding(10)
                        .background(Color.accentColor.gradient, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .disabled(updater.isInstalling)
                }
                MemorySummaryCard()
            }
            .padding(10)
        }
        .toolbar {
            ToolbarItem {
                Menu {
                    Button("Yeni Proje…", systemImage: "plus") {
                        appState.showingNewProjectSheet = true
                    }
                    Button("Docker / OrbStack'tan Aktar…", systemImage: "arrow.triangle.2.circlepath.circle") {
                        appState.showingDockerImportSheet = true
                    }
                    Button("docker-compose.yml İçe Aktar…", systemImage: "square.and.arrow.down") {
                        appState.importDockerCompose()
                    }
                } label: {
                    Label("Ekle", systemImage: "plus")
                }
                .help("Proje ekle veya içe aktar")
            }
        }
    }
}

struct MemorySummaryCard: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        let lite = appState.globalStatus.total_ram_mb
        let vm = appState.globalStatus.host_vm
        let scale = max(lite, vm.running ? vm.rss_mb : 0, 1)

        VStack(alignment: .leading, spacing: 9) {
            HStack {
                Text("Bellek")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                Spacer()
                Text(formatMB(appState.globalStatus.total_disk_mb) + " SSD")
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(.tertiary)
            }
            bar(label: "LiteBox", value: lite, fraction: lite / scale, tint: .green)
            if vm.running {
                bar(label: vm.runtime_name, value: vm.rss_mb, fraction: vm.rss_mb / scale, tint: .orange)
            }
        }
        .padding(11)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(.separator.opacity(0.5), lineWidth: 0.5)
        )
    }

    private func bar(label: String, value: Double, fraction: Double, tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(label).font(.caption).lineLimit(1)
                Spacer()
                Text(formatMB(value))
                    .font(.caption.monospacedDigit().weight(.semibold))
                    .foregroundStyle(tint)
            }
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(.quaternary)
                    Capsule()
                        .fill(tint.gradient)
                        .frame(width: max(4, geo.size.width * min(fraction, 1)))
                }
            }
            .frame(height: 5)
        }
    }
}

// MARK: - Welcome

struct WelcomeView: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        VStack(spacing: 18) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: 112, height: 112)
            VStack(spacing: 6) {
                Text("LiteBox'a Hoş Geldiniz")
                    .font(.largeTitle.weight(.semibold))
                Text("PHP, MySQL, PostgreSQL, Redis ve Mailpit'i sanal makine olmadan çalıştırın.\nKullanılmadığında sıfır bellek.")
                    .font(.title3)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
            HStack(spacing: 12) {
                Button {
                    appState.showingNewProjectSheet = true
                } label: {
                    Label("Yeni Proje", systemImage: "plus")
                        .frame(minWidth: 140)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)

                Button {
                    appState.showingDockerImportSheet = true
                } label: {
                    Label("Docker / OrbStack'tan Aktar", systemImage: "arrow.triangle.2.circlepath.circle")
                        .frame(minWidth: 160)
                }
                .controlSize(.large)
            }
            .padding(.top, 6)
        }
        .padding(40)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .navigationTitle("LiteBox")
    }
}
