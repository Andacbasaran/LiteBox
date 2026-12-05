import SwiftUI
import Charts

struct ContentView: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        NavigationSplitView {
            SidebarView()
                .navigationSplitViewColumnWidth(min: 230, ideal: 256, max: 320)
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
        .sheet(isPresented: $appState.showingCommandPalette) {
            CommandPaletteView()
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
            .animation(.spring(duration: 0.3), value: appState.isBusy)
            .animation(.spring(duration: 0.3), value: appState.toastMessage)
        }
    }

    @ViewBuilder
    private var detail: some View {
        switch appState.selection {
        case .overview:
            if appState.globalStatus.projects.isEmpty {
                WelcomeView()
            } else {
                OverviewDashboardView()
            }
        case .project(let id):
            if let project = appState.globalStatus.projects.first(where: { $0.id == id }) {
                ProjectDetailView(project: project)
            } else {
                OverviewDashboardView()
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
    @State private var searchText: String = ""

    private var filteredProjects: [ProjectStatus] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return appState.globalStatus.projects }
        return appState.globalStatus.projects.filter {
            $0.config.name.lowercased().contains(q)
                || $0.config.path.lowercased().contains(q)
                || ($0.framework?.lowercased().contains(q) ?? false)
        }
    }

    var body: some View {
        List(selection: $appState.selection) {
            Section("Çalışma Alanı") {
                Label("Genel Bakış", systemImage: "square.grid.2x2")
                    .tag(SidebarSelection.overview)
                Label("Servisler", systemImage: "shippingbox")
                    .tag(SidebarSelection.runtimes)
            }

            Section("Projeler (\(appState.globalStatus.projects.count))") {
                if filteredProjects.isEmpty {
                    Text(appState.globalStatus.projects.isEmpty ? "Henüz proje yok" : "Eşleşen proje yok")
                        .foregroundStyle(.secondary)
                        .font(.callout)
                }
                ForEach(filteredProjects) { project in
                    SidebarProjectRow(project: project)
                        .tag(SidebarSelection.project(project.id))
                }
            }
        }
        .listStyle(.sidebar)
        .searchable(text: $searchText, placement: .sidebar, prompt: "Proje ara…")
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
                        .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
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

struct SidebarProjectRow: View {
    @EnvironmentObject var appState: AppState
    let project: ProjectStatus
    @State private var isHovered = false

    var body: some View {
        let running = project.running_services > 0
        HStack(spacing: 8) {
            ProjectAvatar(name: project.config.name, size: 24, active: running)
            VStack(alignment: .leading, spacing: 1) {
                Text(project.config.name)
                    .font(.callout.weight(.medium))
                    .lineLimit(1)
                Text(running ? "\(formatMB(project.total_ram_mb)) · \(project.running_services) servis" : "Uykuda")
                    .font(.caption2)
                    .foregroundStyle(running ? .green : .secondary)
                    .monospacedDigit()
            }
            Spacer(minLength: 4)
            if isHovered {
                Button {
                    Task {
                        if running {
                            await appState.stopProject(project.id)
                        } else {
                            await appState.startProject(project.id)
                        }
                    }
                } label: {
                    Image(systemName: running ? "stop.fill" : "play.fill")
                        .font(.caption2)
                        .foregroundStyle(running ? .red : .green)
                        .frame(width: 20, height: 20)
                        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 5))
                }
                .buttonStyle(.plain)
                .disabled(appState.isBusy)
                .help(running ? "Projeyi durdur" : "Projeyi başlat")
            }
        }
        .padding(.vertical, 2)
        .onHover { isHovered = $0 }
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

struct MemorySummaryCard: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        let lite = appState.globalStatus.total_ram_mb
        let disk = appState.globalStatus.total_disk_mb
        let vm = appState.globalStatus.host_vm
        let scale = max(lite, vm.running ? vm.rss_mb : 0, 1)

        VStack(alignment: .leading, spacing: 8) {
            Text("KAYNAK KULLANIMI")
                .font(.caption2.weight(.semibold))
                .foregroundStyle(.secondary)
                .tracking(0.5)

            bar(label: "LiteBox RAM", value: lite, fraction: lite / scale, tint: .green)

            HStack(spacing: 5) {
                Image(systemName: "internaldrive")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                Text("Proje Verileri (Disk)")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer()
                Text(formatMB(disk))
                    .font(.caption2.monospacedDigit().weight(.medium))
                    .foregroundStyle(.secondary)
            }
            .help("~/.litebox/projects/ altındaki izole veritabanı ve servis dosyalarının toplam disk boyutu")

            if vm.running {
                Divider()
                    .padding(.vertical, 1)
                VStack(alignment: .leading, spacing: 4) {
                    Text("Harici Sanal Makine (Açık)")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(.orange)
                    bar(label: vm.runtime_name, value: vm.rss_mb, fraction: vm.rss_mb / scale, tint: .orange)
                }
                .help("LiteBox'a ait değildir; arka planda çalışan Docker/OrbStack sanal makinesinin RAM tüketimidir.")
            }
        }
        .padding(11)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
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
                    RoundedRectangle(cornerRadius: 2).fill(.quaternary)
                    RoundedRectangle(cornerRadius: 2)
                        .fill(tint)
                        .frame(width: max(value > 0 ? 4 : 0, geo.size.width * min(fraction, 1)))
                }
            }
            .frame(height: 4)
        }
    }
}

