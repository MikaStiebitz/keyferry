import SwiftUI

@main
struct KeyferryApp: App {
    @NSApplicationDelegateAdaptor(Launch.self) private var launch
    @State private var model = VaultModel()
    @State private var lock = AppLock()
    @State private var updater = Updater.shared
    @AppStorage(AppLock.key) private var lockable = false

    var body: some Scene {
        Window("Keyferry", id: "vault") {
            VaultView()
                .environment(model)
                .environment(lock)
                .environment(updater)
                .frame(minWidth: 680, minHeight: 480)
                .tint(.accent)
        }
        .defaultSize(width: 1000, height: 680)
        .defaultLaunchBehavior(.suppressed)  // Launch decides.
        .windowToolbarStyle(.unified)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("New Secret") { model.pane = .new }
                    .keyboardShortcut("n")
                    .disabled(lock.locked)
            }
            CommandMenu("Secret") {
                Button("Copy") { act { await model.copy($0) } }
                    .keyboardShortcut("c", modifiers: [.command, .shift])
                    .disabled(model.selected == nil || model.busy || lock.locked)
                Button("Reload") { Task { await model.refresh() } }
                    .keyboardShortcut("r")
                Divider()
                Button("Lock Keyferry") { lock.lock() }
                    .keyboardShortcut("l", modifiers: [.command, .shift])
                    .disabled(!lockable || lock.locked)
            }
        }
        MenuBarExtra {
            QuickCopy().environment(model).environment(lock).environment(updater).tint(.accent)
        } label: {
            Launch.MenuIcon()
        }
        .menuBarExtraStyle(.window)
        Settings { SettingsView().environment(model).environment(lock).environment(updater).tint(.accent) }
    }

    private func act(_ action: @escaping (Secret) async -> Void) {
        guard let secret = model.selected else { return }
        Task { await action(secret) }
    }
}

extension ShapeStyle where Self == Color {
    /// Links, focus and the main action, from the evening sky of the icon.
    static var accent: Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
                ? NSColor(srgbRed: 0.663, green: 0.608, blue: 1, alpha: 1)
                : NSColor(srgbRed: 0.357, green: 0.239, blue: 0.941, alpha: 1)
        })
    }
    /// Filled buttons carry white text, so the fill stays dark in both modes.
    static var accentFill: Color { Color(red: 0.357, green: 0.239, blue: 0.941) }
}

extension Date {
    var relative: String {
        if abs(timeIntervalSinceNow) < 60 { return "just now" }
        return formatted(.relative(presentation: .named).locale(Locale(identifier: "en_US")))
    }
    var day: String {
        formatted(.dateTime.day().month(.wide).year().locale(Locale(identifier: "en_US")))
    }
}
