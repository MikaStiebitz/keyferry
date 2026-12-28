import SwiftUI

/// Where requests open.
struct BrowserChoice: Decodable, Equatable {
    enum Browser: String, Codable, CaseIterable { case `default`, chrome, own }

    let browser: Browser
    /// The extension in the user's Chrome has answered.
    let connected: Bool
    /// Creates and saves keys without asking.
    let fullAuto: Bool
    /// The folder of the extension, for adding it by hand.
    let `extension`: String
    /// Opening it in Chrome makes the extension say hello.
    let page: String

    var waiting: Bool { browser == .chrome && !connected }
}

extension BrowserChoice.Browser {
    /// Only what this Mac can offer.
    static var offered: [Self] { Installer.chrome ? allCases : [.default] }

    /// Such as "Safari" or "Zen".
    static let standard = URL(string: "https://example.com")
        .flatMap(NSWorkspace.shared.urlForApplication(toOpen:))
        .map { $0.deletingPathExtension().lastPathComponent }

    var title: String {
        switch self {
        case .default: Self.standard.map { "\($0), your default browser" } ?? "Your default browser"
        case .chrome: "Chrome with the Keyferry extension"
        case .own: "A separate Chrome"
        }
    }

    var detail: String {
        switch self {
        case .default: "Nothing to set up, and you are signed in already. You copy the new key, and Keyferry asks whether to save it."
        case .chrome: "Also fills in forms and finds the new key. You add the extension once, by hand."
        case .own: "Fills in forms too, without other extensions. You sign in once per service."
        }
    }

    static let caution = "In your own browser, other extensions, AI agents that control it and clipboard managers can see a new key."
}

/// The browsers to choose from, for the intro and the settings.
struct BrowserOptions: View {
    let choice: BrowserChoice?
    let choose: (BrowserChoice.Browser) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach(BrowserChoice.Browser.offered, id: \.self) { browser in
                Button { choose(browser) } label: { row(browser, chosen: choice?.browser == browser) }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(choice?.browser == browser ? .isSelected : [])
            }
        }
        .disabled(choice == nil)
    }

    private func row(_ browser: BrowserChoice.Browser, chosen: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: chosen ? "largecircle.fill.circle" : "circle")
                .foregroundStyle(chosen ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
            VStack(alignment: .leading, spacing: 2) {
                Text(browser.title).fontWeight(.medium)
                Text(browser.detail).font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .multilineTextAlignment(.leading)
        .contentShape(.rect)
    }
}

struct BrowserSettings: View {
    @Environment(VaultModel.self) private var model
    @State private var choice: BrowserChoice?
    @State private var failure: String?
    @State private var switching = false

