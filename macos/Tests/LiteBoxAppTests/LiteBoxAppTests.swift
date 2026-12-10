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
}
