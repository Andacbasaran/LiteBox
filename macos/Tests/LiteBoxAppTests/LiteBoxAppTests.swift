import XCTest
@testable import LiteBoxApp

final class LiteBoxAppTests: XCTestCase {

    func testVersionComparison() {
        XCTAssertTrue(UpdateManager.isNewer(remote: "0.6.8", current: "0.6.7"))
        XCTAssertTrue(UpdateManager.isNewer(remote: "0.7.0", current: "0.6.9"))
        XCTAssertTrue(UpdateManager.isNewer(remote: "1.0.0", current: "0.9.9"))
        XCTAssertFalse(UpdateManager.isNewer(remote: "0.6.7", current: "0.6.7"))
        XCTAssertFalse(UpdateManager.isNewer(remote: "0.6.6", current: "0.6.7"))
        XCTAssertTrue(UpdateManager.isNewer(remote: "0.6.7.1", current: "0.6.7"))
    }

    func testExtractExpectedSHA256() {
        let sums = """
        aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  LiteBox-v0.6.8-macOS-arm64.dmg
        bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *LiteBox-v0.6.8-macOS-arm64.zip
        cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc  dist/LiteBox-v0.6.8-macOS-x86_64.zip
        """
        XCTAssertEqual(
            UpdateManager.extractExpectedSHA256(from: sums, filename: "LiteBox-v0.6.8-macOS-arm64.zip"),
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        )
        XCTAssertEqual(
            UpdateManager.extractExpectedSHA256(from: sums, filename: "LiteBox-v0.6.8-macOS-x86_64.zip"),
            "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
        )
        XCTAssertNil(
            UpdateManager.extractExpectedSHA256(from: sums, filename: "LiteBox-v0.6.9-macOS-arm64.zip")
        )
    }

