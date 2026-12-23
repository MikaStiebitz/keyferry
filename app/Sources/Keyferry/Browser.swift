import SwiftUI

/// Which Chrome requests open in.
struct BrowserChoice: Decodable, Equatable {
    enum Everyday: String, Decodable { case off, waiting, ready }

    let everyday: Everyday
    /// The folder of the extension, for adding it by hand.
    let `extension`: String
    /// Opening it in Chrome makes the extension say hello.
    let page: String
}

/// Chrome lets nobody but the user add an extension that is not from its store.
/// So this part of the settings leads through the one time it takes.
struct BrowserSettings: View {
    @Environment(VaultModel.self) private var model
    @State private var choice: BrowserChoice?
    @State private var failure: String?

    private static let chrome = URL(filePath: "/Applications/Google Chrome.app")

    var body: some View {
        Section {
            Toggle(isOn: Binding(get: { (choice?.everyday ?? .off) != .off }, set: set)) {
                Text("Use my everyday Chrome")
                Text("You are already signed in there. Otherwise Keyferry opens a Chrome of its own, and you sign in once per service.")
            }
            .disabled(choice == nil)
            if choice?.everyday == .waiting { steps }
            if choice?.everyday == .ready {
                Label("Connected", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
            }
            if let failure { Text(failure).foregroundStyle(.red) }
        } footer: {
            Text("While a page shows a new key, other extensions and AI agents that control the same Chrome can see it too. Keyferry's own Chrome has none of them.")
                .font(.callout).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(choice?.everyday == .waiting ? 1 : 5))
            }
        }
    }

    private var steps: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Add the extension to Chrome, just this once:").fontWeight(.medium)
            step(1, "Open Chrome's extensions page and turn on “Developer mode” at the top right. Leave it on, or Chrome turns the extension off.") {
                Button("Open Page") { open("chrome://extensions/") }
            }
            step(2, "Drag the folder “extension” from the Finder onto that page.") {
                Button("Show Folder") { showFolder() }
            }
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Waiting for the extension. Until then Keyferry uses its own Chrome.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 12)
                Button("Check Again") { if let page = choice?.page { open(page) } }
                    .help("If you have added the extension already")
            }
        }
    }

    private func step(_ number: Int, _ text: String, @ViewBuilder button: () -> some View) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text("\(number).").monospacedDigit().foregroundStyle(.secondary)
            Text(text).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 12)
            button()
        }
    }

    private func open(_ page: String) {
        guard let url = URL(string: page) else { return }
        NSWorkspace.shared.open(
            [url], withApplicationAt: Self.chrome,
            configuration: NSWorkspace.OpenConfiguration()
        ) { _, error in
            guard error != nil else { return }
            Task { @MainActor in failure = "Google Chrome is not in your Applications folder." }
        }
    }

    private func showFolder() {
        guard let path = choice?.extension else { return }
        NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path, directoryHint: .isDirectory)])
    }

    private func load() async {
        choice = try? await model.browser()
    }

    private func set(_ on: Bool) {
        Task {
            do {
                choice = try await model.useEverydayChrome(on)
                failure = nil
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}
