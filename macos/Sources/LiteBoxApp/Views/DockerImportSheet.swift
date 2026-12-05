import SwiftUI

struct DockerImportSheet: View {
    @EnvironmentObject var appState: AppState
    @Environment(\.dismiss) var dismiss

    @State private var report: DockerScanReport?
    @State private var isScanning = true
    @State private var scanError: String?
    @State private var includeStopped = false

    @State private var selectedIds: Set<String> = []
    @State private var migrateDb = true
    @State private var updateEnv = true
    @State private var stopVm = true
    @State private var startAfter = true
    @State private var isMigrating = false
    @State private var migrationResult: DockerMigrationResult?
    @State private var currentStep = 0
    @State private var currentStepTitle = "Hazırlanıyor…"
    @State private var liveLogs: [String] = []
    @State private var elapsedSeconds = 0
    @State private var timerTask: Task<Void, Never>?

    private let migrationSteps = [
        (1, "Projeler & Veritabanı Yedekleri"),
        (2, "Sanal Makine Kapatma & Port Doğrulama"),
        (3, "Homebrew Çalışma Ortamları"),
        (4, "LiteBox Başlatma & SQL İçe Aktarma")
    ]

    var body: some View {
        VStack(spacing: 0) {
            // Header
            HStack(spacing: 12) {
                IconTile(symbol: "arrow.triangle.2.circlepath.circle.fill", tint: .blue, size: 34)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Docker / OrbStack'tan Canlı Aktar")
                        .font(.headline)
                    Text("Çalışan konteynerleri LiteBox'a taşıyıp sanal makineyi kapatın.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Button {
                    Task { await runScan() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .disabled(isScanning || appState.isBusy)
                .help("Yeniden tara")
            }
            .padding(16)

            Divider()

            if let res = migrationResult {
                resultView(res)
            } else if isMigrating {
                migratingView
            } else if isScanning {
                VStack(spacing: 12) {
                    ProgressView()
                    Text("Docker / OrbStack konteynerleri taranıyor…")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let err = scanError {
                VStack(spacing: 10) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.largeTitle)
                        .foregroundStyle(.orange)
                    Text("Tarama başarısız")
                        .font(.headline)
                    Text(err)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                .padding(24)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let report {
                scanContent(report)
            }

            Divider()

            // Footer
            HStack {
                if migrationResult == nil {
                    Toggle("Durdurulmuş konteynerleri de göster", isOn: $includeStopped)
                        .toggleStyle(.checkbox)
                        .font(.caption)
                        .onChange(of: includeStopped) { _, _ in
                            Task { await runScan() }
                        }
                }
                Spacer()
                Button(migrationResult == nil ? "Vazgeç" : "Kapat") {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)

                if migrationResult == nil && !isMigrating {
                    Button {
                        Task {
                            currentStep = 1
                            currentStepTitle = "Aktarım başlatılıyor…"
                            liveLogs = []
                            elapsedSeconds = 0
                            isMigrating = true
                            timerTask?.cancel()
                            timerTask = Task {
                                while !Task.isCancelled {
                                    try? await Task.sleep(nanoseconds: 1_000_000_000)
                                    if !Task.isCancelled { elapsedSeconds += 1 }
                                }
                            }
                            let res = await appState.migrateFromDocker(
                                ids: Array(selectedIds),
                                includeStopped: includeStopped,
                                migrateDb: migrateDb,
                                stopVm: stopVm,
                                startAfter: startAfter,
                                updateEnv: updateEnv
                            ) { line in
                                handleProgressLine(line)
                            }
                            timerTask?.cancel()
                            isMigrating = false
                            if let res {
                                migrationResult = res
                            }
                        }
                    } label: {
                        Label(
                            stopVm ? "Aktar ve VM'i Kapat" : "Seçilenleri Aktar",
                            systemImage: "arrow.right.circle.fill"
                        )
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(selectedIds.isEmpty || appState.isBusy)
                    .keyboardShortcut(.defaultAction)
                } else if migrationResult != nil {
                    Button("Aktarılan Projelere Git") {
                        dismiss()
                    }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                }
            }
            .padding(14)
        }
        .frame(width: 600, height: 560)
        .task {
            await runScan()
        }
        .onDisappear {
            timerTask?.cancel()
        }
    }

    private var migratingView: some View {
        let mins = elapsedSeconds / 60
        let secs = elapsedSeconds % 60
        let timeStr = String(format: "%02d:%02d", mins, secs)
        let progress = min(1.0, max(0.08, Double(max(currentStep - 1, 0)) / 4.0 + 0.12))

        return VStack(alignment: .leading, spacing: 16) {
            // Top active status bar + elapsed clock
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    ProgressView()
                        .controlSize(.small)
                    Text(currentStepTitle)
                        .font(.headline)
                        .lineLimit(1)
                    Spacer()
                    Text(timeStr)
                        .font(.callout.monospacedDigit())
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 2)
                        .background(Color(nsColor: .controlBackgroundColor), in: Capsule())
                        .overlay(Capsule().strokeBorder(.separator, lineWidth: 0.5))
                }
                ProgressView(value: progress)
                    .progressViewStyle(.linear)
                    .tint(.accentColor)
            }

            // 4-Step Live Checklist
            VStack(spacing: 0) {
                ForEach(Array(migrationSteps.enumerated()), id: \.element.0) { idx, item in
                    let stepNum = item.0
                    let done = currentStep > stepNum
                    let active = currentStep == stepNum
                    HStack(spacing: 10) {
                        if done {
                            Image(systemName: "checkmark.circle.fill")
                                .foregroundStyle(.green)
                                .frame(width: 18)
                        } else if active {
                            ProgressView()
                                .controlSize(.small)
                                .frame(width: 18)
                        } else {
                            Image(systemName: "circle")
                                .foregroundStyle(.tertiary)
                                .frame(width: 18)
                        }
                        Text("\(stepNum). \(item.1)")
                            .font(.callout.weight(active ? .semibold : .regular))
                            .foregroundStyle(done || active ? .primary : .secondary)
                        Spacer()
                        if done {
                            Text("Tamam")
                                .font(.caption2.weight(.medium))
                                .foregroundStyle(.green)
                        } else if active {
                            Text("İşleniyor…")
                                .font(.caption2.weight(.medium))
                                .foregroundStyle(Color.accentColor)
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    if idx < migrationSteps.count - 1 {
                        Divider().padding(.leading, 40)
                    }
                }
            }
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
            )

            // Live Event Feed
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("CANLI İŞLEM GÜNLÜĞÜ")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .tracking(0.5)
                    Spacer()
                    Text("\(liveLogs.count) olay")
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(.tertiary)
                }

                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 4) {
                            if liveLogs.isEmpty {
                                Text("Aktarım motoru başlatılıyor…")
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(.secondary)
                            } else {
                                ForEach(Array(liveLogs.enumerated()), id: \.offset) { idx, entry in
                                    Text(entry)
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .foregroundStyle(
                                            entry.hasPrefix("✓") ? Color.green :
                                            entry.hasPrefix("⚠") ? Color.orange : Color.primary
                                        )
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .id(idx)
                                }
                            }
                        }
                        .padding(10)
                    }
                    .onChange(of: liveLogs.count) { _, newCount in
                        if newCount > 0 {
                            withAnimation { proxy.scrollTo(newCount - 1, anchor: .bottom) }
                        }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(.separator.opacity(0.7), lineWidth: 0.75)
                )
            }
        }
        .padding(18)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func handleProgressLine(_ line: String) {
        guard line.hasPrefix("PROGRESS|") else { return }
        let parts = line.split(separator: "|", maxSplits: 4, omittingEmptySubsequences: false)
        guard parts.count >= 3 else { return }
        if parts[1] == "step", parts.count >= 5, let stepNum = Int(parts[2]) {
            currentStep = stepNum
            currentStepTitle = String(parts[4])
        } else if parts[1] == "detail" {
            let msg = parts[2...].joined(separator: "|")
            liveLogs.append(msg)
        }
    }

