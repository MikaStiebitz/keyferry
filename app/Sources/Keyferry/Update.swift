import CryptoKit
import Security
import SwiftUI
import UserNotifications

struct Release: Equatable {
    let version: String
    /// What changed since the installed version, newest first.
    let changes: [String]
    let download: URL
    let digest: String
    var notes: URL { URL(string: "https://github.com/MikaStiebitz/keyferry/releases/tag/v\(version)")! }
}

/// Looks for a newer version by itself and says so. Nothing is loaded or installed without a click.
@MainActor @Observable final class Updater {
    nonisolated static let key = "updates"
    static let shared = Updater()
    private nonisolated static let page = "https://github.com/MikaStiebitz/keyferry/releases"

    private(set) var release: Release?
    private(set) var working = false
    private var running: Task<Bool, Never>?
    var checking: Bool { running != nil }
    private(set) var note: String?
    /// When GitHub last answered.
    private(set) var checked: Date?
    var problem: String?
    private let notice = UpdateNotice()

    private var wanted: Bool { UserDefaults.standard.object(forKey: Self.key) as? Bool ?? true }

    /// Runs as long as the app does, also without a window. The clock goes on while the
    /// Mac sleeps, so what was due in the meantime happens right after waking up.
    private init() {
        notice.listen()
        Task {
            while true {
                let reached = wanted ? await check() : true
                if wanted, let release { await notice.show(release) }
                try? await Task.sleep(for: reached ? .seconds(6 * 60 * 60) : .seconds(15 * 60))
            }
        }
    }

    /// Somebody opened the app, so it should know what is new.
    func look() async {
        if wanted, checked.map({ $0.timeIntervalSinceNow < -60 * 60 }) ?? true { await check() }
    }

    /// Returns whether GitHub answered. Who asks while it is being asked gets the same answer.
    @discardableResult func check() async -> Bool {
        if let running { return await running.value }
        guard !working else { return true }
        let task = Task { await ask() }
        running = task
        defer { running = nil }
        return await task.value
    }

    private func ask() async -> Bool {
        do {
            release = try await Self.latest()
            note = release == nil ? "Keyferry is up to date." : nil
            checked = .now
            return true
        } catch {
            note = "GitHub cannot be reached."
            return false
        }
    }

    func install() async {
        guard let release, !working else { return }
        (working, problem) = (true, nil)
        do {
            let app = try await Self.fetch(release)
            // Closes this copy and opens the new one when it succeeds.
            problem = await Installer.run(app.appending(path: "Contents/Resources/Setup/keyferry"))
            try? FileManager.default.removeItem(at: app.deletingLastPathComponent())
            if problem == nil { NSApp.terminate(nil) }
        } catch {
            problem = error.localizedDescription
        }
        working = false
    }

    // MARK: - GitHub

    private struct Entry: Decodable {
        struct Asset: Decodable {
            let name: String
            let digest: String?
            let browser_download_url: URL
        }
        let tag_name: String
        let body: String?
        let draft: Bool
        let prerelease: Bool
        let assets: [Asset]
        var version: String { tag_name.hasPrefix("v") ? String(tag_name.dropFirst()) : tag_name }
    }

    private nonisolated static func latest() async throws -> Release? {
        var source = URL(string: "https://api.github.com/repos/MikaStiebitz/keyferry/releases?per_page=20")!
        #if DEBUG
        if let test = ProcessInfo.processInfo.environment["KEYFERRY_RELEASES"] { source = URL(filePath: test) }
        #endif
        var request = URLRequest(url: source, cachePolicy: .reloadIgnoringLocalCacheData)
        request.setValue("Keyferry", forHTTPHeaderField: "User-Agent")
        let (data, response) = try await URLSession.shared.data(for: request)
        if let status = (response as? HTTPURLResponse)?.statusCode, status != 200 { throw URLError(.badServerResponse) }
        let own = Installer.version(of: .main) ?? "0"
        let newer = try JSONDecoder().decode([Entry].self, from: data)
            .filter { !$0.draft && !$0.prerelease && Installer.newer($0.version, than: own) }
            .sorted { Installer.newer($0.version, than: $1.version) }
        guard let first = newer.first,
            let asset = first.assets.first(where: { $0.name == "Keyferry.zip" }),
            asset.browser_download_url.absoluteString.hasPrefix(page + "/download/"),
            let digest = asset.digest, digest.hasPrefix("sha256:")
        else { return nil }
        let changes = newer.flatMap { entry in
            (entry.body ?? "").split(whereSeparator: \.isNewline)
                .filter { $0.hasPrefix("- ") || $0.hasPrefix("* ") }
                .map { $0.dropFirst(2).trimmingCharacters(in: .whitespaces) }
        }
        return Release(
            version: first.version, changes: changes, download: asset.browser_download_url,
            digest: String(digest.dropFirst("sha256:".count)))
    }

