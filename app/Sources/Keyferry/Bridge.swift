import Foundation

struct BridgeError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

/// Talks to the daemon through the signed `keyferry` binary, one JSON object
/// per line. No reply ever contains a secret value.
actor Bridge {
    private struct Envelope<Payload: Encodable>: Encodable {
        let id: Int
        let request: Payload
    }

    private var process: Process?
    private var input: FileHandle?
    private var waiting: [Int: CheckedContinuation<Data, Error>] = [:]
    private var nextID = 0

    static var binary: URL {
        #if DEBUG
        if let path = ProcessInfo.processInfo.environment["KEYFERRY_BIN"] {
            return URL(filePath: path)
        }
        #endif
        return URL.applicationSupportDirectory.appending(path: "Keyferry/bin/keyferry")
    }

    func send(_ request: some Encodable & Sendable) async throws -> Data {
        let input = try connect()
        nextID += 1
        let id = nextID
        var line = try JSONEncoder().encode(Envelope(id: id, request: request))
        line.append(0x0A)
        return try await withCheckedThrowingContinuation { continuation in
            waiting[id] = continuation
            do {
                try input.write(contentsOf: line)
            } catch {
                finish(id, .failure(BridgeError(message: "Keyferry antwortet nicht.")))
            }
        }
    }

    private func connect() throws -> FileHandle {
        if let input, process?.isRunning == true { return input }
        let process = Process()
        let stdin = Pipe()
        let stdout = Pipe()
        process.executableURL = Self.binary
        process.arguments = ["app-bridge"]
        process.standardInput = stdin
        process.standardOutput = stdout
        process.standardError = FileHandle.nullDevice
        do {
            try process.run()
        } catch {
            throw BridgeError(message: "Keyferry ist nicht installiert.")
        }
        // A closed pipe must surface as an error, not as SIGPIPE.
        _ = fcntl(stdin.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        self.process = process
        input = stdin.fileHandleForWriting
        let output = stdout.fileHandleForReading
        Task.detached { [weak self] in
            do {
                // `lines` would also split at Unicode line separators inside a reply.
                var line = Data()
                for try await byte in output.bytes {
                    if byte == 0x0A {
                        await self?.receive(line)
                        line.removeAll(keepingCapacity: true)
                    } else {
                        line.append(byte)
                    }
                }
            } catch {}
            await self?.disconnected(process)
        }
        return stdin.fileHandleForWriting
    }

    private func receive(_ line: Data) {
        guard let object = try? JSONSerialization.jsonObject(with: line) as? [String: Any],
            let id = object["id"] as? Int
        else {
            // Nobody may wait forever for an answer that cannot be assigned.
            failAll("Unverständliche Antwort.")
            return
        }
        if let message = object["error"] as? String {
            finish(id, .failure(BridgeError(message: message)))
        } else if let reply = object["reply"],
            let data = try? JSONSerialization.data(withJSONObject: reply, options: .fragmentsAllowed)
        {
            finish(id, .success(data))
        } else {
            finish(id, .failure(BridgeError(message: "Unverständliche Antwort.")))
        }
    }

    private func finish(_ id: Int, _ result: Result<Data, Error>) {
        waiting.removeValue(forKey: id)?.resume(with: result)
    }

    private func disconnected(_ ended: Process) {
        guard process === ended else { return }
        process = nil
        input = nil
        failAll("Keyferry antwortet nicht.")
    }

    private func failAll(_ message: String) {
        for id in Array(waiting.keys) { finish(id, .failure(BridgeError(message: message))) }
    }
}
