import Foundation

enum CoreBridgeError: LocalizedError {
    case binaryNotFound
    case commandFailed(String)
    case decodingFailed(String)
    case timedOut(Int)

    var errorDescription: String? {
        switch self {
        case .binaryNotFound:
            return L10n.t(
                "litebox Rust motoru bulunamadı. Lütfen scripts/build-app.sh ile derleyin.",
                en: "litebox Rust engine not found. Please build with scripts/build-app.sh."
            )
        case .commandFailed(let msg):
            return msg
        case .decodingFailed(let msg):
            return L10n.t("Veri çözümlenemedi: \(msg)", en: "Failed to decode response: \(msg)")
        case .timedOut(let seconds):
            return L10n.t(
                "Komut \(seconds) saniye içinde yanıt vermedi ve sonlandırıldı.",
                en: "Command timed out after \(seconds) seconds and was terminated."
            )
        }
    }
}

private final class LockedStreamState: @unchecked Sendable {
    private let lock = NSLock()
    private var allErr = Data()
    private var lineBuf = Data()
    private var didTimeOut = false

    func markTimedOut() {
        lock.lock()
        didTimeOut = true
        lock.unlock()
    }

    var timedOut: Bool {
        lock.lock()
        defer { lock.unlock() }
        return didTimeOut
    }

    func append(_ chunk: Data, onLine: (String) -> Void) {
        lock.lock()
        allErr.append(chunk)
        lineBuf.append(chunk)
        var lines: [String] = []
        while let nl = lineBuf.firstIndex(of: 0x0A) {
            let lineData = lineBuf.prefix(upTo: nl)
            lineBuf.removeSubrange(...nl)
            if let line = String(data: lineData, encoding: .utf8), !line.isEmpty {
                lines.append(line)
            }
        }
        lock.unlock()
        for l in lines {
            onLine(l)
        }
    }

    func finish(remaining: Data, onLine: (String) -> Void) -> Data {
        lock.lock()
        if !remaining.isEmpty {
            allErr.append(remaining)
            lineBuf.append(remaining)
        }
        var trailing: [String] = []
        if !lineBuf.isEmpty, let text = String(data: lineBuf, encoding: .utf8) {
            trailing = text.split(separator: "\n").map(String.init).filter { !$0.isEmpty }
            lineBuf.removeAll()
        }
        let snapshot = allErr
        lock.unlock()
        for l in trailing {
            onLine(l)
        }
        return snapshot
    }
}

final class CoreBridge: Sendable {
    static let shared = CoreBridge()

    func resolveBinaryURL() -> URL? {
        let fm = FileManager.default
        var candidates: [URL] = []

        if let resourceURL = Bundle.main.resourceURL {
            candidates.append(resourceURL.appendingPathComponent("litebox"))
        }
        if let execURL = Bundle.main.executableURL?.deletingLastPathComponent() {
            candidates.append(execURL.appendingPathComponent("litebox"))
            candidates.append(execURL.appendingPathComponent("../Resources/litebox").standardizedFileURL)
        }

        // Dev fallbacks
        let cwd = URL(fileURLWithPath: fm.currentDirectoryPath)
        candidates.append(cwd.appendingPathComponent("core/target/release/litebox"))
        candidates.append(cwd.appendingPathComponent("../core/target/release/litebox").standardizedFileURL)
        candidates.append(URL(fileURLWithPath: "/usr/local/bin/litebox"))
        candidates.append(URL(fileURLWithPath: "/opt/homebrew/bin/litebox"))

        for url in candidates {
            if fm.isExecutableFile(atPath: url.path) {
                return url
            }
        }
        return nil
    }

    func runRaw(
        _ args: [String],
        timeoutSeconds: TimeInterval = 60,
        onStderrLine: (@Sendable (String) -> Void)? = nil
    ) async throws -> Data {
        guard let binary = resolveBinaryURL() else {
            throw CoreBridgeError.binaryNotFound
        }

        return try await Task.detached(priority: .userInitiated) {
            let process = Process()
            process.executableURL = binary
            process.arguments = ["--json"] + args

            var env = ProcessInfo.processInfo.environment
            let existingPath = env["PATH"] ?? "/usr/bin:/bin"
            env["PATH"] = "/opt/homebrew/bin:/usr/local/bin:\(existingPath)"
            process.environment = env

            let outPipe = Pipe()
            let errPipe = Pipe()
            process.standardOutput = outPipe
            process.standardError = errPipe

            let state = LockedStreamState()
            let lineCallback: (String) -> Void = onStderrLine ?? { _ in }

            errPipe.fileHandleForReading.readabilityHandler = { handle in
                let chunk = handle.availableData
                guard !chunk.isEmpty else { return }
                state.append(chunk, onLine: lineCallback)
            }

            let timer = DispatchSource.makeTimerSource(queue: DispatchQueue.global(qos: .utility))
            timer.schedule(deadline: .now() + timeoutSeconds)
            timer.setEventHandler {
                if process.isRunning {
                    state.markTimedOut()
                    process.terminate()
                }
            }
            timer.resume()
            defer { timer.cancel() }

            try process.run()
            let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            timer.cancel()
            errPipe.fileHandleForReading.readabilityHandler = nil

            let remainingErr = errPipe.fileHandleForReading.readDataToEndOfFile()
            let errData = state.finish(remaining: remainingErr, onLine: lineCallback)

            if state.timedOut {
                throw CoreBridgeError.timedOut(Int(timeoutSeconds))
            }

            if process.terminationStatus != 0 {
                if let envErr = try? JSONDecoder().decode(ErrorEnvelope.self, from: outData),
                   let msg = envErr.error {
                    throw CoreBridgeError.commandFailed(msg)
                }
                let stderrText = String(data: errData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                let stdoutText = String(data: outData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                let message = !stderrText.isEmpty ? stderrText : (!stdoutText.isEmpty ? stdoutText : "Komut hata kodu ile sonlandı (\(process.terminationStatus))")
                throw CoreBridgeError.commandFailed(message)
            }

            return outData
        }.value
    }

    private func decodeJSON<T: Decodable>(_ data: Data, as type: T.Type) throws -> T {
        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
            // Fallback: if any child tool leaked lines to stdout, parse the last JSON line
            if let text = String(data: data, encoding: .utf8),
               let lastJsonLine = text.split(separator: "\n").reversed().first(where: { $0.trimmingCharacters(in: .whitespaces).hasPrefix("{") }),
               let lineData = lastJsonLine.data(using: .utf8),
               let decoded = try? JSONDecoder().decode(T.self, from: lineData) {
                return decoded
            }
            let raw = String(data: data, encoding: .utf8) ?? ""
            throw CoreBridgeError.decodingFailed("\(error.localizedDescription) — \(raw.prefix(200))")
        }
    }

    func run<T: Decodable & Sendable>(
        _ args: [String],
        as type: T.Type,
        timeoutSeconds: TimeInterval = 60
    ) async throws -> T {
        let data = try await runRaw(args, timeoutSeconds: timeoutSeconds)
        return try decodeJSON(data, as: type)
    }

    func runStreaming<T: Decodable & Sendable>(
        _ args: [String],
        as type: T.Type,
        timeoutSeconds: TimeInterval = 600,
        onStderrLine: @Sendable @escaping (String) -> Void
    ) async throws -> T {
        let data = try await runRaw(args, timeoutSeconds: timeoutSeconds, onStderrLine: onStderrLine)
        return try decodeJSON(data, as: type)
    }
}