    /// Downloads and unpacks the app, and accepts it only from the same developer.
    private nonisolated static func fetch(_ release: Release) async throws -> URL {
        let (file, response) = try await URLSession.shared.download(from: release.download)
        defer { try? FileManager.default.removeItem(at: file) }
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw BridgeError(message: "The download did not work. Try again later.") }
        let sum = SHA256.hash(data: try Data(contentsOf: file)).map { String(format: "%02x", $0) }.joined()
        guard sum == release.digest else { throw BridgeError(message: "The download is damaged. Try again later.") }
        let folder = FileManager.default.temporaryDirectory.appending(path: "keyferry-\(UUID().uuidString)")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
            let unpack = Process()
            unpack.executableURL = URL(filePath: "/usr/bin/ditto")
            unpack.arguments = ["-x", "-k", file.path, folder.path]
            try unpack.run()
            unpack.waitUntilExit()
            let app = folder.appending(path: "Keyferry.app")
            guard unpack.terminationStatus == 0, trusted(app), Installer.version(of: Bundle(url: app)) == release.version
            else { throw BridgeError(message: "The download is not signed by the developer of Keyferry. Nothing was installed.") }
            return app
        } catch {
            try? FileManager.default.removeItem(at: folder)
            throw error
        }
    }

    private nonisolated static func trusted(_ app: URL) -> Bool {
        var code: SecStaticCode?
        var requirement: SecRequirement?
        // A copy built without a certificate knows no developer, so any Developer ID has to do.
        let signer = team.map { "certificate leaf[subject.OU] = \"\($0)\"" }
            ?? "certificate leaf[field.1.2.840.113635.100.6.1.13]"
        let rule = "anchor apple generic and identifier \"dev.keyferry.app\" and \(signer)"
        guard SecStaticCodeCreateWithPath(app as CFURL, [], &code) == errSecSuccess, let code,
            SecRequirementCreateWithString(rule as CFString, [], &requirement) == errSecSuccess, let requirement
        else { return false }
        let flags = SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSStrictValidate | kSecCSCheckNestedCode)
        return SecStaticCodeCheckValidity(code, flags, requirement) == errSecSuccess
    }

    /// The developer who signed this running copy.
    private nonisolated static var team: String? {
        var own: SecCode?
        var code: SecStaticCode?
        var details: CFDictionary?
        guard SecCodeCopySelf([], &own) == errSecSuccess, let own,
            SecCodeCopyStaticCode(own, [], &code) == errSecSuccess, let code,
            SecCodeCopySigningInformation(code, SecCSFlags(rawValue: kSecCSSigningInformation), &details) == errSecSuccess
        else { return nil }
        return (details as? [String: Any])?[kSecCodeInfoTeamIdentifier as String] as? String
    }
}

/// A notification from macOS, once for each version. macOS asks for permission when
/// the first one is due. Without it, the app and the menu bar still show the update.
@MainActor private final class UpdateNotice: NSObject, UNUserNotificationCenterDelegate {
    private static let shown = "updateShown"
    private nonisolated static let install = "install"
    /// A bare program, as in development, has no notifications.
    private let center = Bundle.main.bundleIdentifier == nil ? nil : UNUserNotificationCenter.current()

    func listen() {
        guard let center else { return }
        center.delegate = self
        let button = UNNotificationAction(identifier: Self.install, title: "Update and Restart", options: .foreground)
        center.setNotificationCategories([
            UNNotificationCategory(identifier: Updater.key, actions: [button], intentIdentifiers: [])
        ])
    }

