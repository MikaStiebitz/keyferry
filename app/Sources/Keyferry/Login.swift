import Carbon.HIToolbox
import ServiceManagement
import SwiftUI

/// Opens the window at every start except the one macOS does by itself after the login.
/// Then Keyferry only waits in the menu bar, without a window, a Dock icon or a question.
@MainActor final class Launch: NSObject, NSApplicationDelegate {
    private static var opener: OpenWindowAction?

    static func show() {
        NSApp.setActivationPolicy(.regular)
        opener?(id: "vault")
        NSApp.activate()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        (UserDefaults.standard.string(forKey: Look.key).flatMap(Look.init) ?? .system).apply()
        if atLogin { NSApp.setActivationPolicy(.accessory) } else { Self.show() }
        LoginStart.offer()
    }

    func applicationShouldHandleReopen(_ app: NSApplication, hasVisibleWindows visible: Bool) -> Bool {
        if !visible { Self.show() }
        return visible
    }

    /// Only readable while the app finishes launching.
    private var atLogin: Bool {
        let event = NSAppleEventManager.shared().currentAppleEvent
        return event?.eventID == kAEOpenApplication
            && event?.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
    }

    /// The icon in the menu bar is there from the start, so it knows how to open the window.
    struct MenuIcon: View {
        @Environment(\.openWindow) private var openWindow

        var body: some View {
            Label("Keyferry", systemImage: "key.horizontal").onAppear { Launch.opener = openWindow }
        }
    }
}

/// Whether macOS opens Keyferry after the login. macOS keeps this itself, in System Settings.
@MainActor enum LoginStart {
    private static let offeredKey = "loginOffered"

    static var on: Bool { SMAppService.mainApp.status == .enabled }

    /// On from the start, but set only once: whoever turns it off, here or in System Settings, keeps it off.
    static func offer() {
        let folder = Bundle.main.bundleURL.deletingLastPathComponent().standardizedFileURL.path
        let folders = ["/Applications", FileManager.default.homeDirectoryForCurrentUser.appending(path: "Applications").path]
        guard folders.contains(folder), !UserDefaults.standard.bool(forKey: offeredKey), !Installer.offered,
            on || (try? SMAppService.mainApp.register()) != nil
        else { return }
        UserDefaults.standard.set(true, forKey: offeredKey)
    }

    /// Returns whether macOS did it.
    static func set(_ wanted: Bool) -> Bool {
        if wanted { try? SMAppService.mainApp.register() } else { try? SMAppService.mainApp.unregister() }
        return on == wanted
    }
}

struct LoginSetting: View {
    @State private var on = LoginStart.on
    @State private var refused = false

    var body: some View {
        Toggle(isOn: Binding { on } set: { wanted in
            refused = !LoginStart.set(wanted)
            on = LoginStart.on
        }) {
            Text("Open at login")
            Text("Keyferry then waits in the menu bar, without a window, and can tell you about updates.")
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            on = LoginStart.on
            if on { refused = false }
        }
        if refused {
            LabeledContent {
                Button("Open System Settings") { SMAppService.openSystemSettingsLoginItems() }
            } label: {
                Text("macOS does not allow this yet. Change it under “Login Items”.").foregroundStyle(.secondary)
            }
        }
    }
}
