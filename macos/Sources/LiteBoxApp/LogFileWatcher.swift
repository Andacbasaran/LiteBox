import Foundation
import Dispatch

/// Real-time log directory/file watcher powered by macOS kqueue (`DispatchSourceFileSystemObject`).
/// Eliminates periodic `litebox logs` process polling when live log tailing is enabled.
final class LogFileWatcher {
    private var sources: [DispatchSourceFileSystemObject] = []
    private var debounceWorkItem: DispatchWorkItem?
    private let queue = DispatchQueue(label: "com.abasaran.litebox.logwatcher", qos: .utility)

    func watch(projectId: String, service: String, onChange: @escaping @Sendable () -> Void) {
        stop()
        let logsDir = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".litebox/projects/\(projectId)/logs")

        var paths: [String] = [logsDir.path]
        if service == "all" {
            for svc in ["php", "mysql", "postgres", "redis", "mailpit", "phpmyadmin"] {
                let p = logsDir.appendingPathComponent("\(svc).log").path
                if FileManager.default.fileExists(atPath: p) {
                    paths.append(p)
                }
            }
        } else {
            let fileKey: String
            if service.hasPrefix("worker:") {
                let raw = String(service.dropFirst("worker:".count))
                let slug = raw.lowercased().map { ch -> Character in
                    ch.isASCII && (ch.isLetter || ch.isNumber) ? ch : "_"
                }
                fileKey = "worker_\(String(slug))"
            } else {
                fileKey = service
            }
            let p = logsDir.appendingPathComponent("\(fileKey).log").path
            if FileManager.default.fileExists(atPath: p) {
                paths.append(p)
            }
        }

        for path in paths {
            let fd = open(path, O_EVTONLY)
            guard fd >= 0 else { continue }
            let source = DispatchSource.makeFileSystemObjectSource(
                fileDescriptor: fd,
                eventMask: [.write, .extend, .rename, .delete, .attrib],
                queue: queue
            )
            source.setEventHandler { [weak self] in
                guard let self else { return }
                self.debounceWorkItem?.cancel()
                let work = DispatchWorkItem { onChange() }
                self.debounceWorkItem = work
                self.queue.asyncAfter(deadline: .now() + 0.25, execute: work)
            }
            source.setCancelHandler {
                close(fd)
            }
            source.resume()
            sources.append(source)
        }
    }

    func stop() {
        debounceWorkItem?.cancel()
        debounceWorkItem = nil
        for source in sources {
            source.cancel()
        }
        sources.removeAll()
    }

    deinit {
        stop()
    }
}