    func show(_ release: Release) async {
        // Whoever has the app in front of them sees it there.
        guard let center, !NSApp.isActive, UserDefaults.standard.string(forKey: Self.shown) != release.version,
            (try? await center.requestAuthorization(options: .alert)) == true
        else { return }
        let content = UNMutableNotificationContent()
        content.title = "Keyferry \(release.version) is here"
        content.body = "One click updates and restarts Keyferry. Your keys and approvals stay as they are."
        content.categoryIdentifier = Updater.key
        do {
            try await center.add(UNNotificationRequest(identifier: Updater.key, content: content, trigger: nil))
            UserDefaults.standard.set(release.version, forKey: Self.shown)
        } catch {}
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler done: @escaping () -> Void
    ) {
        let install = response.actionIdentifier == Self.install
        done()
        Task { @MainActor in
            // Opening an app that runs already brings back its window.
            _ = try? await NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: .init())
            if Updater.shared.release == nil { await Updater.shared.check() }
            if install { await Updater.shared.install() }
        }
    }
}

/// Appears at the top right only when there is something new.
struct UpdateButton: View {
    @Environment(Updater.self) private var updater
    @State private var open = false

    var body: some View {
        if let release = updater.release {
            Button("Update", systemImage: "arrow.down.circle") { open = true }
                .labelStyle(.titleAndIcon)
                .buttonStyle(.glassProminent).tint(.accentFill)
                .help("Keyferry \(release.version) is available")
                .popover(isPresented: $open, arrowEdge: .bottom) { UpdateNews(release: release) }
        }
    }
}

/// The same for the menu bar and the locked window, which have no toolbar.
struct UpdateCard: View {
    @Environment(Updater.self) private var updater

    var body: some View {
        if let release = updater.release {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Keyferry \(release.version) is here").font(.headline)
                        Link("What’s new", destination: release.notes).font(.callout)
                    }
                    Spacer(minLength: 0)
                    if updater.working { ProgressView().controlSize(.small) }
                    Button(updater.working ? "Updating …" : "Update") { Task { await updater.install() } }
                        .buttonStyle(.glassProminent).tint(.accentFill)
                        .disabled(updater.working)
                        .help("Installs the new version and restarts Keyferry")
                }
                if let problem = updater.problem {
                    Label(problem, systemImage: "exclamationmark.circle").font(.callout).foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if updater.working { PasswordHint().font(.callout).foregroundStyle(.secondary) }
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .pane()
        }
    }
}

private struct UpdateNews: View {
    @Environment(Updater.self) private var updater
    let release: Release

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 3) {
                Text("Keyferry \(release.version)").font(.title3.weight(.semibold))
                Text("You have \(Installer.version(of: .main) ?? "an older version").").foregroundStyle(.secondary)
            }
            if !release.changes.isEmpty {
                ScrollView {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(Array(release.changes.enumerated()), id: \.offset) { _, change in
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text("•").foregroundStyle(.secondary).accessibilityHidden(true)
                                Text(Self.styled(change)).fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(maxHeight: 260)
                .fixedSize(horizontal: false, vertical: true)
            }
            if let problem = updater.problem {
                Label(problem, systemImage: "exclamationmark.circle").foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 10) {
                Button { Task { await updater.install() } } label: {
                    Text(updater.working ? "Updating …" : "Update and restart").padding(.horizontal, 6)
                }
                .buttonStyle(.glassProminent).tint(.accentFill)
                .keyboardShortcut(.defaultAction)
                .disabled(updater.working)
                if updater.working { ProgressView().controlSize(.small) }
            }
            .controlSize(.large)
            Group {
                if updater.working { PasswordHint() }
                Text("Your keys and approvals stay as they are.")
            }
            .font(.callout).foregroundStyle(.secondary)
        }
        .padding(20)
        .frame(width: 340)
    }

    private static func styled(_ text: String) -> AttributedString {
        (try? AttributedString(markdown: text)) ?? AttributedString(text)
    }
}
