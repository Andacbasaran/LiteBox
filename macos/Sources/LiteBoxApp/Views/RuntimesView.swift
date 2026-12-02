import SwiftUI

struct RuntimesView: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                HStack {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Servisler & Homebrew")
                            .font(.title2.bold())
                        Text("LiteBox, sanal makine açmadan bilgisayarındaki native binary'leri proje bazlı izole klasörlerle çalıştırır.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button {
                        Task { await appState.refreshRuntimes() }
                    } label: {
                        Label("Tekrar Tara", systemImage: "arrow.clockwise")
                    }
                }

                if let report = appState.runtimeReport {
                    // Homebrew card
                    HStack {
                        Image(systemName: report.brew_installed ? "checkmark.circle.fill" : "xmark.circle.fill")
                            .foregroundStyle(report.brew_installed ? .green : .red)
                        VStack(alignment: .leading) {
                            Text("Homebrew")
                                .font(.headline)
                            Text(report.brew_path ?? "Kurulu değil (brew.sh)")
                                .font(.caption.monospaced())
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                    }
                    .padding(12)
                    .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))

                    // PHP versions
                    VStack(alignment: .leading, spacing: 8) {
                        Text("PHP Sürümleri")
                            .font(.headline)

                        ForEach(report.php_versions) { php in
                            binaryRow(php)
                        }

                        HStack(spacing: 8) {
                            Text("Ek sürüm kur:")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            ForEach(["php@8.3", "php@8.2"], id: \.self) { formula in
                                Button("brew install \(formula)") {
                                    Task { await appState.installFormula(formula) }
                                }
                                .controlSize(.small)
                                .disabled(appState.isBusy || !report.brew_installed)
                            }
                        }
                        .padding(.top, 4)
                    }

                    // MySQL & Redis
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Veritabanı & Cache")
                            .font(.headline)
                        binaryRow(report.mysql)
                        binaryRow(report.redis)
                    }
                } else {
                    ProgressView("Servisler taranıyor...")
                        .frame(maxWidth: .infinity, minHeight: 200)
                }
            }
            .padding(20)
        }
    }

    private func binaryRow(_ info: BinaryInfo) -> some View {
        HStack(spacing: 12) {
            Image(systemName: info.installed ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(info.installed ? .green : .orange)

            VStack(alignment: .leading, spacing: 2) {
                Text(info.name)
                    .font(.headline)
                Text(info.version)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                if !info.path.isEmpty {
                    Text(info.path)
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                }
            }

            Spacer()

            if info.installed {
                Text("Hazır")
                    .font(.caption.bold())
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Color.green.opacity(0.16), in: Capsule())
                    .foregroundStyle(.green)
            } else {
                Button("Homebrew ile Kur") {
                    Task { await appState.installFormula(info.brew_formula) }
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(appState.isBusy)
            }
        }
        .padding(12)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
    }
}