    func testStreamingSHA256Hex() throws {
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("litebox-sha-test-\(UUID().uuidString).txt")
        defer { try? FileManager.default.removeItem(at: tmp) }
        try "abc".data(using: .utf8)!.write(to: tmp)
        let hash = try UpdateManager.sha256Hex(of: tmp)
        // Standard NIST SHA-256 test vector for "abc"
        XCTAssertEqual(hash, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    }

    func testDecodeTlsAndRuntimeModels() throws {
        let tlsJSON = """
        {"ok":true,"installed":true,"cert_exists":true,"cert_path":"/Users/test/.litebox/certs/litebox.pem","mkcert_available":false}
        """.data(using: .utf8)!
        let tls = try JSONDecoder().decode(TlsHelperStatus.self, from: tlsJSON)
        XCTAssertTrue(tls.installed)
        XCTAssertTrue(tls.cert_exists)
        XCTAssertFalse(tls.mkcert_available)

        let pgJSON = """
        {"enabled":true,"port":5432,"shared_buffers":"32MB","database":"app","user":"postgres","version":"16","password":"secret"}
        """.data(using: .utf8)!
        let pg = try JSONDecoder().decode(PostgresConfig.self, from: pgJSON)
        XCTAssertEqual(pg.version, "16")
        XCTAssertEqual(pg.password, "secret")
    }

    @MainActor
    func testMenuBarLabelRendererIncludesTextAndTemplateFlag() {
        let img1 = MenuBarLabelRenderer.image(symbol: "shippingbox.fill", text: "15 MB", scale: 2.0)
        XCTAssertNotNil(img1)
        guard let img1 else { return }
        XCTAssertTrue(img1.isTemplate)
        XCTAssertGreaterThan(img1.size.width, img1.size.height)

        let cached = MenuBarLabelRenderer.image(symbol: "shippingbox.fill", text: "15 MB", scale: 2.0)
        XCTAssertTrue(cached === img1)

        let img2 = MenuBarLabelRenderer.image(symbol: "shippingbox", text: "0 MB", scale: 2.0)
        XCTAssertNotNil(img2)
        XCTAssertFalse(img2 === img1)
    }

    func testWindowCloseBehaviorDefaultsAndFallback() {
        let suiteName = "com.abasaran.litebox.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        // Default is hideToMenuBar when menu bar icon is enabled (default true)
        XCTAssertEqual(WindowCloseBehavior.current(defaults: defaults), .hideToMenuBar)
        XCTAssertEqual(WindowCloseBehavior.currentEffective(defaults: defaults), .hideToMenuBar)

        // When menu bar icon is disabled, hideToMenuBar falls back to quitApp to prevent ghost app
        XCTAssertEqual(
            WindowCloseBehavior.effective(behavior: .hideToMenuBar, showMenuBarIcon: false),
            .quitApp
        )
        defaults.set(false, forKey: WindowCloseBehavior.menuBarStorageKey)
        XCTAssertEqual(WindowCloseBehavior.currentEffective(defaults: defaults), .quitApp)

        // Explicit keepInDock and quitApp are preserved regardless of menu bar icon
        XCTAssertEqual(
            WindowCloseBehavior.effective(behavior: .keepInDock, showMenuBarIcon: false),
            .keepInDock
        )
        defaults.set(WindowCloseBehavior.keepInDock.rawValue, forKey: WindowCloseBehavior.storageKey)
        XCTAssertEqual(WindowCloseBehavior.currentEffective(defaults: defaults), .keepInDock)

        // Start in background requires both startInBackground == true and menu bar icon enabled
        XCTAssertFalse(WindowCloseBehavior.shouldStartInBackground(defaults: defaults))
        defaults.set(true, forKey: WindowCloseBehavior.startInBackgroundStorageKey)
        XCTAssertFalse(WindowCloseBehavior.shouldStartInBackground(defaults: defaults)) // menuBar is false
        defaults.set(true, forKey: WindowCloseBehavior.menuBarStorageKey)
        XCTAssertTrue(WindowCloseBehavior.shouldStartInBackground(defaults: defaults))
    }

    func testUpdateAutoPromptRules() {
        let now = Date(timeIntervalSince1970: 1_700_000_000)

        // Fresh version with popup enabled -> should prompt
        XCTAssertTrue(UpdateManager.shouldAutoPrompt(
            version: "0.7.4",
            showPopup: true,
            skippedVersion: "",
            snoozedUntil: nil,
            promptedInSession: nil,
            now: now
        ))

        // Popup disabled -> should not prompt
        XCTAssertFalse(UpdateManager.shouldAutoPrompt(
            version: "0.7.4",
            showPopup: false,
            skippedVersion: "",
            snoozedUntil: nil,
            promptedInSession: nil,
            now: now
        ))

        // Same version skipped -> should not prompt; newer version -> should prompt
        XCTAssertFalse(UpdateManager.shouldAutoPrompt(
            version: "0.7.4",
            showPopup: true,
            skippedVersion: "0.7.4",
            snoozedUntil: nil,
            promptedInSession: nil,
            now: now
        ))
        XCTAssertTrue(UpdateManager.shouldAutoPrompt(
            version: "0.7.5",
            showPopup: true,
            skippedVersion: "0.7.4",
            snoozedUntil: nil,
            promptedInSession: nil,
            now: now
        ))

        // Already prompted in this session -> should not prompt again
        XCTAssertFalse(UpdateManager.shouldAutoPrompt(
            version: "0.7.4",
            showPopup: true,
            skippedVersion: "",
            snoozedUntil: nil,
            promptedInSession: "0.7.4",
            now: now
        ))

        // Active snooze -> should not prompt; expired snooze -> should prompt
        XCTAssertFalse(UpdateManager.shouldAutoPrompt(
            version: "0.7.4",
            showPopup: true,
            skippedVersion: "",
            snoozedUntil: now.addingTimeInterval(3600),
            promptedInSession: nil,
            now: now
        ))
        XCTAssertTrue(UpdateManager.shouldAutoPrompt(
            version: "0.7.4",
            showPopup: true,
            skippedVersion: "",
            snoozedUntil: now.addingTimeInterval(-60),
            promptedInSession: nil,
            now: now
        ))
    }
}
