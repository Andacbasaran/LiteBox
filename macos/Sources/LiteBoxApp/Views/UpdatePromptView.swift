import SwiftUI
import AppKit

@MainActor
final class UpdatePromptWindowController: NSObject, NSWindowDelegate {
    static let shared = UpdatePromptWindowController()

    private var panel: NSPanel?

    func show(updater: UpdateManager) {
        if let existing = panel {
            existing.contentViewController = NSHostingController(
                rootView: UpdatePromptView(updater: updater) { [weak self] in
                    self?.close()
                }
            )
            existing.center()
            existing.makeKeyAndOrderFront(nil)
            existing.orderFrontRegardless()
            return
        }

        let contentView = UpdatePromptView(updater: updater) { [weak self] in
            self?.close()
        }
        let hosting = NSHostingController(rootView: contentView)

        let panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 520, height: 430),
            styleMask: [.titled, .closable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        panel.title = L10n.t("LiteBox Güncellemesi", en: "LiteBox Update")
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        panel.isMovableByWindowBackground = true
        panel.isReleasedWhenClosed = false
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.hidesOnDeactivate = false
        panel.contentViewController = hosting
        panel.delegate = self
        panel.center()
        panel.makeKeyAndOrderFront(nil)
        panel.orderFrontRegardless()

        self.panel = panel
    }

    func close() {
        panel?.orderOut(nil)
        panel?.close()
        panel = nil
    }

    func windowWillClose(_ notification: Notification) {
        panel = nil
    }
}

struct UpdatePromptView: View {
    @ObservedObject var updater: UpdateManager
    @AppStorage(L10n.storageKey) private var appLanguage: String = AppLanguage.system.rawValue
    let onDismiss: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let update = updater.availableUpdate {
                // Header
                HStack(alignment: .top, spacing: 14) {
                    Image(nsImage: NSApp.applicationIconImage)
                        .resizable()
                        .frame(width: 56, height: 56)

                    VStack(alignment: .leading, spacing: 4) {
                        Text(L10n.t("LiteBox'ın yeni bir sürümü hazır!", en: "A new version of LiteBox is available!"))
                            .font(.title3.weight(.semibold))

                        Text(L10n.t(
                            "LiteBox v\(update.version) yayınlandı — şu an v\(updater.currentVersion) kullanıyorsunuz.",
                            en: "LiteBox v\(update.version) is now available — you have v\(updater.currentVersion)."
                        ))
                        .font(.callout)
                        .foregroundStyle(.secondary)

                        HStack(spacing: 6) {
                            Text("v\(updater.currentVersion)")
                                .font(.caption.monospacedDigit().weight(.medium))
                                .padding(.horizontal, 7)
                                .padding(.vertical, 2)
                                .background(Color.secondary.opacity(0.14), in: Capsule())

                            Image(systemName: "arrow.right")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.secondary)

                            Text("v\(update.version)")
                                .font(.caption.monospacedDigit().weight(.semibold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 2)
                                .background(Color.accentColor.gradient, in: Capsule())
                        }
                        .padding(.top, 2)
                    }
                    Spacer(minLength: 0)
                }

                // Release Notes Box
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Label(
                            L10n.t("Güncelleme Notları", en: "Release Notes"),
                            systemImage: "doc.text"
                        )
                        .font(.subheadline.weight(.semibold))

                        Spacer()

                        Link(destination: update.htmlURL) {
                            HStack(spacing: 3) {
                                Text(L10n.t("GitHub'da Gör", en: "View on GitHub"))
                                Image(systemName: "arrow.up.right")
                                    .font(.caption2)
                            }
                            .font(.caption)
                        }
                    }

