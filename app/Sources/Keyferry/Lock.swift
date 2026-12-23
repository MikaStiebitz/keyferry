import LocalAuthentication
import SwiftUI

/// Hides the vault from whoever sits down at an unlocked Mac.
/// Secrets do not depend on it: the daemon asks for Touch ID on its own.
@MainActor @Observable
final class AppLock {
    static let key = "lock"
    static let delayKey = "lockAfter"
    static let delay = 5
    /// Whether the question after the installation has been answered.
    static let askedKey = "lockAsked"

    static let touchID = LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)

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
        if await confirm("open the vault") { locked = false }
    }

    /// Whoever wants to change the lock has to be able to open it.
    @discardableResult func set(_ on: Bool) async -> Bool {
        guard on != enabled, await confirm(on ? "turn on the app lock" : "turn off the app lock") else { return false }
        UserDefaults.standard.set(on, forKey: Self.key)
        locked = false
        return true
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
        await settle()
        for left in (0...3).reversed() {
            let context = LAContext()
            let watcher = Task {
                guard left > 0, await Self.lostFocus() else { return false }
                context.invalidate()
                return true
            }
            let allowed = try? await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
            watcher.cancel()
            guard await watcher.value, allowed != true else { return allowed ?? false }
            try? await Task.sleep(for: .milliseconds(300))
        }
        return false
    }

    /// The click that brought the app forward may still be going on. It would take
    /// the focus from the Touch ID window right away.
    private func settle() async {
        for _ in 0..<20 where NSEvent.pressedMouseButtons != 0 || !NSApp.isActive {
            try? await Task.sleep(for: .milliseconds(50))
        }
        try? await Task.sleep(for: .milliseconds(250))
    }

    /// The Touch ID window only listens to the sensor while it has the focus. When
    /// another app takes it away, the window stays on screen and does not react to a
    /// finger. Then it has to be opened again, but not while somebody is typing.
    private static func lostFocus() async -> Bool {
        let opened = ContinuousClock.now
        var had = false
        while !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(100))
            let front = NSWorkspace.shared.frontmostApplication?.bundleIdentifier
            if front == "com.apple.LocalAuthentication.UIAgent" {
                had = true
            } else if had || opened.duration(to: .now) > .milliseconds(1500),
                CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: .init(rawValue: ~0)!) > 0.6 {
                return !Task.isCancelled
            }
        }
        return false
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
            Text("Keyferry is locked")
                .font(.system(size: 26, weight: .semibold, design: .rounded)).padding(.top, 20)
            Text("Use Touch ID or your Mac password to continue.")
                .foregroundStyle(.secondary).padding(.top, 6)
            Button { Task { await lock.unlock() } } label: {
                Label("Unlock", systemImage: "touchid").padding(.horizontal, 6)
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

/// The first thing after the installation: should the vault open for everyone at this Mac?
struct WelcomeView: View {
    @Environment(AppLock.self) private var lock
    @AppStorage(AppLock.askedKey) private var asked = false

    private var method: String { AppLock.touchID ? "Touch ID" : "your Mac password" }

    var body: some View {
        VStack(spacing: 0) {
            AppIcon()
            Text("Protect Keyferry with \(method)?")
                .font(.system(size: 26, weight: .semibold, design: .rounded)).padding(.top, 20)
            Text(
                AppLock.touchID
                    ? "Then only you can open the vault on this Mac. Your Mac password works as well."
                    : "Then only you can open the vault on this Mac.")
                .foregroundStyle(.secondary).padding(.top, 6)
            Flow(spacing: 12, centered: true) {
                Button { Task { if await lock.set(true) { asked = true } } } label: {
                    Label("Use \(method)", systemImage: AppLock.touchID ? "touchid" : "lock").padding(.horizontal, 6)
                }
                .buttonStyle(.glassProminent).tint(.accentFill)
                .keyboardShortcut(.defaultAction)
                Button("Continue Without") { asked = true }.buttonStyle(.glass).tint(nil)
            }
            .controlSize(.extraLarge)
            .disabled(lock.asking)
            .padding(.top, 26)
            Text("Copying a key and new commands always ask first, either way. You can change this in Settings (⌘,).")
                .font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 22)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: 460)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .toolbar(removing: .title)
    }
}
