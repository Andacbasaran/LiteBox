import SwiftUI
import AppKit
import Charts

enum ProjectDetailTab: String, CaseIterable {
    case services = "Servisler"
    case logs = "Günlükler"
    case envAndDb = "Ortam & Veritabanı"

    var label: String {
        switch self {
        case .services: return L10n.t("Servisler", en: "Services")
        case .logs: return L10n.t("Günlükler", en: "Logs")
        case .envAndDb: return L10n.t("Ortam & Veritabanı", en: "Env & Database")
        }
    }
}

struct ProjectDetailView: View {
    @EnvironmentObject var appState: AppState
    let project: ProjectStatus
    @State private var confirmDelete = false
    @State private var activeTab: ProjectDetailTab = .services
    @State private var logSearch: String = ""
    @State private var selectedDbEngine: String = "mysql"

    private var activeDbEngine: String {
        if project.config.mysql.enabled && project.config.postgres.enabled {
            return selectedDbEngine
        }
        return project.config.mysql.enabled ? "mysql" : "postgres"
    }

    private var isRunning: Bool { project.running_services > 0 }
    private var enabledServices: [ServiceStatus] {
        project.services.filter { $0.enabled || $0.metrics.running }
    }
    private var hasPortConflict: Bool {
        enabledServices.contains { $0.port_conflict }
    }
    private var hasDatabase: Bool {
        project.config.mysql.enabled || project.config.postgres.enabled
    }

