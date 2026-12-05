import SwiftUI
import AppKit

// MARK: - Service styling (SF Symbols + crisp flat system tints)

struct ServiceStyle {
    let title: String
    let symbol: String
    let tint: Color

    static func of(_ name: String) -> ServiceStyle {
        switch name {
        case "php":
            return ServiceStyle(title: "PHP", symbol: "chevron.left.forwardslash.chevron.right", tint: .indigo)
        case "mysql":
            return ServiceStyle(title: "MySQL", symbol: "cylinder.split.1x2.fill", tint: .blue)
        case "postgres":
            return ServiceStyle(title: "PostgreSQL", symbol: "cylinder.fill", tint: .teal)
        case "redis":
            return ServiceStyle(title: "Redis", symbol: "bolt.fill", tint: .red)
        case "mailpit":
            return ServiceStyle(title: "Mailpit", symbol: "envelope.fill", tint: .pink)
        case "phpmyadmin":
            return ServiceStyle(title: "phpMyAdmin", symbol: "tablecells.fill", tint: .orange)
        case "minio":
            return ServiceStyle(title: "MinIO (S3)", symbol: "externaldrive.fill.badge.icloud", tint: .mint)
        case "meilisearch":
            return ServiceStyle(title: "Meilisearch", symbol: "magnifyingglass.circle.fill", tint: .cyan)
        case "cloudflared":
            return ServiceStyle(title: "Cloudflared", symbol: "globe", tint: .orange)
        default:
            if name.hasPrefix("worker:") {
                let label = String(name.dropFirst("worker:".count))
                return ServiceStyle(title: label, symbol: "terminal.fill", tint: .purple)
            }
            return ServiceStyle(title: name.capitalized, symbol: "gearshape.fill", tint: .gray)
        }
    }
}

/// Modern flat icon tile — clean subtle tint surface with crisp hairline border.
struct IconTile: View {
    let symbol: String
    let tint: Color
    var size: CGFloat = 28

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
            .fill(tint.opacity(0.14))
            .frame(width: size, height: size)
            .overlay(
                Image(systemName: symbol)
                    .font(.system(size: size * 0.44, weight: .semibold))
                    .foregroundStyle(tint)
            )
            .overlay(
                RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
                    .strokeBorder(tint.opacity(0.22), lineWidth: 0.75)
            )
    }
}

struct ProjectAvatar: View {
    let name: String
    var size: CGFloat = 24
    var active: Bool = false

    private static let palette: [Color] = [.indigo, .orange, .pink, .teal, .purple, .blue, .mint, .red, .cyan]

    var body: some View {
        let idx = name.unicodeScalars.reduce(0) { $0 + Int($1.value) } % Self.palette.count
        let tint = Self.palette[idx]
        ZStack(alignment: .bottomTrailing) {
            RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
                .fill(tint.opacity(0.16))
                .frame(width: size, height: size)
                .overlay(
                    Text(String(name.prefix(1)).uppercased())
                        .font(.system(size: size * 0.48, weight: .bold, design: .rounded))
                        .foregroundStyle(tint)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
                        .strokeBorder(tint.opacity(0.25), lineWidth: 0.75)
                )
            Circle()
                .fill(active ? Color.green : Color(nsColor: .tertiaryLabelColor))
                .frame(width: size * 0.34, height: size * 0.34)
                .overlay(Circle().stroke(Color(nsColor: .windowBackgroundColor), lineWidth: 1.5))
                .offset(x: size * 0.1, y: size * 0.1)
        }
    }
}

struct StatusPill: View {
    let text: String
    let color: Color

    var body: some View {
        HStack(spacing: 5) {
            Circle().fill(color).frame(width: 6, height: 6)
            Text(text).font(.caption.weight(.medium))
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(color.opacity(0.12), in: Capsule())
        .overlay(Capsule().strokeBorder(color.opacity(0.22), lineWidth: 0.5))
        .foregroundStyle(color)
    }
}

struct FrameworkBadge: View {
    let name: String

    var body: some View {
        Text(name)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(Color.accentColor.opacity(0.12), in: Capsule())
            .overlay(Capsule().strokeBorder(Color.accentColor.opacity(0.22), lineWidth: 0.5))
            .foregroundStyle(Color.accentColor)
    }
}

/// Crisp flat metric card for Overview and ProjectDetail headers.
struct FlatMetricCard: View {
    let title: String
    let value: String
    let caption: String
    let symbol: String
    let tint: Color

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: symbol)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(tint)
                Text(title)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(.secondary)
                Spacer()
            }
            Text(value)
                .font(.system(.title2, design: .rounded).weight(.semibold))
                .monospacedDigit()
                .foregroundStyle(.primary)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
            Text(caption)
                .font(.caption2)
                .foregroundStyle(.secondary)
                .lineLimit(1)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(.separator.opacity(0.65), lineWidth: 0.75)
        )
    }
}

/// Flat floating HUD notification.
struct HUDToast: View {
    let text: String
    let symbol: String
    var showsSpinner: Bool = false

    var body: some View {
        HStack(spacing: 8) {
            if showsSpinner {
                ProgressView().controlSize(.small)
            } else {
                Image(systemName: symbol).foregroundStyle(.green)
            }
            Text(text).font(.callout.weight(.medium))
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 9)
        .background(Color(nsColor: .windowBackgroundColor), in: Capsule())
        .overlay(Capsule().strokeBorder(.separator, lineWidth: 1))
        .shadow(color: .black.opacity(0.10), radius: 8, y: 3)
    }
}

func formatMB(_ v: Double) -> String {
    if v >= 1024 { return String(format: "%.2f GB", v / 1024) }
    return String(format: "%.0f MB", max(v, 0))
}