    @ViewBuilder
    private func scanContent(_ report: DockerScanReport) -> some View {
        Form {
            if !report.docker_available {
                Section {
                    HStack(spacing: 12) {
                        IconTile(symbol: "shippingbox", tint: .gray, size: 30)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Çalışan Docker / OrbStack bulunamadı")
                                .font(.body.weight(.medium))
                            Text("Docker Desktop veya OrbStack kapalıysa, doğrudan docker-compose.yml dosyasından içe aktarabilirsiniz.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                }
            } else {
                if !report.runtime_name.isEmpty {
                    Section {
                        HStack(spacing: 12) {
                            IconTile(symbol: "flame.fill", tint: .orange, size: 30)
                            VStack(alignment: .leading, spacing: 2) {
                                Text("\(report.runtime_name) aktif (\(formatMB(report.runtime_ram_mb)) RAM)")
                                    .font(.body.weight(.medium))
                                Text("Aktarım sonunda \(report.runtime_name) kapatılarak bu bellek serbest bırakılabilir.")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }

                Section("Aktarılabilir Projeler (\(report.candidates.count))") {
                    if report.candidates.isEmpty {
                        Text("Uyumlu PHP, MySQL, PostgreSQL, Redis veya Mailpit konteyneri bulunamadı.")
                            .foregroundStyle(.secondary)
                            .font(.callout)
                    } else {
                        ForEach(report.candidates) { cand in
                            HStack(alignment: .top, spacing: 10) {
                                Toggle("", isOn: Binding(
                                    get: { selectedIds.contains(cand.id) },
                                    set: { on in
                                        if on { selectedIds.insert(cand.id) }
                                        else { selectedIds.remove(cand.id) }
                                    }
                                ))
                                .toggleStyle(.checkbox)
                                .labelsHidden()
                                .padding(.top, 2)

                                VStack(alignment: .leading, spacing: 4) {
                                    HStack(spacing: 6) {
                                        Text(cand.name)
                                            .font(.body.weight(.semibold))
                                        if cand.has_live_db {
                                            StatusPill(text: "Canlı DB", color: .blue)
                                        }
                                    }
                                    HStack(spacing: 6) {
                                        ForEach(cand.containers) { c in
                                            let st = ServiceStyle.of(c.service_kind)
                                            Text("\(st.title)\(c.host_port.map { ":\($0)" } ?? "")")
                                                .font(.caption2.monospaced().weight(.medium))
                                                .padding(.horizontal, 6)
                                                .padding(.vertical, 2)
                                                .background(st.tint.opacity(0.14), in: Capsule())
                                                .foregroundStyle(st.tint)
                                        }
                                    }
                                    Text(cand.config.path.replacingOccurrences(of: NSHomeDirectory(), with: "~"))
                                        .font(.caption2.monospaced())
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                        .truncationMode(.middle)
                                    ForEach(cand.notes, id: \.self) { note in
                                        Text(note)
                                            .font(.caption2)
                                            .foregroundStyle(.orange)
                                    }
                                }
                            }
                            .padding(.vertical, 3)
                        }
                    }
                }

                Section("Aktarım Seçenekleri") {
                    Toggle("Canlı veritabanı verilerini aktar (mysqldump / mariadb-dump / pg_dump)", isOn: $migrateDb)
                    Toggle("Proje .env dosyasını otomatik güncelle (127.0.0.1 + portlar, yedek ~/.litebox altında)", isOn: $updateEnv)
                    Toggle("Aktarım bitince OrbStack / Docker Desktop'ı kapat ve portların boşalmasını bekle", isOn: $stopVm)
                    Toggle("Aktarılan projeleri LiteBox'ta hemen başlat", isOn: $startAfter)
                }

                if !report.skipped.isEmpty {
                    Section("Atlanan Araç Konteynerleri (\(report.skipped.count))") {
                        ForEach(report.skipped) { sk in
                            HStack {
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(sk.name).font(.callout.weight(.medium))
                                    Text(sk.image).font(.caption2.monospaced()).foregroundStyle(.secondary)
                                }
                                Spacer()
                                Text(sk.reason).font(.caption2).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
        }
        .formStyle(.grouped)
    }

    private func resultView(_ res: DockerMigrationResult) -> some View {
        Form {
            Section {
                HStack(spacing: 12) {
                    IconTile(symbol: "checkmark.circle.fill", tint: .green, size: 36)
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Aktarım Tamamlandı")
                            .font(.headline)
                        Text("\(res.migrated_ids.count) proje LiteBox'a aktarıldı, \(res.started_ids.count) proje başlatıldı.")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    }
                }
                .padding(.vertical, 4)

                if res.stopped_vm {
                    Label("Docker / OrbStack kapatıldı ve bellek serbest bırakıldı.", systemImage: "bolt.shield.fill")
                        .foregroundStyle(.green)
                }
                if !res.db_imported.isEmpty {
                    Label("Veritabanı aktarıldı: \(res.db_imported.joined(separator: ", "))", systemImage: "cylinder.fill")
                        .foregroundStyle(.blue)
                }
                if let envList = res.env_updated, !envList.isEmpty {
                    Label(".env güncellendi (127.0.0.1 + portlar, yedek ~/.litebox altında): \(envList.joined(separator: ", "))", systemImage: "doc.text.fill")
                        .foregroundStyle(.indigo)
                }
            }

            if !res.warnings.isEmpty {
                Section("Notlar / Uyarılar") {
                    ForEach(res.warnings, id: \.self) { w in
                        Text(w)
                            .font(.caption)
                            .foregroundStyle(.orange)
                    }
                }
            }
        }
        .formStyle(.grouped)
    }

    private func runScan() async {
        isScanning = true
        scanError = nil
        defer { isScanning = false }
        do {
            let r = try await appState.scanDocker(includeStopped: includeStopped)
            report = r
            selectedIds = Set(r.candidates.map(\.id))
        } catch {
            scanError = error.localizedDescription
        }
    }
}