// MARK: - Overview Dashboard

struct OverviewDashboardView: View {
    @EnvironmentObject var appState: AppState

    private var activeServices: [(project: ProjectStatus, service: ServiceStatus)] {
        appState.globalStatus.projects.flatMap { proj in
            proj.services.filter { $0.metrics.running }.map { (proj, $0) }
        }
    }

    var body: some View {
        let status = appState.globalStatus
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                // Top metric strip
                HStack(spacing: 12) {
                    FlatMetricCard(
                        title: "Canlı Bellek",
                        value: formatMB(status.total_ram_mb),
                        caption: status.total_ram_mb == 0 ? "Boşta 0 MB RAM" : "\(status.running_projects) aktif proje",
                        symbol: "memorychip",
                        tint: .green
                    )
                    FlatMetricCard(
                        title: "İzole SSD",
                        value: formatMB(status.total_disk_mb),
                        caption: "\(status.projects.count) kayıtlı proje",
                        symbol: "internaldrive",
                        tint: .blue
                    )
                    FlatMetricCard(
                        title: "Aktif Servisler",
                        value: "\(activeServices.count)",
                        caption: activeServices.isEmpty ? "Tüm servisler uykuda" : "Native macOS süreci",
                        symbol: "bolt.horizontal.fill",
                        tint: .indigo
                    )
                    FlatMetricCard(
                        title: "VM Durumu",
                        value: status.host_vm.running ? formatMB(status.host_vm.rss_mb) : "0 MB",
                        caption: status.host_vm.running ? "\(status.host_vm.runtime_name) açık" : "Sanal makine kapalı",
                        symbol: status.host_vm.running ? "exclamationmark.triangle.fill" : "checkmark.shield.fill",
                        tint: status.host_vm.running ? .orange : .green
                    )
                }

                // Live Memory Chart
                if appState.ramHistory.count >= 2 {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Text("Canlı Bellek Kullanımı")
                                .font(.headline)
                            Spacer()
                            Text("Son 3 dakika")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        let showVM = appState.ramHistory.contains { $0.vm > 0 }
                        Chart {
                            ForEach(appState.ramHistory) { s in
                                AreaMark(x: .value("Zaman", s.date), y: .value("MB", s.litebox))
                                    .foregroundStyle(Color.green.opacity(0.12))
                                    .interpolationMethod(.monotone)
                                LineMark(x: .value("Zaman", s.date), y: .value("MB", s.litebox))
                                    .foregroundStyle(by: .value("Kaynak", "LiteBox"))
                                    .interpolationMethod(.monotone)
                                if showVM {
                                    LineMark(x: .value("Zaman", s.date), y: .value("MB", s.vm))
                                        .foregroundStyle(by: .value("Kaynak", "Sanal Makine"))
                                        .interpolationMethod(.monotone)
                                }
                            }
                        }
                        .chartForegroundStyleScale(["LiteBox": Color.green, "Sanal Makine": Color.orange])
                        .chartXAxis(.hidden)
                        .chartYAxis {
                            AxisMarks(position: .leading) { value in
                                AxisGridLine()
                                AxisValueLabel {
                                    if let mb = value.as(Double.self) {
                                        Text("\(Int(mb)) MB").font(.caption2)
                                    }
                                }
                            }
                        }
                        .frame(height: 150)
                    }
                    .padding(16)
                    .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
                    )
                }

                // Active Ports & Services at a glance
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text("Aktif Portlar ve Servisler")
                            .font(.headline)
                        Spacer()
                        if status.running_projects > 0 {
                            Button("Tümünü Durdur") {
                                Task { await appState.stopAll() }
                            }
                            .controlSize(.small)
                            .disabled(appState.isBusy)
                        }
                    }

                    if activeServices.isEmpty {
                        HStack(spacing: 10) {
                            Image(systemName: "moon.stars")
                                .foregroundStyle(.secondary)
                            Text("Şu anda çalışan servis yok. Sol menüden bir proje seçip başlatabilirsiniz.")
                                .font(.callout)
                                .foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 12)
                    } else {
                        VStack(spacing: 0) {
                            ForEach(Array(activeServices.enumerated()), id: \.offset) { idx, item in
                                let style = ServiceStyle.of(item.service.name)
                                HStack(spacing: 12) {
                                    IconTile(symbol: style.symbol, tint: style.tint, size: 26)
                                    VStack(alignment: .leading, spacing: 1) {
                                        HStack(spacing: 6) {
                                            Text(item.project.config.name)
                                                .font(.callout.weight(.semibold))
                                            Text("· \(style.title)")
                                                .font(.callout)
                                                .foregroundStyle(.secondary)
                                        }
                                        Text(item.service.endpoint)
                                            .font(.caption.monospaced())
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Text(":\(item.service.port)")
                                        .font(.caption.monospaced().weight(.semibold))
                                        .padding(.horizontal, 7)
                                        .padding(.vertical, 2)
                                        .background(Color.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 5))
                                    Text(formatMB(item.service.metrics.rss_mb))
                                        .font(.callout.monospacedDigit())
                                        .frame(width: 60, alignment: .trailing)
                                    Button("Aç") {
                                        appState.selection = .project(item.project.id)
                                    }
                                    .controlSize(.small)
                                }
                                .padding(.horizontal, 12)
                                .padding(.vertical, 9)
                                if idx < activeServices.count - 1 {
                                    Divider().padding(.leading, 50)
                                }
                            }
                        }
                        .background(Color(nsColor: .windowBackgroundColor), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .strokeBorder(.separator.opacity(0.6), lineWidth: 0.75)
                        )
                    }
                }
                .padding(16)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
                )
            }
            .padding(22)
        }
        .navigationTitle("Genel Bakış")
        .navigationSubtitle("Sanal makinesiz native macOS çalışma ortamı")
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                Button {
                    appState.showingDockerImportSheet = true
                } label: {
                    Label("Docker'dan Aktar", systemImage: "arrow.triangle.2.circlepath.circle")
                }
                Button {
                    appState.showingNewProjectSheet = true
                } label: {
                    Label("Yeni Proje", systemImage: "plus")
                }
            }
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
                .frame(width: 96, height: 96)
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