    var body: some View {
        Section {
            BrowserOptions(choice: choice, choose: set)
            if let choice, choice.waiting { ExtensionSteps(choice: choice) }
            if let choice, choice.browser == .chrome, choice.connected {
                Label("Connected", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
            }
            if let failure { Text(failure).foregroundStyle(.red) }
        } header: {
            Text("Open requests in")
        } footer: {
            Text(BrowserChoice.Browser.caution)
                .font(.callout).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        Section {
            Toggle(isOn: Binding { choice?.fullAuto == true } set: { fullAuto($0) }) {
                Text("Full auto")
                Text("Keyferry fills in the form, creates the key and saves it. You only sign in and enter codes.")
            }
            .disabled(choice == nil || switching)
        } footer: {
            Text(choice?.browser == .default
                ? "Your default browser has no Keyferry extension. There, full auto only saves the key you copy, if Keyferry recognizes it."
                : "Your agents then choose the rights of a new key, and nobody checks them first. You have 3 seconds to press Stop. Commands that use a key still need your approval.")
                .font(.callout).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .task {
            while !Task.isCancelled {
                if !switching, let now = try? await model.browser() { choice = now }
                try? await Task.sleep(for: .seconds(choice?.waiting == true ? 1 : 5))
            }
        }
    }

    private func fullAuto(_ on: Bool) {
        switching = true
        Task {
            do {
                choice = try await model.fullAuto(on)
                failure = nil
            } catch {
                failure = error.localizedDescription
            }
            switching = false
        }
    }

    private func set(_ browser: BrowserChoice.Browser) {
        Task {
            do {
                choice = try await model.use(browser)
                failure = nil
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}

/// Chrome lets nobody but the user add an extension that is not from its store.
/// So this leads through the one time it takes.
struct ExtensionSteps: View {
    let choice: BrowserChoice
    @State private var copied = false
    @State private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            step(1, "Open Chrome's extensions page and turn on “Developer mode” at the top right. Leave it on, or Chrome turns the extension off.") {
                Button("Open Page") { open("chrome://extensions/") }
            }
            // Dragging the folder there only works sometimes: without developer mode, or
            // next to the page, Chrome lists its files instead.
            step(2, "Copy the path. Then click “Load unpacked” at the top left of that page, press ⌘⇧G, paste the path, press Return and click “Select”.") {
                Button(copied ? "Copied" : "Copy Path") {
                    NSPasteboard.general.clearContents()
                    copied = NSPasteboard.general.setString(choice.extension, forType: .string)
                }
            }
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Waiting for the extension. Until then Keyferry only opens the page in Chrome.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 12)
                Button("Check Again") { open(choice.page) }.help("If you have added the extension already")
            }
            if let failure { Text(failure).foregroundStyle(.red) }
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
            [url], withApplicationAt: Installer.chromeURL,
            configuration: NSWorkspace.OpenConfiguration()
        ) { _, error in
            guard error != nil else { return }
            Task { @MainActor in failure = "Google Chrome is not in your Applications folder." }
        }
    }
}

/// Asked once, after the question about the lock. The answer that needs no
/// setup is chosen already.
struct BrowserIntro: View {
    static let askedKey = "browserAsked"

    @Environment(VaultModel.self) private var model
    @AppStorage(BrowserIntro.askedKey) private var asked = false
    @State private var choice: BrowserChoice?
    @State private var adding = false
    @State private var failure: String?

    var body: some View {
        VStack(spacing: 0) {
            AppIcon()
            if let choice, adding {
                if choice.connected { done } else { setup(choice) }
            } else {
                question
            }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: 480)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .toolbar(removing: .title)
        .task {
            // Chosen in an earlier version, but never finished: start with what works right away.
            if let old = try? await model.browser(), old.waiting { set(.default) }
            while !Task.isCancelled {
                if choice == nil || choice?.waiting == true, let now = try? await model.browser() { choice = now }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    @ViewBuilder private var question: some View {
        title("Where do you create new keys?")
        subtitle("When your agent needs a key, Keyferry opens the right page there.")
        BrowserOptions(choice: choice, choose: set).padding(.top, 22)
        Button(action: proceed) { Text("Continue").padding(.horizontal, 14) }
            .buttonStyle(.glassProminent).tint(.accentFill).controlSize(.extraLarge)
            .keyboardShortcut(.defaultAction)
            .disabled(choice == nil)
            .padding(.top, 22)
        if let failure {
            note(failure).foregroundStyle(.red)
        } else {
            note(BrowserChoice.Browser.caution + " Change this any time in Settings.")
        }
    }

    @ViewBuilder private func setup(_ choice: BrowserChoice) -> some View {
        title("Add the extension to Chrome")
        subtitle("Chrome wants you to do this by hand, just this once.")
        ExtensionSteps(choice: choice)
            .multilineTextAlignment(.leading)
            .padding(.top, 26)
        Flow(spacing: 12, centered: true) {
            Button("Back") { adding = false }
            Button("Finish Later") { asked = true }
        }
        .buttonStyle(.glass).tint(nil).controlSize(.extraLarge).padding(.top, 26)
        note("You find these steps again in Settings (⌘,), Browser.")
    }

    @ViewBuilder private var done: some View {
        title("Chrome is connected")
        subtitle("The next request of your agent opens there.")
        Button { asked = true } label: { Text("Done").padding(.horizontal, 14) }
            .buttonStyle(.glassProminent).tint(.accentFill).controlSize(.extraLarge)
            .keyboardShortcut(.defaultAction)
            .padding(.top, 26)
    }

    private func title(_ text: String) -> some View {
        Text(text).font(.system(size: 26, weight: .semibold, design: .rounded)).padding(.top, 20)
    }

    private func subtitle(_ text: String) -> some View {
        Text(text).foregroundStyle(.secondary).padding(.top, 6)
    }

    private func note(_ text: String) -> some View {
        Text(text).font(.callout).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true).padding(.top, 18)
    }

    private func proceed() {
        if choice?.waiting == true { adding = true } else { asked = true }
    }

    private func set(_ browser: BrowserChoice.Browser) {
        Task {
            do {
                choice = try await model.use(browser)
                failure = nil
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}