    private var filteredLogs: String {
        let q = logSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return appState.logsText }
        let matched = appState.logsText
            .components(separatedBy: .newlines)
            .filter { $0.localizedCaseInsensitiveContains(q) }
        return matched.isEmpty ? "'\(q)' ile eşleşen satır bulunamadı." : matched.joined(separator: "\n")
    }

    var body: some View {
        VStack(spacing: 0) {
            // Flat Project Header Strip
            headerBar
                .padding(.horizontal, 22)
                .padding(.vertical, 14)
                .background(Color(nsColor: .windowBackgroundColor))

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    // 4-Column Flat Metric Strip
                    metricStrip

                    // Port conflict banner with 1-click Auto-Fix
                    if hasPortConflict {
                        portConflictCallout
                    }

                    // Host VM warning if Docker/OrbStack is still running
                    if appState.globalStatus.host_vm.running {
                        vmCallout
                    }

                    // Segmented Tab Bar
                    Picker("", selection: $activeTab) {
                        ForEach(ProjectDetailTab.allCases, id: \.self) { tab in
                            Text(tab.label).tag(tab)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(maxWidth: 420)

                    // Active Tab Content
                    switch activeTab {
                    case .services:
                        servicesTab
                    case .logs:
                        logsTab
                    case .envAndDb:
                        envAndDbTab
                    }
                }
                .padding(22)
            }
        }
        .navigationTitle(project.config.name)
        .navigationSubtitle(project.config.path.replacingOccurrences(of: NSHomeDirectory(), with: "~"))
        .toolbar { toolbarContent }
        .onChange(of: project.id) { _, newId in
            Task { await appState.loadLogs(for: newId) }
        }
        .onChange(of: appState.selectedLogService) { _, _ in
            Task { await appState.loadLogs(for: project.id) }
        }
        .onAppear {
            Task { await appState.loadLogs(for: project.id) }
        }
        .confirmationDialog(
            "“\(project.config.name)” kaldırılsın mı?",
            isPresented: $confirmDelete,
            titleVisibility: .visible
        ) {
            Button("Listeden Kaldır") {
                Task { await appState.removeProject(project.id, deleteData: false) }
            }
            Button("Kaldır ve Verileri Sil", role: .destructive) {
                Task { await appState.removeProject(project.id, deleteData: true) }
            }
            Button("Vazgeç", role: .cancel) {}
        } message: {
            Text("Veriler silinirse bu projenin MySQL, PostgreSQL ve Redis verileri kalıcı olarak kaybolur.")
        }
    }

    // MARK: - Header Bar

    private var headerBar: some View {
        HStack(spacing: 14) {
            ProjectAvatar(name: project.config.name, size: 38, active: isRunning)

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text(project.config.name)
                        .font(.title3.weight(.semibold))
                    if let fw = project.framework {
                        FrameworkBadge(name: fw)
                    }
                    StatusPill(
                        text: isRunning ? "Çalışıyor" : "Uykuda",
                        color: isRunning ? .green : .secondary
                    )
                }
                Text(project.config.path.replacingOccurrences(of: NSHomeDirectory(), with: "~"))
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }

            Spacer()

            HStack(spacing: 8) {
                if project.config.php.enabled && isRunning {
                    let customDomain = project.config.domain?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                    let openUrlStr = customDomain.isEmpty
                        ? "http://127.0.0.1:\(project.config.php.port)"
                        : "http://\(customDomain)"
                    let openLabel = customDomain.isEmpty ? "Aç :\(project.config.php.port)" : customDomain
                    Button {
                        if let url = URL(string: openUrlStr) {
                            NSWorkspace.shared.open(url)
                        }
                    } label: {
                        Label(openLabel, systemImage: "arrow.up.forward.app")
                    }
                    .controlSize(.regular)
                }

                if isRunning {
                    Button {
                        Task { await appState.restartProject(project.id) }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .help("Yeniden başlat")
                    .disabled(appState.isBusy)
                }

                Button {
                    Task {
                        if isRunning {
                            await appState.stopProject(project.id)
                        } else {
                            await appState.startProject(project.id)
                        }
                    }
                } label: {
                    Label(isRunning ? "Durdur" : "Başlat", systemImage: isRunning ? "stop.fill" : "play.fill")
                        .frame(minWidth: 78)
                }
                .buttonStyle(.borderedProminent)
                .tint(isRunning ? .red : .accentColor)
                .disabled(appState.isBusy)
            }
        }
    }

    // MARK: - Metric Strip

    private var metricStrip: some View {
        let enabledCount = max(project.services.filter { $0.enabled }.count, 1)
        let sleepActive = appState.autoSleepEnabled && project.config.auto_sleep_minutes > 0
        let firstUptime = enabledServices.first(where: { $0.metrics.running })?.metrics.uptime

        return HStack(spacing: 12) {
            FlatMetricCard(
                title: "Canlı Bellek",
                value: formatMB(project.total_ram_mb),
                caption: isRunning ? "Native RSS tüketimi" : "Boşta 0 MB RAM",
                symbol: "memorychip",
                tint: .green
            )
            FlatMetricCard(
                title: "İzole SSD",
                value: formatMB(project.disk_mb),
                caption: "~/.litebox/projects/\(project.id)",
                symbol: "internaldrive",
                tint: .blue
            )
            FlatMetricCard(
                title: "Servisler",
                value: "\(project.running_services) / \(enabledCount)",
                caption: firstUptime.map { "Çalışma: \($0)" } ?? "Tümü durduruldu",
                symbol: "cpu",
                tint: .indigo
            )
            FlatMetricCard(
                title: "Otomatik Uyku",
                value: sleepActive ? "\(project.config.auto_sleep_minutes) dk" : "Kapalı",
                caption: sleepActive ? "Boşta otomatik durdur" : "Ayarlar'dan açılabilir",
                symbol: sleepActive ? "moon.zzz.fill" : "moon.zzz",
                tint: sleepActive ? .purple : .secondary
            )
        }
    }

    private var portConflictCallout: some View {
        let conflictOwners = enabledServices
            .filter { $0.port_conflict }
            .map { s in
                if let owner = s.port_conflict_owner, !owner.isEmpty {
                    return ":\(s.port) → \(owner)"
                }
                return ":\(s.port)"
            }
            .joined(separator: ", ")

        return HStack(spacing: 12) {
            IconTile(symbol: "exclamationmark.octagon.fill", tint: .red, size: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text("Port çakışması algılandı")
                    .font(.callout.weight(.semibold))
                Text(conflictOwners.isEmpty
                     ? "Bir veya daha fazla servisin portu başka bir süreç tarafından kullanılıyor."
                     : "Başka bir süreç tarafından kullanılıyor: \(conflictOwners)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Button("Portları Otomatik Düzelt") {
                Task { await appState.fixPorts(project.id) }
            }
            .buttonStyle(.borderedProminent)
            .tint(.red)
            .controlSize(.small)
            .disabled(appState.isBusy)
        }
        .padding(12)
        .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(Color.red.opacity(0.25), lineWidth: 0.75)
        )
    }

    private var vmCallout: some View {
        let vm = appState.globalStatus.host_vm
        return HStack(spacing: 12) {
            IconTile(symbol: "exclamationmark.triangle.fill", tint: .orange, size: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text("\(vm.runtime_name) arka planda hâlâ açık")
                    .font(.callout.weight(.medium))
                Text("\(formatMB(vm.rss_mb)) bellek tüketiyor. Projelerinizi LiteBox'a taşıdıysanız kapatıp RAM'i geri kazanabilirsiniz.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
        }
        .padding(12)
        .background(Color.orange.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(Color.orange.opacity(0.25), lineWidth: 0.75)
        )
    }

    // MARK: - Tab 1: Services & Live Chart

    @ViewBuilder
    private var frameworkQuickActions: some View {
        let fw = project.framework ?? ""
        let pathEsc = project.config.path.replacingOccurrences(of: "'", with: "'\\''")
        if fw == "Laravel" || fw == "CodeIgniter" || fw == "WordPress" || fw == "Symfony" {
            HStack(spacing: 8) {
                Label("\(fw) Hızlı Aksiyonlar", systemImage: "bolt.horizontal.fill")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                Spacer()
                if fw == "Laravel" {
                    Button("Migrate") {
                        appState.openTerminal(command: "cd '\(pathEsc)' && php artisan migrate")
                    }
                    .controlSize(.small)
                    Button("Cache Clear") {
                        appState.openTerminal(command: "cd '\(pathEsc)' && php artisan optimize:clear")
                    }
                    .controlSize(.small)
                    Button("Tinker") {
                        appState.openTerminal(command: "cd '\(pathEsc)' && php artisan tinker")
                    }
                    .controlSize(.small)
                } else if fw == "CodeIgniter" {
                    Button("Spark Migrate") {
                        appState.openTerminal(command: "cd '\(pathEsc)' && php spark migrate")
                    }
                    .controlSize(.small)
                    Button("Cache Clear") {
                        appState.openTerminal(command: "cd '\(pathEsc)' && php spark cache:clear")
                    }
                    .controlSize(.small)
                } else if fw == "WordPress" {
                    Button("WP Admin") {
                        let base = (project.config.domain?.isEmpty == false)
                            ? "http://\(project.config.domain!)"
                            : "http://127.0.0.1:\(project.config.php.port)"
                        if let url = URL(string: "\(base)/wp-admin") {
                            NSWorkspace.shared.open(url)
                        }
                    }
                    .controlSize(.small)
                    .disabled(!isRunning)
                } else if fw == "Symfony" {
                    Button("Cache Clear") {
                        appState.openTerminal(command: "cd '\(pathEsc)' && php bin/console cache:clear")
                    }
                    .controlSize(.small)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
            )
        }
    }

    private var servicesTab: some View {
        VStack(alignment: .leading, spacing: 16) {
            frameworkQuickActions

            VStack(spacing: 0) {
                ForEach(Array(enabledServices.enumerated()), id: \.element.id) { idx, svc in
                    ServiceRow(project: project, svc: svc)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                    if idx < enabledServices.count - 1 {
                        Divider().padding(.leading, 56)
                    }
                }
            }
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
            )

            if appState.ramHistory.count >= 2 {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text("Bellek Geçmişi")
                            .font(.headline)
                        Spacer()
                        Text("Tüm projeler · son 3 dk")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    ramChart
                }
                .padding(14)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
                )
            }
        }
    }

    private var ramChart: some View {
        let showVM = appState.ramHistory.contains { $0.vm > 0 }
        return Chart {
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
        .frame(height: 130)
    }

    // MARK: - Tab 2: Logs (with Search & Live Tail)

    private var logsTab: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Picker("Servis", selection: $appState.selectedLogService) {
                    Text("Tümü").tag("all")
                    ForEach(enabledServices) { svc in
                        Text(ServiceStyle.of(svc.name).title).tag(svc.name)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(maxWidth: 360)

                Spacer()

                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    TextField("Loglarda ara…", text: $logSearch)
                        .textFieldStyle(.plain)
                        .font(.callout)
                        .frame(width: 150)
                    if !logSearch.isEmpty {
                        Button {
                            logSearch = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 7))
                .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(.separator, lineWidth: 0.75))

                Toggle("Canlı", isOn: $appState.autoRefreshLogs)
                    .toggleStyle(.switch)
                    .controlSize(.small)
            }

            ScrollView {
                Text(filteredLogs)
                    .font(.system(size: 11.5, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12)
            }
            .frame(minHeight: 300, maxHeight: 420)
            .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(.separator.opacity(0.7), lineWidth: 0.75)
            )

            HStack {
                Button("Kopyala") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(filteredLogs, forType: .string)
                    appState.showToast("Loglar panoya kopyalandı")
                }
                Spacer()
                Button("Temizle") {
                    Task { await appState.clearLogs(for: project.id) }
                }
                Button("Yenile") {
                    Task { await appState.loadLogs(for: project.id) }
                }
            }
        }
        .padding(14)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
        )
    }

    // MARK: - Tab 3: .env & Database Backup/Restore

    private var envAndDbTab: some View {
        VStack(alignment: .leading, spacing: 16) {
            // Database Dump & Restore Card
            if hasDatabase {
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        IconTile(symbol: "externaldrive.badge.timemachine", tint: .blue, size: 28)
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Veritabanı Yedekleme ve İçe Aktarma")
                                .font(.headline)
                            Text("Çalışan \(activeDbEngine == "postgres" ? "PostgreSQL" : "MySQL") veritabanından tek tıkla .sql yedeği alın veya mevcut bir .sql dosyasını aktarın.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        if project.config.mysql.enabled && project.config.postgres.enabled {
                            Picker("", selection: $selectedDbEngine) {
                                Text("MySQL").tag("mysql")
                                Text("PostgreSQL").tag("postgres")
                            }
                            .pickerStyle(.segmented)
                            .labelsHidden()
                            .frame(width: 170)
                        }
                    }
                    HStack(spacing: 10) {
                        Button {
                            appState.dumpDatabase(project: project, compressed: false, engine: activeDbEngine)
                        } label: {
                            Label("SQL Yedeği (.sql)", systemImage: "square.and.arrow.up")
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(appState.isBusy || !isRunning)

                        Button {
                            appState.dumpDatabase(project: project, compressed: true, engine: activeDbEngine)
                        } label: {
                            Label("Sıkıştırılmış (.sql.gz)", systemImage: "archivebox")
                        }
                        .disabled(appState.isBusy || !isRunning)

                        Button {
                            appState.importDatabase(project: project, engine: activeDbEngine)
                        } label: {
                            Label("İçe Aktar (.sql / .gz)", systemImage: "square.and.arrow.down")
                        }
                        .disabled(appState.isBusy || !isRunning)

                        if !isRunning {
                            Text("Yedekleme için önce servisi başlatın.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .padding(14)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
                )
            }

            // .env Card
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text("Ortam Değişkenleri (.env)")
                        .font(.headline)
                    Spacer()
                    Button {
                        copyEnv()
                    } label: {
                        Label("Kopyala", systemImage: "doc.on.clipboard")
                    }
                    .controlSize(.small)
                }

                Text(project.env_snippet)
                    .font(.system(.callout, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12)
                    .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(.separator.opacity(0.7), lineWidth: 0.75)
                    )

                Text("Laravel, Symfony veya herhangi bir PHP projesinin .env dosyasına yapıştırın.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .padding(14)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
            )
        }
    }

    // MARK: - Toolbar

    @ToolbarContentBuilder
    private var toolbarContent: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Menu {
                Button("Proje Klasöründe Terminal", systemImage: "folder") {
                    appState.openTerminal(command: "cd '\(project.config.path)'")
                }
                if project.config.mysql.enabled {
                    Button("MySQL", systemImage: "cylinder.split.1x2") {
                        appState.openTerminal(command: "mysql -h 127.0.0.1 -P \(project.config.mysql.port) -u root \(project.config.mysql.database)")
                    }
                }
                if project.config.postgres.enabled {
                    Button("PostgreSQL (psql)", systemImage: "cylinder") {
                        appState.openTerminal(command: "psql -h 127.0.0.1 -p \(project.config.postgres.port) -U \(project.config.postgres.user) \(project.config.postgres.database)")
                    }
                }
                if project.config.redis.enabled {
                    Button("Redis (redis-cli)", systemImage: "bolt") {
                        appState.openTerminal(command: "redis-cli -h 127.0.0.1 -p \(project.config.redis.port)")
                    }
                }
            } label: {
                Label("Terminal", systemImage: "terminal")
            }
            .help("Terminal aç")

            Button {
                copyEnv()
            } label: {
                Label(".env Kopyala", systemImage: "doc.on.clipboard")
            }
            .help(".env değişkenlerini kopyala")

            Menu {
                Button("Düzenle…", systemImage: "slider.horizontal.3") {
                    appState.editingProject = project.config
                }
                if let dom = project.config.domain, !dom.isEmpty {
                    Button("/etc/hosts Senkronize Et (\(dom))", systemImage: "network") {
                        Task { await appState.syncHosts() }
                    }
                }
                if project.config.mailpit.enabled {
                    Button("Mailpit'i Aç", systemImage: "envelope") {
                        if let url = URL(string: "http://127.0.0.1:\(project.config.mailpit.ui_port)") {
                            NSWorkspace.shared.open(url)
                        }
                    }
                }
                if project.config.phpmyadmin.enabled {
                    Button("phpMyAdmin'i Aç", systemImage: "tablecells") {
                        if let url = URL(string: "http://127.0.0.1:\(project.config.phpmyadmin.port)") {
                            NSWorkspace.shared.open(url)
                        }
                    }
                }
                Divider()
                Button("Finder'da Göster", systemImage: "folder") {
                    NSWorkspace.shared.open(URL(fileURLWithPath: project.config.path))
                }
                Button("Veri Klasörünü Göster", systemImage: "internaldrive") {
                    NSWorkspace.shared.open(URL(fileURLWithPath: project.data_dir))
                }
                Divider()
                Button("Projeyi Kaldır…", systemImage: "trash", role: .destructive) {
                    confirmDelete = true
                }
            } label: {
                Label("Diğer", systemImage: "ellipsis.circle")
            }
        }
    }

    private func copyEnv() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(project.env_snippet, forType: .string)
        appState.showToast(".env panoya kopyalandı")
    }
}

