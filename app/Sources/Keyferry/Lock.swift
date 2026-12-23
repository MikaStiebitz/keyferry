import LocalAuthentication
import SwiftUI

/// Hides the vault from whoever sits down at an unlocked Mac.
/// Secrets do not depend on it: the daemon asks for Touch ID on its own.
@MainActor @Observable
final class AppLock {
    static let key = "lock"
    static let delayKey = "lockAfter"
    static let delay = 5

    private(set) var locked: Bool
    private(set) var asking = false
    private var waiting: Task<Void, Never>?
    private var watching: [Task<Void, Never>] = []

    private var enabled: Bool { UserDefaults.standard.bool(forKey: Self.key) }

    init() {
        locked = UserDefaults.standard.bool(forKey: Self.key)
        watch(NSWorkspace.shared.notificationCenter, NSWorkspace.screensDidSleepNotification) { $0.lock() }
        watch(NSWorkspace.shared.notificationCenter, NSWorkspace.sessionDidResignActiveNotification) { $0.lock() }
        watch(DistributedNotificationCenter.default(), .init("com.apple.screenIsLocked")) { $0.lock() }
        watch(.default, NSApplication.didResignActiveNotification) { $0.lockLater() }
        watch(.default, NSApplication.didBecomeActiveNotification) { $0.waiting?.cancel() }
    }

    func lock() {
        waiting?.cancel()
        if enabled { locked = true }
    }

    func unlock() async {
        if await confirm("den Tresor öffnen") { locked = false }
    }

    /// Whoever wants to change the lock has to be able to open it.
    func set(_ on: Bool) async {
        guard on != enabled, await confirm(on ? "die App-Sperre einschalten" : "die App-Sperre ausschalten") else { return }
        UserDefaults.standard.set(on, forKey: Self.key)
        locked = false
    }

    private func lockLater() {
        waiting?.cancel()
        guard enabled, !locked else { return }
        let minutes = UserDefaults.standard.object(forKey: Self.delayKey) as? Int ?? Self.delay
        waiting = Task {
            try? await Task.sleep(for: .seconds(minutes * 60))
            if !Task.isCancelled { lock() }
        }
    }

    /// Touch ID or Apple Watch, and the Mac's password where neither is at hand.
    private func confirm(_ reason: String) async -> Bool {
        guard !asking else { return false }
        asking = true
        defer { asking = false }
        return (try? await LAContext().evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
    }

    private func watch(
        _ center: NotificationCenter, _ name: Notification.Name, _ action: @escaping @MainActor (AppLock) -> Void
    ) {
        watching.append(Task { [weak self] in
            for await _ in center.notifications(named: name).map({ _ in () }) {
                guard let self else { return }
                action(self)
            }
        })
    }
}

struct LockedView: View {
    @Environment(AppLock.self) private var lock
    @Environment(\.appearsActive) private var active
    @State private var asked = false

    var body: some View {
        VStack(spacing: 0) {
            AppIcon()
            Text("Keyferry ist gesperrt")
                .font(.system(size: 26, weight: .semibold, design: .rounded)).padding(.top, 20)
            Text("Mit Touch ID oder dem Passwort deines Macs geht es weiter.")
                .foregroundStyle(.secondary).padding(.top, 6)
            Button { Task { await lock.unlock() } } label: {
                Label("Entsperren", systemImage: "touchid").padding(.horizontal, 6)
            }
            .buttonStyle(.glassProminent).tint(.accentFill).controlSize(.extraLarge)
            .keyboardShortcut(.defaultAction)
            .disabled(lock.asking)
            .padding(.top, 26)
        }
        .multilineTextAlignment(.center)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .toolbar(removing: .title)
        .task(id: active) {
            // Ask once by itself. After a "cancel" the button is there.
            guard active, !asked else { return }
            asked = true
            await lock.unlock()
        }
    }
}
