import SwiftUI
import AppKit
import ServiceManagement

struct SettingsView: View {
    var body: some View {
        TabView {
            GeneralSettingsView()
                .tabItem { Label("Genel", systemImage: "gearshape") }
            AboutView()
                .tabItem { Label("Hakkında", systemImage: "info.circle") }
        }
        .frame(width: 500, height: 420)
    }
}

struct GeneralSettingsView: View {
    @AppStorage("autoSleepEnabled") private var autoSleepEnabled = false
    @State private var launchAtLogin = SMAppService.mainApp.status == .enabled
    @State private var loginError: String?

    var body: some View {
        Form {
            Section {
                Toggle("Oturum açıldığında LiteBox'ı başlat", isOn: Binding(
                    get: { launchAtLogin },
                    set: { newValue in
                        do {
                            if newValue {
                                try SMAppService.mainApp.register()
                            } else {
                                try SMAppService.mainApp.unregister()
                            }
                            launchAtLogin = newValue
                            loginError = nil
                        } catch {
                            loginError = error.localizedDescription
                        }
                    }
                ))
                if let loginError {
                    Text(loginError)
                        .font(.caption)
                        .foregroundStyle(.red)
                }
            } footer: {
                Text("LiteBox menü çubuğunda bekler; projeler siz başlatana kadar bellek kullanmaz.")
            }

            Section {
                Toggle("Otomatik uyku (Auto-Sleep) etkin", isOn: $autoSleepEnabled)
            } header: {
                Text("Otomatik Uyku")
            } footer: {
                Text("Varsayılan olarak kapalıdır. Yalnızca siz açarsanız ve proje ayarlarında süre seçiliyse boşta kalan projeleri otomatik durdurur.")
            }

            Section("Veriler") {
                LabeledContent("Proje verileri") {
                    Button("Finder'da Göster") {
                        let dir = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".litebox")
                        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                        NSWorkspace.shared.open(dir)
                    }
                }
                LabeledContent("Komut satırı aracı") {
                    Text(CoreBridge.shared.resolveBinaryURL()?.path.replacingOccurrences(of: NSHomeDirectory(), with: "~") ?? "Bulunamadı")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                }
            }
        }
        .formStyle(.grouped)
    }
}

struct AboutView: View {
    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "dev"
    }

    var body: some View {
        VStack(spacing: 10) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: 88, height: 88)
            Text("LiteBox")
                .font(.title.weight(.semibold))
            Text("Sürüm \(version)")
                .font(.callout)
                .foregroundStyle(.secondary)
            Text("Mac için sanal makinesiz, ultra hafif geliştirme ortamı.")
                .font(.callout)
                .multilineTextAlignment(.center)
                .padding(.top, 2)
            HStack(spacing: 16) {
                Link("Web Sitesi", destination: URL(string: "https://litebox.andacbasaran.com")!)
                Link("GitHub", destination: URL(string: "https://github.com/Andacbasaran/LiteBox")!)
            }
            .padding(.top, 4)
            Text("© 2026 Andaç Başaran · MIT Lisansı")
                .font(.caption)
                .foregroundStyle(.tertiary)
                .padding(.top, 6)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
