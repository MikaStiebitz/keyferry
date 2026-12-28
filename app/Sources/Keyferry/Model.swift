import SwiftUI
import Observation

/// Where a secret counts, from harmless to critical.
enum Place: String, Codable, CaseIterable {
    case development, test, staging, production

    var name: String {
        switch self {
        case .development: "Development"
        case .test: "Test"
        case .staging: "Staging"
        case .production: "Production"
        }
    }

    /// What the kind of key or the words in its name already say.
    static func guess(provider: String?, name: String) -> Place? {
        let words = Set((name + "-" + (provider ?? "")).split(separator: "-").map { String($0) })
        if !words.isDisjoint(with: ["prod", "production", "live", "produktion"]) { return .production }
        if !words.isDisjoint(with: ["staging", "stage", "preview"]) { return .staging }
        if !words.isDisjoint(with: ["test", "testing", "sandbox"]) { return .test }
        if !words.isDisjoint(with: ["dev", "development", "local"]) { return .development }
        return nil
    }
}

struct Secret: Decodable, Identifiable, Hashable {
    let id: String
    let name: String
    let provider: String
    let createdAt: Date
    let expiresAt: Date?
    let requestedPermissions: [String: String]
    let resourceOwner: String?
    let note: String?
    let project: String?
    let environment: Place?
    /// The password manager that keeps the value, if it is not in the vault itself.
    let source: String?

    /// Whole calendar days. Negative as soon as the secret has expired.
    var daysLeft: Int? {
        expiresAt.map { $0 <= .now ? -1 : Day.count(from: .now, to: $0) }
    }
    var expiresSoon: Bool { daysLeft.map { $0 <= 14 } ?? false }
}

/// Neighbours in the sidebar: all keys of one provider within a project.
struct Shelf: Identifiable {
    var secrets: [Secret]
    var kind: Provider { secrets[0].kind }
    var id: String { secrets.count == 1 ? secrets[0].id : "\(secrets[0].project ?? "")\t\(kind.family)" }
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
    case status, list, listApprovals, browser, openRequest
    case setBrowser(BrowserChoice.Browser)
    case setFullAuto(Bool)
    case answer(request: String, value: String, file: String)
    case cancelRequest(String)
    case history(limit: Int)
    case detect(value: String)
    case add(name: String, value: String, expiresOn: Date?, note: String, project: String,
        environment: Place?)
    case update(name: String, note: String, project: String, environment: Place?)
    case replace(name: String, value: String, expiresOn: Date?)
    case setExpiry(name: String, expiresOn: Date?)
    case copy(name: String)
    case remove(name: String)
    case forgetApproval(key: String)

    private enum Key: String, CodingKey {
        case type, limit, value, name, note, key, project, environment, browser, file, on, finish
        case requestID = "request_id"
        case expiresOn = "expires_on"
    }

