import SwiftUI
import AppKit
import Charts

struct ProjectDetailView: View {
    @EnvironmentObject var appState: AppState
    let project: ProjectStatus
    @State private var confirmDelete = false

    private var isRunning: Bool { project.running_services > 0 }
    private var enabledServices: [ServiceStatus] {
        project.services.filter { $0.enabled || $0.metrics.running }
    }

    var body: some View {
        Form {
            Section {
                overview
                if appState.globalStatus.host_vm.running {
                    vmCallout
                }
            }

            Section("Servisler") {
                ForEach(enabledServices) { svc in
                    ServiceRow(project: project, svc: svc)
                }
            }

            if appState.ramHistory.count >= 2 {
                Section {
                    ramChart
                } header: {
                    Text("Bellek Geçmişi")
                } footer: {
                    Text("Tüm LiteBox projelerinin toplam bellek kullanımı, son 3 dakika.")
                }
            }

            Section {
                Text(project.env_snippet)
                    .font(.system(.callout, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 2)
            } header: {
                HStack {
                    Text("Ortam Değişkenleri")
                    Spacer()
                    Button("Kopyala") { copyEnv() }
                        .buttonStyle(.link)
                        .font(.callout)
                }
            } footer: {
                Text("Laravel, Symfony veya herhangi bir PHP projesinin .env dosyasına yapıştırın.")
            }

            Section("Günlükler") {
                Picker("Servis", selection: $appState.selectedLogService) {
                    Text("Tümü").tag("all")
                    ForEach(enabledServices) { svc in
                        Text(ServiceStyle.of(svc.name).title).tag(svc.name)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()

                ScrollView {
                    Text(appState.logsText)
                        .font(.system(size: 11, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                }
                .frame(height: 200)
                .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(.separator, lineWidth: 0.5)
                )

                HStack {
                    Spacer()
                    Button("Temizle") {
                        Task { await appState.clearLogs(for: project.id) }
                    }
                    Button("Yenile") {
                        Task { await appState.loadLogs(for: project.id) }
                    }
                }
            }
        }
        .formStyle(.grouped)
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

    // MARK: Overview

    private var overview: some View {
        HStack(spacing: 0) {
            statGauge(
                value: project.total_ram_mb, max: 512,
                valueText: "\(Int(project.total_ram_mb.rounded()))",
                title: "Bellek", caption: "MB RAM",
                tint: .green
            )
            Divider().frame(height: 70)
            statGauge(
                value: project.disk_mb, max: 2048,
                valueText: "\(Int(project.disk_mb.rounded()))",
                title: "Depolama", caption: "MB SSD",
                tint: .blue
            )
            Divider().frame(height: 70)
            let enabledCount = max(project.services.filter { $0.enabled }.count, 1)
            statGauge(
                value: Double(project.running_services), max: Double(enabledCount),
                valueText: "\(project.running_services)/\(enabledCount)",
                title: "Servisler", caption: isRunning ? "Çalışıyor" : "Uykuda",
                tint: .orange
            )
            Divider().frame(height: 70)
            VStack(spacing: 6) {
                let sleepActive = appState.autoSleepEnabled && project.config.auto_sleep_minutes > 0
                Image(systemName: sleepActive ? "moon.zzz.fill" : "moon.zzz")
                    .font(.system(size: 26))
                    .foregroundStyle(sleepActive ? Color.indigo : Color.secondary)
                    .frame(height: 64)
                Text("Otomatik Uyku")
                    .font(.callout.weight(.medium))
                Text(sleepActive ? "\(project.config.auto_sleep_minutes) dk sonra" : "Kapalı")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity)
        }
        .padding(.vertical, 8)
    }

    private func statGauge(value: Double, max maxValue: Double, valueText: String, title: String, caption: String, tint: Color) -> some View {
        VStack(spacing: 6) {
            Gauge(value: min(value, maxValue), in: 0...maxValue) {
                Text(title)
            } currentValueLabel: {
                Text(valueText)
                    .font(.system(.callout, design: .rounded).weight(.semibold))
                    .monospacedDigit()
            }
            .gaugeStyle(.accessoryCircularCapacity)
            .tint(tint.gradient)
            .scaleEffect(1.1)
            .frame(height: 64)

            Text(title)
                .font(.callout.weight(.medium))
            Text(caption)
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity)
    }

    private var vmCallout: some View {
        let vm = appState.globalStatus.host_vm
        return HStack(spacing: 12) {
            IconTile(symbol: "exclamationmark.triangle.fill", tint: .orange, size: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text("\(vm.runtime_name) hâlâ çalışıyor")
                    .font(.callout.weight(.medium))
                Text("Arka planda \(formatMB(vm.rss_mb)) bellek kullanıyor. Projelerinizi LiteBox'a taşıdıysanız kapatabilirsiniz.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
        }
        .padding(.vertical, 2)
    }

    // MARK: Chart

    private var ramChart: some View {
        let showVM = appState.ramHistory.contains { $0.vm > 0 }
        return Chart {
            ForEach(appState.ramHistory) { s in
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
        .frame(height: 140)
        .padding(.vertical, 4)
    }

    // MARK: Toolbar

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

            if project.config.php.enabled {
                Button {
                    if let url = URL(string: "http://127.0.0.1:\(project.config.php.port)") {
                        NSWorkspace.shared.open(url)
                    }
                } label: {
                    Label("Tarayıcıda Aç", systemImage: "safari")
                }
                .help("Tarayıcıda aç")
                .disabled(!isRunning)
            }

            Button {
                copyEnv()
            } label: {
                Label(".env Kopyala", systemImage: "doc.on.clipboard")
            }
            .help(".env değişkenlerini kopyala")

            if isRunning {
                Button {
                    Task { await appState.restartProject(project.id) }
                } label: {
                    Label("Yeniden Başlat", systemImage: "arrow.clockwise")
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
            }
            .help(isRunning ? "Tüm servisleri durdur" : "Tüm servisleri başlat")
            .disabled(appState.isBusy)

            Menu {
                Button("Düzenle…", systemImage: "slider.horizontal.3") {
                    appState.editingProject = project.config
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
                    Text(":\(svc.port)")
                        .font(.callout.monospacedDigit())
                        .foregroundStyle(.secondary)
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
                    Text(String(format: "%%%.1f CPU", svc.metrics.cpu_percent))
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
            }

            if svc.port_conflict {
                StatusPill(text: "Port dolu", color: .red)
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
        .padding(.vertical, 3)
    }
}
