import SwiftUI

struct RuntimesView: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        Form {
            if appState.globalStatus.host_vm.running {
                let vm = appState.globalStatus.host_vm
                Section {
                    HStack(spacing: 12) {
                        IconTile(symbol: "exclamationmark.triangle.fill", tint: .orange, size: 36)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("\(vm.runtime_name) çalışıyor")
                                .font(.headline)
                            Text("Arka planda \(formatMB(vm.rss_mb)) bellek kullanıyor (\(vm.process_count) süreç). docker-compose projelerinizi içe aktarıp bu belleği geri kazanın.")
                                .font(.callout)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Aktar ve Kapat…") {
                            appState.showingDockerImportSheet = true
                        }
                        .buttonStyle(.borderedProminent)
                    }
                    .padding(.vertical, 4)
                }
            }

            if let report = appState.runtimeReport {
                Section(L10n.t("Paket Yöneticisi", en: "Package Manager")) {
                    row(
                        title: "Homebrew",
                        subtitle: report.brew_path ?? L10n.t("Kurulu değil — brew.sh", en: "Not installed — brew.sh"),
                        path: nil,
                        symbol: "mug.fill",
                        tint: .brown,
                        installed: report.brew_installed,
                        formula: nil
                    )
                }

                Section {
                    ForEach(report.php_versions) { php in
                        row(info: php, style: .of("php"))
                    }
                    if let exts = report.php_extensions, !exts.isEmpty {
                        let highlight = ["pdo_mysql", "pdo_pgsql", "redis", "imagick", "xdebug", "intl", "gd", "mbstring", "curl", "opcache", "zip"]
                        let shown = highlight.filter { h in exts.contains { $0.caseInsensitiveCompare(h) == .orderedSame } }
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Yüklü PHP Uzantıları (\(exts.count))")
                                .font(.caption.weight(.medium))
                                .foregroundStyle(.secondary)
                            HStack(spacing: 6) {
                                ForEach(shown, id: \.self) { ext in
                                    Text(ext)
                                        .font(.caption2.monospaced())
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(Color.indigo.opacity(0.10), in: Capsule())
                                        .foregroundStyle(.indigo)
                                }
                            }
                        }
                        .padding(.vertical, 2)
                    }
                } header: {
                    Text("PHP")
                } footer: {
                    HStack(spacing: 8) {
                        Text("Ek sürüm yükle:")
                        ForEach(["php@8.3", "php@8.2"], id: \.self) { formula in
                            Button(formula) {
                                Task { await appState.installFormula(formula) }
                            }
                            .buttonStyle(.link)
                            .disabled(appState.isBusy || !report.brew_installed)
                        }
                    }
                }

                Section {
                    if let mysqls = report.mysql_versions, !mysqls.isEmpty {
                        ForEach(mysqls) { m in
                            row(info: m, style: .of("mysql"))
                        }
                    } else {
                        row(info: report.mysql, style: .of("mysql"))
                    }
                    if let pgs = report.postgres_versions, !pgs.isEmpty {
                        ForEach(pgs) { pg in
                            row(info: pg, style: .of("postgres"))
                        }
                    } else {
                        row(info: report.postgres, style: .of("postgres"))
                    }
                } header: {
                    Text(L10n.t("Veritabanları", en: "Databases"))
                } footer: {
                    HStack(spacing: 8) {
                        Text(L10n.t("Ek sürüm yükle:", en: "Install version:"))
                        ForEach(["mysql@8.0", "mysql@8.4", "postgresql@16", "postgresql@17"], id: \.self) { formula in
                            Button(formula) {
                                Task { await appState.installFormula(formula) }
                            }
                            .buttonStyle(.link)
                            .disabled(appState.isBusy || !report.brew_installed)
                        }
                    }
                }

                Section(L10n.t("Önbellek, E‑posta, Depolama ve Araçlar", en: "Cache, Mail, Storage & Tools")) {
                    row(info: report.redis, style: .of("redis"))
                    row(info: report.mailpit, style: .of("mailpit"))
                    row(info: report.phpmyadmin, style: .of("phpmyadmin"))
                    if let minio = report.minio {
                        row(info: minio, style: .of("minio"))
                    }
                    if let meili = report.meilisearch {
                        row(info: meili, style: .of("meilisearch"))
                    }
                    if let cf = report.cloudflared {
                        row(info: cf, style: .of("cloudflared"))
                    }
                }
            } else {
                Section {
                    HStack {
                        Spacer()
                        ProgressView("Servisler taranıyor…")
                        Spacer()
                    }
                    .padding(.vertical, 30)
                }
            }
        }
        .formStyle(.grouped)
        .navigationTitle(L10n.t("Servisler", en: "Runtimes"))
        .navigationSubtitle(L10n.t("Homebrew ile yönetilen native çalışma ortamları", en: "Native runtimes managed via Homebrew"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    Task { await appState.refreshRuntimes() }
                } label: {
                    Label("Yeniden Tara", systemImage: "arrow.clockwise")
                }
                .help("Yeniden tara")
            }
        }
    }

    private func row(info: BinaryInfo, style: ServiceStyle) -> some View {
        row(
            title: info.installed ? info.name.replacingOccurrences(of: "php ", with: "PHP ") : style.title,
            subtitle: info.version,
            path: info.path.isEmpty ? nil : info.path,
            symbol: style.symbol,
            tint: style.tint,
            installed: info.installed,
            formula: info.brew_formula
        )
    }

    private func row(title: String, subtitle: String, path: String?, symbol: String, tint: Color, installed: Bool, formula: String?) -> some View {
        HStack(spacing: 12) {
            IconTile(symbol: symbol, tint: tint, size: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.body.weight(.medium))
                Text(subtitle)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                if let path {
                    Text(path)
                        .font(.caption2.monospaced())
                        .foregroundStyle(.tertiary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            Spacer()
            if installed {
                StatusPill(text: "Yüklü", color: .green)
            } else if let formula {
                Button("Yükle") {
                    Task { await appState.installFormula(formula) }
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(appState.isBusy)
            } else {
                StatusPill(text: "Eksik", color: .orange)
            }
        }
        .padding(.vertical, 2)
    }
}