    func encode(to encoder: Encoder) throws {
        var box = encoder.container(keyedBy: Key.self)
        switch self {
        case .status: try box.encode("Status", forKey: .type)
        case .list: try box.encode("List", forKey: .type)
        case .listApprovals: try box.encode("ListApprovals", forKey: .type)
        case .browser: try box.encode("Browser", forKey: .type)
        case .openRequest: try box.encode("OpenRequest", forKey: .type)
        case .setBrowser(let browser):
            try box.encode("SetBrowser", forKey: .type)
            try box.encode(browser, forKey: .browser)
        case .setFullAuto(let on):
            try box.encode("SetFullAuto", forKey: .type)
            try box.encode(on, forKey: .on)
        case .answer(let request, let value, let file):
            try box.encode("Answer", forKey: .type)
            try box.encode(request, forKey: .requestID)
            try box.encode(value, forKey: .value)
            try box.encode(file, forKey: .file)
        case .cancelRequest(let request):
            try box.encode("CancelRequest", forKey: .type)
            try box.encode(request, forKey: .requestID)
        case .history(let limit):
            try box.encode("History", forKey: .type)
            try box.encode(limit, forKey: .limit)
        case .detect(let value):
            try box.encode("Detect", forKey: .type)
            try box.encode(value, forKey: .value)
        case .add(let name, let value, let date, let note, let project, let environment):
            try box.encode("Add", forKey: .type)
            try box.encode(name, forKey: .name)
            try box.encode(value, forKey: .value)
            try box.encodeIfPresent(date.map(Day.code), forKey: .expiresOn)
            try box.encode(note, forKey: .note)
            try box.encode(project, forKey: .project)
            try box.encodeIfPresent(environment, forKey: .environment)
            // An open request with this name waits for this very key.
            try box.encode(true, forKey: .finish)
        case .update(let name, let note, let project, let environment):
            try box.encode("Update", forKey: .type)
            try box.encode(name, forKey: .name)
            try box.encode(note, forKey: .note)
            try box.encode(project, forKey: .project)
            try box.encodeIfPresent(environment, forKey: .environment)
        case .replace(let name, let value, let date):
            try box.encode("Replace", forKey: .type)
            try box.encode(name, forKey: .name)
            try box.encode(value, forKey: .value)
            try box.encodeIfPresent(date.map(Day.code), forKey: .expiresOn)
        case .setExpiry(let name, let date):
            try box.encode("SetExpiry", forKey: .type)
            try box.encode(name, forKey: .name)
            try box.encodeIfPresent(date.map(Day.code), forKey: .expiresOn)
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
    /// What an agent waits for.
    private(set) var request: OpenRequest?
    private(set) var busy = false
    var failure: String?
    var pane: Pane?
    var search = ""
    /// Color of the secret being typed in, once its kind is recognized.
    var draftTint: Color?

    private let bridge = Bridge()
    private var missed = 0

    init() { Task { await refresh() } }

    var sorted: [Secret] {
        // Keys of one service stay together, the harmless ones first.
        secrets.sorted { first, second in
            if first.kind.family != second.kind.family {
                return first.kind.family.localizedStandardCompare(second.kind.family) == .orderedAscending
            }
            let ranks = [first, second].map { $0.environment.flatMap(Place.allCases.firstIndex) ?? -1 }
            if ranks[0] != ranks[1] { return ranks[0] < ranks[1] }
            return first.name.localizedStandardCompare(second.name) == .orderedAscending
        }
    }

    var visible: [Secret] { matching(search) }

    func matching(_ text: String) -> [Secret] {
        sorted.filter {
            text.isEmpty || $0.name.localizedCaseInsensitiveContains(text)
                || $0.kind.name.localizedCaseInsensitiveContains(text)
                || ($0.note ?? "").localizedCaseInsensitiveContains(text)
                || ($0.environment?.name ?? "").localizedCaseInsensitiveContains(text)
                || ($0.project ?? "").localizedCaseInsensitiveContains(text)
        }
    }

    /// The keys of one project. Several keys of one provider share a folder, a single one stands for itself.
    static func shelves(_ secrets: [Secret]) -> [Shelf] {
        var shelves: [Shelf] = []
        for secret in secrets {
            // Unknown keys have nothing in common but being unknown.
            if let last = shelves.last, last.kind.family == secret.kind.family, secret.kind != .other {
                shelves[shelves.count - 1].secrets.append(secret)
            } else {
                shelves.append(Shelf(secrets: [secret]))
            }
        }
        return shelves
    }

    /// Keys in this group serve every project. The service spells it this way.
    static let shared = "Shared"

    /// The shared group comes first, the others by name.
    var projects: [String] {
        Set(secrets.compactMap(\.project)).sorted {
            if ($0 == Self.shared) != ($1 == Self.shared) { return $0 == Self.shared }
            return $0.localizedStandardCompare($1) == .orderedAscending
        }
    }

    /// The groups to choose from: the shared one is always there.
    var choices: [String] { [Self.shared] + projects.filter { $0 != Self.shared } }

    /// Color of what the window currently shows.
    var tint: Color { draftTint ?? selected?.kind.color ?? .accentFill }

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
        struct Open: Decodable { let request: OpenRequest? }
        do {
            async let list: Secrets = ask(.list)
            async let allowed: Approvals = ask(.listApprovals)
            async let recent: History = ask(.history(limit: 300))
            async let open: Open = ask(.openRequest)
            let (newSecrets, newApprovals, newHistory, newOpen) = try await (list, allowed, recent, open)
            if request != newOpen.request { request = newOpen.request }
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

    func add(name: String, value: String, expires: Date?, note: String, project: String, environment: Place?)
        async -> Bool
    {
        let done = await perform(.add(
            name: name, value: value, expiresOn: expires, note: note, project: project, environment: environment))
        if done, let added = secrets.first(where: { $0.name == name }) { pane = .secret(added.id) }
        return done
    }

    func replace(_ secret: Secret, value: String, expires: Date?) async -> Bool {
        await perform(.replace(name: secret.name, value: value, expiresOn: expires))
    }

    func expire(_ secret: Secret, on date: Date?) async {
        _ = await perform(.setExpiry(name: secret.name, expiresOn: date))
    }

    /// Leaves out what stays as it is. An empty text clears it.
    func update(_ secret: Secret, note: String? = nil, project: String? = nil, environment: Place?? = nil)
        async
    {
        _ = await perform(.update(
            name: secret.name, note: note ?? secret.note ?? "", project: project ?? secret.project ?? "",
            environment: environment ?? secret.environment))
    }

    func rename(project: String, to name: String) async {
        for secret in secrets where secret.project == project { await update(secret, project: name) }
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

    func browser() async throws -> BrowserChoice { try await ask(.browser) }
    func use(_ browser: BrowserChoice.Browser) async throws -> BrowserChoice { try await ask(.setBrowser(browser)) }

    func fullAuto(_ on: Bool) async throws -> BrowserChoice { try await ask(.setFullAuto(on)) }

    func answer(_ request: OpenRequest, value: String, file: String) async {
        _ = await perform(.answer(request: request.requestId, value: value, file: file))
    }
    func cancel(_ request: OpenRequest) async { _ = await perform(.cancelRequest(request.requestId)) }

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
