import SwiftUI

@main
struct KeyferryApp: App {
    @State private var model = VaultModel()

    var body: some Scene {
        Window("Keyferry", id: "vault") {
            VaultView()
                .environment(model)
                .frame(minWidth: 720, minHeight: 440)
                .tint(.accent)
        }
        .defaultSize(width: 860, height: 560)
        .windowToolbarStyle(.unified)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("Neues Secret") { model.pane = .new }
                    .keyboardShortcut("n")
            }
            CommandMenu("Secret") {
                Button("Kopieren") { act { await model.copy($0) } }
                    .keyboardShortcut("c", modifiers: [.command, .shift])
                    .disabled(model.selected == nil || model.busy)
                Button("Neu laden") { Task { await model.refresh() } }
                    .keyboardShortcut("r")
            }
        }
        MenuBarExtra("Keyferry", systemImage: "key.horizontal") {
            QuickCopyMenu().environment(model)
        }
    }

    private func act(_ action: @escaping (Secret) async -> Void) {
        guard let secret = model.selected else { return }
        Task { await action(secret) }
    }
}

/// Copies a secret from any app, without opening the vault first.
private struct QuickCopyMenu: View {
    @Environment(VaultModel.self) private var model
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        if model.secrets.isEmpty {
            Text("Keine Secrets im Tresor")
        } else {
            Text("Secret kopieren")
            ForEach(model.sorted) { secret in
                Button(secret.name) { Task { await model.copy(secret) } }
            }
        }
        Divider()
        Button("Tresor öffnen") { show() }
        Button("Neues Secret …") {
            model.pane = .new
            show()
        }
        Divider()
        Button("Beenden") { NSApp.terminate(nil) }
    }

    private func show() {
        openWindow(id: "vault")
        NSApp.activate()
    }
}

extension ShapeStyle where Self == Color {
    /// Selection, links and the running countdown. Passes 4.5:1 on both backgrounds.
    static var accent: Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
                ? NSColor(srgbRed: 0.965, green: 0.431, blue: 0.682, alpha: 1)
                : NSColor(srgbRed: 0.792, green: 0.122, blue: 0.498, alpha: 1)
        })
    }
    /// Filled buttons carry white text, so the fill stays dark in both modes.
    static var accentFill: Color { Color(red: 0.792, green: 0.122, blue: 0.498) }
}

extension Date {
    var relative: String {
        if abs(timeIntervalSinceNow) < 60 { return "gerade eben" }
        return formatted(.relative(presentation: .named).locale(Locale(identifier: "de_DE")))
    }
    var day: String {
        formatted(.dateTime.day().month(.wide).year().locale(Locale(identifier: "de_DE")))
    }
}
