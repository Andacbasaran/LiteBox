import SwiftUI
import AppKit

// MARK: - Service styling (SF Symbols + system tints)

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
        default:
            return ServiceStyle(title: name.capitalized, symbol: "gearshape.fill", tint: .gray)
        }
    }
}

/// System Settings–style rounded icon tile.
struct IconTile: View {
    let symbol: String
    let tint: Color
    var size: CGFloat = 28

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.27, style: .continuous)
            .fill(tint.gradient)
            .frame(width: size, height: size)
            .overlay(
                Image(systemName: symbol)
                    .font(.system(size: size * 0.46, weight: .semibold))
                    .foregroundStyle(.white)
            )
            .shadow(color: .black.opacity(0.12), radius: 0.5, y: 0.5)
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
            RoundedRectangle(cornerRadius: size * 0.27, style: .continuous)
                .fill(tint.gradient)
                .frame(width: size, height: size)
                .overlay(
                    Text(String(name.prefix(1)).uppercased())
                        .font(.system(size: size * 0.5, weight: .bold, design: .rounded))
                        .foregroundStyle(.white)
                )
            Circle()
                .fill(active ? Color.green : Color(nsColor: .systemGray))
                .frame(width: size * 0.36, height: size * 0.36)
                .overlay(Circle().stroke(Color(nsColor: .windowBackgroundColor), lineWidth: 1.5))
                .offset(x: size * 0.12, y: size * 0.12)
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
        .background(color.opacity(0.13), in: Capsule())
        .foregroundStyle(color)
    }
}

/// Floating HUD-style notification (like macOS volume/brightness HUD).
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
        .padding(.vertical, 10)
        .background(.regularMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(.separator.opacity(0.6), lineWidth: 0.5))
        .shadow(color: .black.opacity(0.15), radius: 12, y: 4)
    }
}

func formatMB(_ v: Double) -> String {
    if v >= 1024 { return String(format: "%.2f GB", v / 1024) }
    return String(format: "%.0f MB", max(v, 0))
}
