import AppKit
import Observation

struct Secret: Decodable, Identifiable, Hashable {
    let id: String
    let name: String
    let provider: String
    let createdAt: Date
    let expiresAt: Date?
    let requestedPermissions: [String: String]
    let resourceOwner: String?
    let note: String?

    var daysLeft: Int? {
        expiresAt.map { Int(($0.timeIntervalSinceNow / 86_400).rounded(.up)) }
    }
}

struct Approval: Decodable, Identifiable, Hashable {
    let key: String
    let argv: [String]
    let cwd: String
    let secretIds: [String]
    let createdAt: Date
    var id: String { key }
}

struct Activity: Decodable, Identifiable, Hashable {
    let time: Date
    let event: String
    let secretNames: [String]
    let programPath: String?
    let exitCode: Int?
    let id = UUID()
    private enum CodingKeys: CodingKey { case time, event, secretNames, programPath, exitCode }
}

enum Request: Encodable, Sendable {
    case status, list, listApprovals
    case history(limit: Int)
    case detect(value: String)
    case add(name: String, value: String, expiresInDays: Int?, note: String)
    case replace(name: String, value: String, expiresInDays: Int?)
    case copy(name: String)
    case remove(name: String)
    case forgetApproval(key: String)

    private enum Key: String, CodingKey {
        case type, limit, value, name, note, key
        case expiresInDays = "expires_in_days"
    }

    func encode(to encoder: Encoder) throws {
        var box = encoder.container(keyedBy: Key.self)
        switch self {
        case .status: try box.encode("Status", forKey: .type)
        case .list: try box.encode("List", forKey: .type)
        case .listApprovals: try box.encode("ListApprovals", forKey: .type)
        case .history(let limit):
            try box.encode("History", forKey: .type)
            try box.encode(limit, forKey: .limit)
        case .detect(let value):
            try box.encode("Detect", forKey: .type)
            try box.encode(value, forKey: .value)
        case .add(let name, let value, let days, let note):
            try box.encode("Add", forKey: .type)
            try box.encode(name, forKey: .name)
            try box.encode(value, forKey: .value)
            try box.encodeIfPresent(days, forKey: .expiresInDays)
            try box.encode(note, forKey: .note)
        case .replace(let name, let value, let days):
            try box.encode("Replace", forKey: .type)
            try box.encode(name, forKey: .name)
            try box.encode(value, forKey: .value)
            try box.encodeIfPresent(days, forKey: .expiresInDays)
        case .copy(let name):
            try box.encode("Copy", forKey: .type)
            try box.encode(name, forKey: .name)
        case .remove(let name):
            try box.encode("Remove", forKey: .type)
            try box.encode(name, forKey: .name)
        case .forgetApproval(let key):
            try box.encode("ForgetApproval", forKey: .type)
            try box.encode(key, forKey: .key)
        }
    }
}

struct Copied: Equatable {
    let name: String
    let start: Date
    let end: Date
}

@MainActor @Observable
final class VaultModel {
    enum Phase: Equatable { case loading, ready, offline, broken(String) }
    enum Pane: Hashable { case secret(String), new }

    private(set) var phase = Phase.loading
    private(set) var secrets: [Secret] = []
    private(set) var approvals: [Approval] = []
    private(set) var history: [Activity] = []
    private(set) var copied: Copied?
    private(set) var busy = false
    var failure: String?
    var pane: Pane?
    var search = ""

    private let bridge = Bridge()
    private var missed = 0

    init() {
        // Keeps the menu bar list current while the window is closed.
        NotificationCenter.default.addObserver(
            forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main
        ) { [weak self] _ in
            Task { @MainActor in await self?.refresh() }
        }
        Task { await refresh() }
    }

