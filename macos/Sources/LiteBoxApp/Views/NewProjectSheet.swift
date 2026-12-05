import SwiftUI
import AppKit

struct NewProjectSheet: View {
    @EnvironmentObject var appState: AppState
    @Environment(\.dismiss) var dismiss

    let existing: ProjectConfig?

    @State private var name = ""
    @State private var path = ""
    @State private var domain = ""
    @State private var autoSleepMinutes = 0

    @State private var phpEnabled = true
    @State private var phpVersion = "auto"
    @State private var phpPort = "8000"
    @State private var phpMemory = "128M"
    @State private var docroot = ""
    @State private var phpXdebug = false
    @State private var phpCustomIni = ""

    @State private var workers: [WorkerConfig] = []
    @State private var newWorkerName = ""
    @State private var newWorkerCmd = ""

    @State private var mysqlEnabled = true
    @State private var mysqlPort = "3306"
    @State private var mysqlBufferPool = "64M"
    @State private var mysqlDb = "app"

    @State private var postgresEnabled = false
    @State private var postgresPort = "5432"
    @State private var postgresSharedBuffers = "32MB"
    @State private var postgresDb = "app"
    @State private var postgresUser = "postgres"

    @State private var redisEnabled = false
    @State private var redisPort = "6379"
    @State private var redisMaxmemory = "32mb"

    @State private var mailpitEnabled = false
    @State private var mailpitSmtpPort = "1025"
    @State private var mailpitUiPort = "8025"

    @State private var phpmyadminEnabled = false
    @State private var phpmyadminPort = "8080"

    @State private var minioEnabled = false
    @State private var minioPort = "9000"
    @State private var minioConsolePort = "9001"

    @State private var meilisearchEnabled = false
    @State private var meilisearchPort = "7700"