                    ScrollView {
                        ReleaseNotesMarkdownView(markdown: update.notes)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(12)
                    }
                    .frame(minHeight: 165, maxHeight: 220)
                    .background(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .fill(Color(nsColor: .textBackgroundColor))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(Color.primary.opacity(0.08), lineWidth: 1)
                    )
                }

                // Live installation progress or error
                if updater.isInstalling {
                    HStack(spacing: 10) {
                        ProgressView()
                            .controlSize(.small)
                        Text(updater.statusText ?? L10n.t("Güncelleniyor…", en: "Updating…"))
                            .font(.callout)
                            .foregroundStyle(.secondary)
                        Spacer()
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .background(Color.accentColor.opacity(0.08), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                } else if let err = updater.lastError {
                    HStack(alignment: .top, spacing: 8) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(.red)
                        Text(err)
                            .font(.caption)
                            .foregroundStyle(.red)
                        Spacer()
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }

                Divider()

                // Action Footer
                HStack(spacing: 10) {
                    Button(L10n.t("Bu Sürümü Atla", en: "Skip This Version")) {
                        updater.skipCurrentUpdate()
                    }
                    .buttonStyle(.borderless)
                    .foregroundStyle(.secondary)
                    .disabled(updater.isInstalling)

                    Spacer()

                    Button(L10n.t("Daha Sonra Hatırlat", en: "Remind Me Later")) {
                        updater.snoozeCurrentUpdate(hours: 24)
                    }
                    .disabled(updater.isInstalling)

                    Button(updater.isInstalling
                           ? L10n.t("Güncelleniyor…", en: "Updating…")
                           : L10n.t("Güncelle ve Yeniden Başlat", en: "Install & Relaunch")) {
                        Task { await updater.installAvailableUpdate() }
                    }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .disabled(updater.isInstalling)
                }
            } else {
                VStack(spacing: 10) {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 32))
                        .foregroundStyle(.green)
                    Text(L10n.t("LiteBox güncel (v\(updater.currentVersion)).", en: "LiteBox is up to date (v\(updater.currentVersion))."))
                        .font(.headline)
                    Button(L10n.t("Kapat", en: "Close")) {
                        onDismiss()
                    }
                    .padding(.top, 4)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .id(appLanguage)
        .padding(.horizontal, 22)
        .padding(.top, 26)
        .padding(.bottom, 18)
        .frame(width: 520)
    }
}

/// Renders GitHub Release markdown notes cleanly (headings, bullet lists, inline formatting).
private struct ReleaseNotesMarkdownView: View {
    let markdown: String

    private struct LineBlock: Identifiable {
        let id: Int
        let kind: Kind
        let text: String

        enum Kind {
            case heading(Int)
            case bullet
            case paragraph
        }
    }

    private var blocks: [LineBlock] {
        let trimmed = markdown.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return [] }

        var result: [LineBlock] = []
        let lines = trimmed.components(separatedBy: .newlines)
        for (idx, rawLine) in lines.enumerated() {
            let line = rawLine.trimmingCharacters(in: .whitespaces)
            if line.isEmpty { continue }

            if line.hasPrefix("### ") {
                result.append(LineBlock(id: idx, kind: .heading(3), text: String(line.dropFirst(4))))
            } else if line.hasPrefix("## ") {
                result.append(LineBlock(id: idx, kind: .heading(2), text: String(line.dropFirst(3))))
            } else if line.hasPrefix("# ") {
                result.append(LineBlock(id: idx, kind: .heading(1), text: String(line.dropFirst(2))))
            } else if line.hasPrefix("- ") || line.hasPrefix("* ") {
                result.append(LineBlock(id: idx, kind: .bullet, text: String(line.dropFirst(2))))
            } else {
                result.append(LineBlock(id: idx, kind: .paragraph, text: line))
            }
        }
        return result
    }

    var body: some View {
        if blocks.isEmpty {
            Text(L10n.t(
                "Bu sürüm için güncelleme notu eklenmemiş.",
                en: "No release notes provided for this version."
            ))
            .font(.callout)
            .foregroundStyle(.secondary)
        } else {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(blocks) { block in
                    switch block.kind {
                    case .heading(let level):
                        inlineMarkdownText(block.text)
                            .font(level == 1 ? .headline : .subheadline.weight(.semibold))
                            .padding(.top, block.id == 0 ? 0 : 6)
                    case .bullet:
                        HStack(alignment: .top, spacing: 6) {
                            Text("•")
                                .foregroundStyle(.secondary)
                            inlineMarkdownText(block.text)
                                .font(.callout)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    case .paragraph:
                        inlineMarkdownText(block.text)
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .textSelection(.enabled)
        }
    }

    private func inlineMarkdownText(_ source: String) -> Text {
        if let attributed = try? AttributedString(
            markdown: source,
            options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        ) {
            return Text(attributed)
        }
        return Text(source)
    }
}