    var sorted: [Secret] {
        secrets.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    var visible: [Secret] {
        sorted.filter {
            search.isEmpty || $0.name.localizedCaseInsensitiveContains(search)
                || $0.providerName.localizedCaseInsensitiveContains(search)
                || ($0.note ?? "").localizedCaseInsensitiveContains(search)
        }
    }

    var selected: Secret? {
        guard case .secret(let id) = pane else { return nil }
        return secrets.first { $0.id == id }
    }

    func approvals(for secret: Secret) -> [Approval] {
        approvals.filter { $0.secretIds.contains(secret.id) }.sorted { $0.createdAt > $1.createdAt }
    }

    func runs(of secret: Secret) -> [Activity] {
        history.filter { $0.event == "run" && $0.secretNames.contains(secret.name) && $0.time >= secret.createdAt }
    }

    func refresh() async {
        struct Secrets: Decodable { let secrets: [Secret] }
        struct Approvals: Decodable { let approvals: [Approval] }
        struct History: Decodable { let history: [Activity] }
        do {
            async let list: Secrets = ask(.list)
            async let allowed: Approvals = ask(.listApprovals)
            async let recent: History = ask(.history(limit: 300))
            let (newSecrets, newApprovals, newHistory) = try await (list, allowed, recent)
            if secrets != newSecrets.secrets { secrets = newSecrets.secrets }
            if approvals != newApprovals.approvals { approvals = newApprovals.approvals }
            if history.map(\.time) != newHistory.history.map(\.time) { history = newHistory.history }
            phase = .ready
            missed = 0
            if case .secret(let id) = pane, !secrets.contains(where: { $0.id == id }) { pane = nil }
            if pane == nil { pane = visible.first.map { .secret($0.id) } }
        } catch {
            // One hiccup must not throw away what the user is typing.
            missed += 1
            if phase == .ready && missed < 2 { return }
            let running = (try? await bridge.send(Request.status)) != nil
            phase = running ? .broken(error.localizedDescription) : .offline
        }
    }

    func detect(_ value: String) async -> String? {
        struct Detected: Decodable { let provider: String? }
        let reply: Detected? = try? await ask(.detect(value: value))
        return reply?.provider
    }

    func add(name: String, value: String, days: Int?, note: String) async -> Bool {
        let done = await perform(.add(name: name, value: value, expiresInDays: days, note: note))
        if done, let added = secrets.first(where: { $0.name == name }) { pane = .secret(added.id) }
        return done
    }

    func replace(_ secret: Secret, value: String, days: Int?) async -> Bool {
        await perform(.replace(name: secret.name, value: value, expiresInDays: days))
    }

    func remove(_ secret: Secret) async { _ = await perform(.remove(name: secret.name)) }
    func forget(_ approval: Approval) async { _ = await perform(.forgetApproval(key: approval.key)) }

    func copy(_ secret: Secret) async {
        struct Reply: Decodable { let clearsInSecs: Double }
        guard !busy else { return }
        busy = true
        defer { busy = false }
        do {
            let reply: Reply = try await ask(.copy(name: secret.name))
            let now = Date.now
            let state = Copied(name: secret.name, start: now, end: now + reply.clearsInSecs)
            copied = state
            Task {
                try? await Task.sleep(for: .seconds(reply.clearsInSecs))
                if copied == state { copied = nil }
            }
        } catch {
            failure = error.localizedDescription
        }
    }

    func startDaemon() async {
        phase = .loading
        let launch = Process()
        launch.executableURL = URL(filePath: "/bin/launchctl")
        launch.arguments = ["kickstart", "-k", "gui/\(getuid())/dev.keyferry.daemon"]
        try? launch.run()
        try? await Task.sleep(for: .seconds(1))
        await refresh()
    }

    private func perform(_ request: Request) async -> Bool {
        guard !busy else { return false }
        busy = true
        defer { busy = false }
        do {
            _ = try await bridge.send(request)
            await refresh()
            return true
        } catch {
            failure = error.localizedDescription
            return false
        }
    }

    private func ask<Reply: Decodable>(_ request: Request) async throws -> Reply {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        decoder.dateDecodingStrategy = .iso8601
        return try decoder.decode(Reply.self, from: await bridge.send(request))
    }
}
