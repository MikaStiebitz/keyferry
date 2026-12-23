import SwiftUI

/// The downloaded app brings the background service, the Chrome extension and the skill along.
enum Installer {
    static let setup = Bundle.main.resourceURL?.appending(path: "Setup/keyferry")
    static let update = FileManager.default.isExecutableFile(atPath: Bridge.binary.path)
    static let chrome = FileManager.default.fileExists(atPath: "/Applications/Google Chrome.app")

    /// Whether this copy still has to be installed, or is newer than the installed one.
    static let offered: Bool = {
        #if DEBUG
        if let wanted = ProcessInfo.processInfo.environment["KEYFERRY_INSTALL"] { return wanted == "1" }
        #endif
        guard let setup, FileManager.default.isExecutableFile(atPath: setup.path) else { return false }
        // The service counts, not the app: whoever drags a new app over the old one still runs the old service.
        guard update, let installed = serviceVersion() else { return true }
        guard let own = version(of: .main) else { return false }
        return newer(own, than: installed)
    }()

    static func version(of bundle: Bundle?) -> String? {
        bundle?.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
    }

    static func newer(_ one: String, than other: String) -> Bool {
        one.compare(other, options: .numeric) == .orderedDescending
    }

    private static func serviceVersion() -> String? {
        let process = Process()
        let output = Pipe()
        process.executableURL = Bridge.binary
        process.arguments = ["--version"]
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        guard (try? process.run()) != nil else { return nil }
        let text = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        return text.split(whereSeparator: \.isWhitespace).last.map(String.init)
    }

    /// Returns what went wrong, or nothing.
    static func run(_ setup: URL? = setup) async -> String? {
        guard let setup else { return "The download is incomplete." }
        return await Task.detached {
            let process = Process()
            let errors = Pipe()
            process.executableURL = setup
            process.arguments = ["setup", "--allow-adhoc"]
            process.standardInput = FileHandle.nullDevice
            process.standardOutput = FileHandle.nullDevice
            process.standardError = errors
            do { try process.run() } catch { return error.localizedDescription }
            let text = String(decoding: errors.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            process.waitUntilExit()
            if process.terminationStatus == 0 { return nil }
            return text.isEmpty ? "The installation did not finish." : text.trimmingCharacters(in: .whitespacesAndNewlines)
        }.value
    }
}

/// Appears when an installation takes longer than usual: then macOS is most likely asking.
struct PasswordHint: View {
    @State private var visible = false

    var body: some View {
        Group {
            if visible {
                Text("macOS may ask for your Mac password once, so the new version can open your vault. Choose “Always Allow”.")
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .task {
            try? await Task.sleep(for: .seconds(4))
            visible = !Task.isCancelled
        }
    }
}

struct InstallView: View {
    @State private var working = false
    @State private var problem: String?

    var body: some View {
        VStack(spacing: 0) {
            AppIcon()
            Text(Installer.update ? "Update Keyferry" : "Install Keyferry")
                .font(.system(size: 26, weight: .semibold, design: .rounded)).padding(.top, 20)
            Text(
                Installer.update
                    ? "Your keys and approvals stay as they are."
                    : "This starts the background service and sets up Claude Code and Codex, whichever you use.")
                .foregroundStyle(.secondary).padding(.top, 6)
            Button(action: install) {
                Text(working ? "Installing …" : Installer.update ? "Update" : "Install").padding(.horizontal, 14)
            }
            .buttonStyle(.glassProminent).tint(.accentFill).controlSize(.extraLarge)
            .keyboardShortcut(.defaultAction)
            .disabled(working)
            .padding(.top, 26)
            Group {
                if working {
                    PasswordHint()
                } else if let problem {
                    Label(problem, systemImage: "exclamationmark.circle").foregroundStyle(.red).textSelection(.enabled)
                } else if !Installer.chrome {
                    Text("Google Chrome is missing. You need it so your agent can request keys.")
                } else {
                    Text("Your agents also get a rule to use Keyferry for every key, in all projects.")
                }
            }
            .font(.callout).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true).padding(.top, 22)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: 460)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .toolbar(removing: .title)
    }

    private func install() {
        working = true
        problem = nil
        Task {
            problem = await Installer.run()
            working = false
            // The setup has opened the installed copy.
            if problem == nil { NSApp.terminate(nil) }
        }
    }
}