    private var availablePhpVersions: [String] {
        var opts = ["auto"]
        if let report = appState.runtimeReport {
            for v in report.php_versions where v.installed {
                let short = v.name.replacingOccurrences(of: "php ", with: "")
                if !opts.contains(short) {
                    opts.append(short)
                }
            }
        }
        return opts
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                IconTile(symbol: existing == nil ? "plus" : "slider.horizontal.3", tint: .green, size: 32)
                VStack(alignment: .leading, spacing: 1) {
                    Text(existing == nil ? "Yeni Proje" : "Projeyi Düzenle")
                        .font(.headline)
                    Text(existing == nil ? "Servisleri seçin; LiteBox gerisini halleder." : (existing?.name ?? ""))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if existing == nil {
                    Button {
                        dismiss()
                        appState.importDockerCompose()
                    } label: {
                        Label("docker-compose İçe Aktar…", systemImage: "square.and.arrow.down")
                    }
                }
            }
            .padding(16)

            Divider()

            Form {
                Section("Proje Bilgileri") {
                    TextField("Proje Adı (örn: eticaret)", text: $name)
                    HStack {
                        TextField("Proje Klasörü", text: $path)
                        Button("Seç...") { pickFolder() }
                    }
                    TextField("Özel Yerel Alan Adı (opsiyonel, örn: shop.test)", text: $domain)
                    Picker("Otomatik Uyku (Opsiyonel)", selection: $autoSleepMinutes) {
                        Text("Kapalı (Varsayılan)").tag(0)
                        Text("15 dakika sonra").tag(15)
                        Text("30 dakika sonra").tag(30)
                        Text("60 dakika sonra").tag(60)
                    }
                }

                Section("PHP") {
                    Toggle("PHP Sunucusu Aktif", isOn: $phpEnabled)
                    if phpEnabled {
                        Picker("PHP Sürümü", selection: $phpVersion) {
                            ForEach(availablePhpVersions, id: \.self) { v in
                                Text(v == "auto" ? "Otomatik (Sistem)" : "PHP \(v)").tag(v)
                            }
                        }
                        TextField("Port", text: $phpPort)
                        Picker("RAM Limiti", selection: $phpMemory) {
                            Text("64M").tag("64M")
                            Text("128M (Önerilen)").tag("128M")
                            Text("256M").tag("256M")
                            Text("512M").tag("512M")
                        }
                        TextField("Document Root (opsiyonel, örn: public)", text: $docroot)
                        Toggle("Xdebug Aktif (xdebug.mode=debug)", isOn: $phpXdebug)
                        TextField("Özel php.ini ayarları (opsiyonel, örn: max_execution_time=120)", text: $phpCustomIni, axis: .vertical)
                            .lineLimit(2...4)
                    }
                }

                Section("MySQL (İzole SSD Datadir)") {
                    Toggle("MySQL Aktif", isOn: $mysqlEnabled)
                    if mysqlEnabled {
                        TextField("Port", text: $mysqlPort)
                        Picker("Buffer Pool (RAM)", selection: $mysqlBufferPool) {
                            Text("32M (Ultra Hafif)").tag("32M")
                            Text("64M (Önerilen)").tag("64M")
                            Text("128M").tag("128M")
                        }
                        TextField("Otomatik Oluşturulacak DB Adı", text: $mysqlDb)
                    }
                }

                Section("PostgreSQL (İzole SSD Datadir)") {
                    Toggle("PostgreSQL Aktif", isOn: $postgresEnabled)
                    if postgresEnabled {
                        TextField("Port", text: $postgresPort)
                        Picker("Shared Buffers (RAM)", selection: $postgresSharedBuffers) {
                            Text("16MB (Ultra Hafif)").tag("16MB")
                            Text("32MB (Önerilen)").tag("32MB")
                            Text("64MB").tag("64MB")
                        }
                        TextField("Veritabanı Adı", text: $postgresDb)
                        TextField("Kullanıcı Adı", text: $postgresUser)
                    }
                }

                Section("Redis (İzole SSD Persistence)") {
                    Toggle("Redis Aktif", isOn: $redisEnabled)
                    if redisEnabled {
                        TextField("Port", text: $redisPort)
                        Picker("Max Memory", selection: $redisMaxmemory) {
                            Text("16mb").tag("16mb")
                            Text("32mb (Önerilen)").tag("32mb")
                            Text("64mb").tag("64mb")
                            Text("128mb").tag("128mb")
                        }
                    }
                }

                Section("Mailpit (Yerel E-posta Test Sunucusu)") {
                    Toggle("Mailpit Aktif", isOn: $mailpitEnabled)
                    if mailpitEnabled {
                        TextField("SMTP Port", text: $mailpitSmtpPort)
                        TextField("Web UI Port", text: $mailpitUiPort)
                    }
                }

                Section("phpMyAdmin (Web Veritabanı Yönetimi)") {
                    Toggle("phpMyAdmin Aktif", isOn: $phpmyadminEnabled)
                    if phpmyadminEnabled {
                        TextField("Web UI Port", text: $phpmyadminPort)
                    }
                }

                Section(L10n.t("MinIO (S3 Uyumlu Yerel Depolama)", en: "MinIO (S3-Compatible Local Storage)")) {
                    Toggle(L10n.t("MinIO Aktif", en: "Enable MinIO"), isOn: $minioEnabled)
                    if minioEnabled {
                        TextField("S3 API Port", text: $minioPort)
                        TextField("Console UI Port", text: $minioConsolePort)
                    }
                }

                Section(L10n.t("Meilisearch (Hızlı Tam Metin Arama)", en: "Meilisearch (Full-Text Search Engine)")) {
                    Toggle(L10n.t("Meilisearch Aktif", en: "Enable Meilisearch"), isOn: $meilisearchEnabled)
                    if meilisearchEnabled {
                        TextField("HTTP Port", text: $meilisearchPort)
                    }
                }

                Section {
                    ForEach(Array(workers.enumerated()), id: \.offset) { idx, w in
                        HStack {
                            Toggle("", isOn: Binding(
                                get: { workers[idx].enabled },
                                set: { workers[idx].enabled = $0 }
                            ))
                            .labelsHidden()
                            VStack(alignment: .leading, spacing: 1) {
                                Text(w.name).font(.callout.weight(.medium))
                                Text(w.command).font(.caption.monospaced()).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Button(role: .destructive) {
                                workers.remove(at: idx)
                            } label: {
                                Image(systemName: "trash")
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                    HStack(spacing: 6) {
                        TextField("Ad (örn: vite)", text: $newWorkerName)
                            .frame(width: 110)
                        TextField("Komut (örn: npm run dev)", text: $newWorkerCmd)
                        Button("Ekle") {
                            let wn = newWorkerName.trimmingCharacters(in: .whitespacesAndNewlines)
                            let wc = newWorkerCmd.trimmingCharacters(in: .whitespacesAndNewlines)
                            if !wn.isEmpty && !wc.isEmpty {
                                workers.append(WorkerConfig(name: wn, command: wc, enabled: true))
                                newWorkerName = ""
                                newWorkerCmd = ""
                            }
                        }
                        .disabled(newWorkerName.trimmingCharacters(in: .whitespaces).isEmpty || newWorkerCmd.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                } header: {
                    Text("Arka Plan Komutları (Workers)")
                } footer: {
                    HStack(spacing: 8) {
                        Text("Hızlı ekle:")
                        Button("+ Vite") {
                            workers.append(WorkerConfig(name: "vite", command: "npm run dev", enabled: true))
                        }
                        .buttonStyle(.link)
                        Button("+ Laravel Queue") {
                            workers.append(WorkerConfig(name: "queue", command: "php artisan queue:work --tries=3", enabled: true))
                        }
                        .buttonStyle(.link)
                    }
                }
            }
            .formStyle(.grouped)

            Divider()

            HStack {
                Spacer()
                Button("İptal") { dismiss() }
                    .keyboardShortcut(.cancelAction)

                Button(existing == nil ? "Projeyi Oluştur" : "Değişiklikleri Kaydet") {
                    let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
                    let cleanPath = path.trimmingCharacters(in: .whitespacesAndNewlines)
                    Task {
                        await appState.saveProject(
                            id: existing?.id ?? "",
                            name: cleanName,
                            path: cleanPath,
                            domain: domain,
                            autoSleepMinutes: autoSleepMinutes,
                            phpEnabled: phpEnabled,
                            phpVersion: phpVersion,
                            phpPort: Int(phpPort) ?? 8000,
                            phpMemory: phpMemory,
                            docroot: docroot,
                            phpXdebug: phpXdebug,
                            phpCustomIni: phpCustomIni,
                            mysqlEnabled: mysqlEnabled,
                            mysqlPort: Int(mysqlPort) ?? 3306,
                            mysqlBufferPool: mysqlBufferPool,
                            mysqlDb: mysqlDb,
                            postgresEnabled: postgresEnabled,
                            postgresPort: Int(postgresPort) ?? 5432,
                            postgresSharedBuffers: postgresSharedBuffers,
                            postgresDb: postgresDb,
                            postgresUser: postgresUser,
                            redisEnabled: redisEnabled,
                            redisPort: Int(redisPort) ?? 6379,
                            redisMaxmemory: redisMaxmemory,
                            mailpitEnabled: mailpitEnabled,
                            mailpitSmtpPort: Int(mailpitSmtpPort) ?? 1025,
                            mailpitUiPort: Int(mailpitUiPort) ?? 8025,
                            phpmyadminEnabled: phpmyadminEnabled,
                            phpmyadminPort: Int(phpmyadminPort) ?? 8080,
                            minioEnabled: minioEnabled,
                            minioPort: Int(minioPort) ?? 9000,
                            minioConsolePort: Int(minioConsolePort) ?? 9001,
                            meilisearchEnabled: meilisearchEnabled,
                            meilisearchPort: Int(meilisearchPort) ?? 7700,
                            workers: workers
                        )
                        dismiss()
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || path.trimmingCharacters(in: .whitespaces).isEmpty)
                .keyboardShortcut(.defaultAction)
            }
            .padding(14)
        }
        .frame(width: 540, height: 670)
        .onAppear {
            if let e = existing {
                name = e.name
                path = e.path
                domain = e.domain ?? ""
                autoSleepMinutes = e.auto_sleep_minutes
                phpEnabled = e.php.enabled
                phpVersion = e.php.version
                phpPort = String(e.php.port)
                phpMemory = e.php.memory_limit
                docroot = e.php.docroot ?? ""
                phpXdebug = e.php.xdebug ?? false
                phpCustomIni = e.php.custom_ini ?? ""
                workers = e.workers ?? []
                mysqlEnabled = e.mysql.enabled
                mysqlPort = String(e.mysql.port)
                mysqlBufferPool = e.mysql.buffer_pool_size
                mysqlDb = e.mysql.database
                postgresEnabled = e.postgres.enabled
                postgresPort = String(e.postgres.port)
                postgresSharedBuffers = e.postgres.shared_buffers
                postgresDb = e.postgres.database
                postgresUser = e.postgres.user
                redisEnabled = e.redis.enabled
                redisPort = String(e.redis.port)
                redisMaxmemory = e.redis.maxmemory
                mailpitEnabled = e.mailpit.enabled
                mailpitSmtpPort = String(e.mailpit.smtp_port)
                mailpitUiPort = String(e.mailpit.ui_port)
                phpmyadminEnabled = e.phpmyadmin.enabled
                phpmyadminPort = String(e.phpmyadmin.port)
                if let m = e.minio {
                    minioEnabled = m.enabled
                    minioPort = String(m.port)
                    minioConsolePort = String(m.console_port)
                }
                if let ms = e.meilisearch {
                    meilisearchEnabled = ms.enabled
                    meilisearchPort = String(ms.port)
                }
            }
        }
    }

    private func pickFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.canCreateDirectories = true
        if panel.runModal() == .OK, let url = panel.url {
            path = url.path
            if name.trimmingCharacters(in: .whitespaces).isEmpty {
                name = url.lastPathComponent
            }
        }
    }
}
