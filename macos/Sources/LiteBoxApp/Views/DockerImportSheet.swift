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
                VStack(spacing: 14) {
                    ProgressView()
                        .controlSize(.large)
                    Text("Projeler aktarılıyor…")
                        .font(.headline)
                    Text("Veritabanları yedekleniyor, Docker / OrbStack kapatılıyor ve servisler LiteBox'ta başlatılıyor. Lütfen bekleyin.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 420)
                }
                .padding(24)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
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
                            isMigrating = true
                            let res = await appState.migrateFromDocker(
                                ids: Array(selectedIds),
                                includeStopped: includeStopped,
                                migrateDb: migrateDb,
                                stopVm: stopVm,
                                startAfter: startAfter,
                                updateEnv: updateEnv
                            )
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
