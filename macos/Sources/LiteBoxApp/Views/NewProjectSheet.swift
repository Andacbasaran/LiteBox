import SwiftUI
import AppKit

struct NewProjectSheet: View {
    @EnvironmentObject var appState: AppState
    @Environment(\.dismiss) var dismiss

    @State private var name = ""
    @State private var path = ""
    @State private var phpEnabled = true
    @State private var phpVersion = "auto"
    @State private var phpPort = "8000"
    @State private var phpMemory = "128M"
    @State private var docroot = ""

    @State private var mysqlEnabled = true
    @State private var mysqlPort = "3306"
    @State private var mysqlBufferPool = "64M"
    @State private var mysqlDb = "app"

    @State private var redisEnabled = false
    @State private var redisPort = "6379"
    @State private var redisMaxmemory = "32mb"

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
                Text("Yeni LiteBox Projesi")
                    .font(.title3.bold())
                Spacer()
            }
            .padding(16)

            Divider()

            Form {
                Section("Proje Bilgileri") {
                    TextField("Proje Adı (örn: eticaret)", text: $name)
                    HStack {
                        TextField("Proje Klasörü", text: $path)
                        Button("Seç...") {
                            pickFolder()
                        }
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
                        TextField("Varsayılan DB Adı", text: $mysqlDb)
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
            }
            .formStyle(.grouped)

            Divider()

            HStack {
                Spacer()
                Button("İptal") {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)

                Button("Projeyi Oluştur") {
                    let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
                    let cleanPath = path.trimmingCharacters(in: .whitespacesAndNewlines)
                    Task {
                        await appState.addProject(
                            name: cleanName,
                            path: cleanPath,
                            phpEnabled: phpEnabled,
                            phpVersion: phpVersion,
                            phpPort: Int(phpPort) ?? 8000,
                            phpMemory: phpMemory,
                            docroot: docroot,
                            mysqlEnabled: mysqlEnabled,
                            mysqlPort: Int(mysqlPort) ?? 3306,
                            mysqlBufferPool: mysqlBufferPool,
                            mysqlDb: mysqlDb,
                            redisEnabled: redisEnabled,
                            redisPort: Int(redisPort) ?? 6379,
                            redisMaxmemory: redisMaxmemory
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
        .frame(width: 500, height: 610)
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
