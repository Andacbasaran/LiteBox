import SwiftUI
import AppKit

struct CommandPaletteItem: Identifiable {
    let id: String
    let title: String
    let subtitle: String
    let symbol: String
    let tint: Color
    let badge: String?
    let action: @MainActor () -> Void
}

struct CommandPaletteView: View {
    @EnvironmentObject var appState: AppState
    @Environment(\.dismiss) private var dismiss
    @State private var query: String = ""
    @FocusState private var searchFocused: Bool

    private var allItems: [CommandPaletteItem] {
        var list: [CommandPaletteItem] = []

        for p in appState.globalStatus.projects {
            let running = p.running_services > 0
            list.append(CommandPaletteItem(
                id: "open-\(p.id)",
                title: p.config.name,
                subtitle: p.config.domain ?? p.config.path,
                symbol: "folder.fill",
                tint: running ? .green : .secondary,
                badge: running ? L10n.t("Çalışıyor", en: "Running") : L10n.t("Durdu", en: "Stopped"),
                action: {
                    appState.selection = .project(p.id)
                    Task { await appState.loadLogs(for: p.id) }
                }
            ))
            list.append(CommandPaletteItem(
                id: "toggle-\(p.id)",
                title: running
                    ? L10n.t("\(p.config.name) — Durdur", en: "\(p.config.name) — Stop")
                    : L10n.t("\(p.config.name) — Başlat", en: "\(p.config.name) — Start"),
                subtitle: L10n.t("Proje servislerini değiştir", en: "Toggle project services"),
                symbol: running ? "stop.circle.fill" : "play.circle.fill",
                tint: running ? .red : .green,
                badge: nil,
                action: {
                    Task {
                        if running {
                            await appState.stopProject(p.id)
                        } else {
                            await appState.startProject(p.id)
                        }
                    }
                }
            ))
            if p.config.php.enabled {
                let targetUrl: String
                if let dom = p.config.domain, !dom.isEmpty {
                    targetUrl = "http://\(dom)"
                } else {
                    targetUrl = "http://127.0.0.1:\(p.config.php.port)"
                }
                list.append(CommandPaletteItem(
                    id: "web-\(p.id)",
                    title: L10n.t("\(p.config.name) — Tarayıcıda Aç", en: "\(p.config.name) — Open in Browser"),
                    subtitle: targetUrl,
                    symbol: "safari",
                    tint: .blue,
                    badge: nil,
                    action: {
                        if let u = URL(string: targetUrl) {
                            NSWorkspace.shared.open(u)
                        }
                    }
                ))
            }
            list.append(CommandPaletteItem(
                id: "term-\(p.id)",
                title: L10n.t("\(p.config.name) — Terminal Aç", en: "\(p.config.name) — Open Terminal"),
                subtitle: p.config.path,
                symbol: "terminal.fill",
                tint: .indigo,
                badge: nil,
                action: {
                    appState.openTerminal(command: "cd '\(p.config.path)'")
                }
            ))
            if p.config.mysql.enabled || p.config.postgres.enabled {
                list.append(CommandPaletteItem(
                    id: "snap-\(p.id)",
                    title: L10n.t("\(p.config.name) — DB Snapshot Al", en: "\(p.config.name) — Create DB Snapshot"),
                    subtitle: L10n.t("Sıkıştırılmış .sql.gz anlık yedek", en: "Compressed .sql.gz instant snapshot"),
                    symbol: "camera.aperture",
                    tint: .purple,
                    badge: nil,
                    action: {
                        Task { await appState.createSnapshot(projectId: p.id) }
                    }
                ))
            }
        }

        // Global actions
        list.append(CommandPaletteItem(
            id: "nav-overview",
            title: L10n.t("Genel Bakış", en: "Overview"),
            subtitle: L10n.t("Çalışma alanı özeti ve bellek grafiği", en: "Workspace summary & memory graph"),
            symbol: "square.grid.2x2",
            tint: .accentColor,
            badge: nil,
            action: { appState.selection = .overview }
        ))
        list.append(CommandPaletteItem(
            id: "nav-runtimes",
            title: L10n.t("Servisler & Çalışma Ortamları", en: "Runtimes & Services"),
            subtitle: L10n.t("PHP, MySQL, PostgreSQL, Redis, MinIO, Meilisearch", en: "PHP, MySQL, PostgreSQL, Redis, MinIO, Meilisearch"),
            symbol: "shippingbox",
            tint: .orange,
            badge: nil,
            action: { appState.selection = .runtimes }
        ))
        list.append(CommandPaletteItem(
            id: "act-new",
            title: L10n.t("Yeni Proje Ekle…", en: "New Project…"),
            subtitle: "⌘N",
            symbol: "plus.circle.fill",
            tint: .green,
            badge: nil,
            action: { appState.showingNewProjectSheet = true }
        ))
        list.append(CommandPaletteItem(
            id: "act-docker",
            title: L10n.t("Docker / OrbStack'tan Aktar…", en: "Migrate from Docker / OrbStack…"),
            subtitle: "⇧⌘D",
            symbol: "arrow.triangle.2.circlepath",
            tint: .blue,
            badge: nil,
            action: { appState.showingDockerImportSheet = true }
        ))
        if appState.globalStatus.running_projects > 0 {
            list.append(CommandPaletteItem(
                id: "act-stop-all",
                title: L10n.t("Tüm Servisleri Durdur", en: "Stop All Services"),
                subtitle: "⇧⌘.",
                symbol: "stop.fill",
                tint: .red,
                badge: nil,
                action: { Task { await appState.stopAll() } }
            ))
        }
        return list
    }

