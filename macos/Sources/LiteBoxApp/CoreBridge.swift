import Foundation

enum CoreBridgeError: LocalizedError {
    case binaryNotFound
    case commandFailed(String)
    case decodingFailed(String)

    var errorDescription: String? {
        switch self {
        case .binaryNotFound:
            return "litebox Rust motoru bulunamadı. Lütfen scripts/build-app.sh ile derleyin."
        case .commandFailed(let msg):
            return msg
        case .decodingFailed(let msg):
            return "Veri çözümlenemedi: \(msg)"
        }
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

    func runRaw(_ args: [String]) async throws -> Data {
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

            try process.run()
            let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
            let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()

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

    func run<T: Decodable & Sendable>(_ args: [String], as type: T.Type) async throws -> T {
        let data = try await runRaw(args)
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

    func runStreaming<T: Decodable & Sendable>(
        _ args: [String],
        as type: T.Type,
        onStderrLine: @Sendable @escaping (String) -> Void
    ) async throws -> T {
        guard let binary = resolveBinaryURL() else {
            throw CoreBridgeError.binaryNotFound
        }

        let data: Data = try await Task.detached(priority: .userInitiated) {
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

            let errLock = NSLock()
            var errBuffer = Data()
            var allErrData = Data()

            errPipe.fileHandleForReading.readabilityHandler = { handle in
                let chunk = handle.availableData
                guard !chunk.isEmpty else { return }
                errLock.lock()
                allErrData.append(chunk)
                errBuffer.append(chunk)
                while let nl = errBuffer.firstIndex(of: 0x0A) {
                    let lineData = errBuffer.prefix(upTo: nl)
                    errBuffer.removeSubrange(...nl)
                    if let line = String(data: lineData, encoding: .utf8), !line.isEmpty {
                        onStderrLine(line)
                    }
                }
                errLock.unlock()
            }

            try process.run()
            let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            errPipe.fileHandleForReading.readabilityHandler = nil

            errLock.lock()
            let remaining = errPipe.fileHandleForReading.readDataToEndOfFile()
            if !remaining.isEmpty {
                allErrData.append(remaining)
                errBuffer.append(remaining)
            }
            if !errBuffer.isEmpty, let line = String(data: errBuffer, encoding: .utf8) {
                for l in line.split(separator: "\n") where !l.isEmpty {
                    onStderrLine(String(l))
                }
            }
            let finalErrData = allErrData
            errLock.unlock()

            if process.terminationStatus != 0 {
                if let envErr = try? JSONDecoder().decode(ErrorEnvelope.self, from: outData),
                   let msg = envErr.error {
                    throw CoreBridgeError.commandFailed(msg)
                }
                let stderrText = String(data: finalErrData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                let stdoutText = String(data: outData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                let message = !stderrText.isEmpty ? stderrText : (!stdoutText.isEmpty ? stdoutText : "Komut hata kodu ile sonlandı (\(process.terminationStatus))")
                throw CoreBridgeError.commandFailed(message)
            }

            return outData
        }.value

        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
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
}