// MARK: - Service Row

struct ServiceRow: View {
    @EnvironmentObject var appState: AppState
    let project: ProjectStatus
    let svc: ServiceStatus

    var body: some View {
        let style = ServiceStyle.of(svc.name)
        let running = svc.metrics.running

        HStack(spacing: 12) {
            IconTile(symbol: style.symbol, tint: style.tint, size: 30)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(style.title)
                        .font(.body.weight(.medium))
                    if svc.port > 0 {
                        Text(":\(svc.port)")
                            .font(.callout.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    if !svc.memory_limit.isEmpty {
                        Text("· \(svc.memory_limit)")
                            .font(.caption2)
                            .foregroundStyle(.tertiary)
                    }
                }
                Text(svc.endpoint)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
            }

            Spacer(minLength: 12)

            if running {
                VStack(alignment: .trailing, spacing: 1) {
                    Text(formatMB(svc.metrics.rss_mb))
                        .font(.callout.monospacedDigit().weight(.medium))
                    Text(String(format: "%%%.1f CPU · %@", svc.metrics.cpu_percent, svc.metrics.uptime))
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
            }

            if svc.port_conflict {
                StatusPill(
                    text: svc.port_conflict_owner.map { "Dolu (\($0))" } ?? "Port dolu",
                    color: .red
                )
            } else if running {
                StatusPill(text: "Çalışıyor", color: .green)
            } else {
                StatusPill(text: "Durdu", color: .secondary)
            }

            let isWeb = svc.name == "php" || svc.name == "mailpit" || svc.name == "phpmyadmin"
            Button {
                if isWeb, let url = URL(string: svc.endpoint) {
                    NSWorkspace.shared.open(url)
                } else {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(svc.endpoint, forType: .string)
                    appState.showToast("\(style.title) adresi kopyalandı")
                }
            } label: {
                Image(systemName: isWeb ? "arrow.up.forward.app" : "doc.on.doc")
            }
            .buttonStyle(.borderless)
            .help(isWeb ? "Tarayıcıda aç" : "Bağlantı adresini kopyala")
            .disabled(isWeb && !running)

            Toggle("", isOn: Binding(
                get: { running },
                set: { _ in
                    Task {
                        await appState.toggleService(
                            projectId: project.id,
                            service: svc.name,
                            currentlyRunning: running
                        )
                    }
                }
            ))
            .toggleStyle(.switch)
            .labelsHidden()
            .controlSize(.small)
            .disabled(appState.isBusy)
        }
    }
}