    private var filtered: [CommandPaletteItem] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return allItems }
        return allItems.filter {
            $0.title.lowercased().contains(q) || $0.subtitle.lowercased().contains(q)
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Image(systemName: "magnifyingglass")
                    .font(.title3)
                    .foregroundStyle(.secondary)
                TextField(
                    L10n.t("Proje veya komut ara…", en: "Search projects or commands…"),
                    text: $query
                )
                .textFieldStyle(.plain)
                .font(.title3)
                .focused($searchFocused)
                .onSubmit {
                    if let first = filtered.first {
                        run(first)
                    }
                }
                Text("ESC")
                    .font(.caption2.monospaced())
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 4))
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            Divider()

            ScrollView {
                LazyVStack(spacing: 2) {
                    if filtered.isEmpty {
                        Text(L10n.t("Eşleşen komut bulunamadı", en: "No matching commands"))
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .padding(.vertical, 28)
                    } else {
                        ForEach(filtered) { item in
                            Button {
                                run(item)
                            } label: {
                                HStack(spacing: 10) {
                                    IconTile(symbol: item.symbol, tint: item.tint, size: 26)
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(item.title)
                                            .font(.callout.weight(.medium))
                                            .foregroundStyle(.primary)
                                        Text(item.subtitle)
                                            .font(.caption)
                                            .foregroundStyle(.secondary)
                                            .lineLimit(1)
                                            .truncationMode(.middle)
                                    }
                                    Spacer()
                                    if let badge = item.badge {
                                        Text(badge)
                                            .font(.caption2.weight(.medium))
                                            .foregroundStyle(.secondary)
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 2)
                                            .background(Color.secondary.opacity(0.12), in: Capsule())
                                    }
                                }
                                .padding(.horizontal, 12)
                                .padding(.vertical, 7)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                .padding(6)
            }
            .frame(maxHeight: 340)
        }
        .frame(width: 520)
        .background(Color(nsColor: .windowBackgroundColor))
        .onAppear { searchFocused = true }
    }

    private func run(_ item: CommandPaletteItem) {
        dismiss()
        item.action()
    }
}
