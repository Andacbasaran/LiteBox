import Foundation
import SwiftUI

enum AppLanguage: String, CaseIterable, Identifiable {
    case system
    case tr
    case en

    var id: String { rawValue }

    var displayName: String {
        switch self {
        case .system: return L10n.t("Sistem Dili", en: "System Default")
        case .tr: return "Türkçe"
        case .en: return "English"
        }
    }
}

enum L10n {
    static let storageKey = "appLanguage"

    static var currentLanguage: AppLanguage {
        let raw = UserDefaults.standard.string(forKey: storageKey) ?? AppLanguage.system.rawValue
        return AppLanguage(rawValue: raw) ?? .system
    }

    static var isTurkish: Bool {
        switch currentLanguage {
        case .tr:
            return true
        case .en:
            return false
        case .system:
            let preferred = Locale.preferredLanguages.first?.lowercased() ?? "en"
            return preferred.hasPrefix("tr")
        }
    }

    static func t(_ tr: String, en: String) -> String {
        isTurkish ? tr : en
    }
}
