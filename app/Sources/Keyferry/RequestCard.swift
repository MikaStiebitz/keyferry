import SwiftUI

/// What an agent has asked for and the user has not delivered yet.
struct OpenRequest: Decodable, Equatable {
    let requestId: String
    let name: String
    let url: URL
    /// Label and value of the fields that nobody fills in for the user.
    let enterByHand: [String: String]?
    let inDefaultBrowser: Bool
    /// The same, but in Chrome, because the user has chosen it.
    let inChrome: Bool
}

/// Shows the open request with everything the user needs to finish it.
struct RequestCard: View {
    let request: OpenRequest
    var compact = false
    @Environment(VaultModel.self) private var model
    @State private var copied: String?

    private static let limit = 64 * 1024

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text("Your agent is waiting for “\(request.name)”").font(.headline)
                    .accessibilityAddTraits(.isHeader)
                Text(
                    request.inDefaultBrowser
                        ? "Create the key on \(host) and copy it there. Keyferry then asks whether to save it."
                        : "Create the key on \(host), in the Chrome window that Keyferry opened.")
                    .font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !compact, let fields = request.enterByHand {
                Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 6) {
                    ForEach(fields.sorted { $0.key < $1.key }, id: \.key) { label, value in
                        GridRow {
                            Text(label).foregroundStyle(.secondary)
                            Text(value).textSelection(.enabled)
                            Button("Copy \(label)", systemImage: copied == label ? "checkmark" : "doc.on.doc") {
                                copy(value, label)
                            }
                            .labelStyle(.iconOnly).buttonStyle(.plain).foregroundStyle(.secondary)
                            .help("Copy")
                        }
                    }
                }
            }
            Flow(spacing: 8) {
                if request.inDefaultBrowser {
                    Button("Open Page", action: openPage)
                }
                if !compact { Button("Choose Key File …", action: chooseFile) }
                Button("Cancel Request") { Task { await model.cancel(request) } }
            }
            .buttonStyle(QuietButtonStyle())
        }
        .padding(compact ? 14 : 18)
        .frame(maxWidth: .infinity, alignment: .leading)
        .pane()
    }

    private var host: String { request.url.host() ?? "the website" }

    private func openPage() {
        guard request.inChrome else { return _ = NSWorkspace.shared.open(request.url) }
        NSWorkspace.shared.open(
            [request.url], withApplicationAt: Installer.chromeURL,
            configuration: NSWorkspace.OpenConfiguration())
    }

    /// Marked, so that Keyferry does not take it for the new key.
    private func copy(_ value: String, _ label: String) {
        let board = NSPasteboard.general
        board.clearContents()
        board.setString("", forType: .init("org.nspasteboard.ConcealedType"))
        board.setString(value, forType: .string)
        copied = label
    }

    /// For services that hand out the key as a download.
    private func chooseFile() {
        let panel = NSOpenPanel()
        panel.message = "Choose the key file you downloaded"
        panel.directoryURL = .downloadsDirectory
        guard panel.runModal() == .OK, let file = panel.url else { return }
        guard let size = try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= Self.limit,
            let text = try? String(contentsOf: file, encoding: .utf8)
        else {
            model.failure = "This is not a key file. It must be text of at most 64 KiB."
            return
        }
        Task { await model.answer(request, value: text, file: file.lastPathComponent) }
    }
}
