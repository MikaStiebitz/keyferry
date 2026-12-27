import SwiftUI

/// What the user can change about the look, and what it starts with.
enum Look: String, CaseIterable {
    case system = "System", light = "Light", dark = "Dark"

    static let key = "look"
    static let clarityKey = "clarity"
    static let clarity = 0.35

    @MainActor func apply() {
        NSApp.appearance = switch self {
        case .system: nil
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        }
    }
}

/// The light in the glass: the color of the current secret, or always the same one.
enum Glow: String, CaseIterable {
    case provider = "By provider", violet = "Violet", blue = "Blue", green = "Green", coral = "Coral", none = "None"

    static let key = "glow"

    var color: Color {
        switch self {
        case .provider, .violet: .accentFill
        case .blue: Color(red: 0.11, green: 0.42, blue: 0.84)
        case .green: Color(red: 0.06, green: 0.5, blue: 0.36)
        case .coral: Color(red: 0.84, green: 0.3, blue: 0.2)
        case .none: .clear
        }
    }
}

struct SettingsView: View {
    @Environment(AppLock.self) private var lock
    @Environment(Updater.self) private var updater
    @AppStorage(Updater.key) private var updates = true
    @AppStorage(AppLock.key) private var lockable = false
    @AppStorage(AppLock.delayKey) private var delay = AppLock.delay
    @AppStorage(Look.key) private var look = Look.system
    @AppStorage(Glow.key) private var glow = Glow.provider
    @AppStorage(Look.clarityKey) private var clarity = Look.clarity
    @Environment(\.accessibilityReduceTransparency) private var opaque

    var body: some View {
        TabView {
            Tab("General", systemImage: "gearshape") {
                page {
                    Section("Appearance") { appearance }
                    Section("Startup") { LoginSetting() }
                    Section("Updates") { updating }
                }
            }
            Tab("Browser", systemImage: "globe") { page { BrowserSettings() } }
            Tab("Security", systemImage: "lock") { page { security } }
        }
        .frame(width: 500)
    }

    private func page(@ViewBuilder _ content: () -> some View) -> some View {
        Form(content: content)
            .formStyle(.grouped)
            .scrollDisabled(true)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var security: some View {
        Section {
            Toggle(isOn: Binding(get: { lockable }, set: { on in Task { await lock.set(on) } })) {
                Text("Lock the app")
                Text("Opens with Touch ID or your Mac password.")
            }
            .disabled(lock.asking)
            if lockable {
                Picker("Lock after", selection: $delay) {
                    Text("1 minute").tag(1)
                    Text("5 minutes").tag(5)
                    Text("15 minutes").tag(15)
                    Text("1 hour").tag(60)
                }
            }
        } footer: {
            Text("Copying and new commands always ask for Touch ID, even without this lock.")
                .font(.callout).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private var updating: some View {
        Toggle(isOn: $updates) {
            Text("Look for updates automatically")
            Text("Asks GitHub every few hours and tells you about a new version. Installs only when you click.")
        }
        LabeledContent {
            Button("Check Now") { Task { await updater.check() } }.disabled(updater.checking)
        } label: {
            Text(updater.release.map { "Keyferry \($0.version) is available. See the main window or the menu bar." }
                ?? updater.note ?? "Version \(Installer.version(of: .main) ?? "unknown")")
            if let checked = updater.checked { Text("Checked \(checked.relative)") }
        }
    }

    @ViewBuilder private var appearance: some View {
        Picker("Mode", selection: $look) {
            ForEach(Look.allCases, id: \.self) { Text($0.rawValue) }
        }
        .pickerStyle(.segmented)
        .onChange(of: look) { look.apply() }
        LabeledContent("Glass color") {
            HStack(spacing: 10) {
                ForEach(Glow.allCases, id: \.self) { choice in swatch(choice) }
            }
        }
        Slider(value: $clarity, in: 0...1) {
            Text("Translucency")
        } minimumValueLabel: {
            Text("Low").font(.callout).foregroundStyle(Color.secondary)
        } maximumValueLabel: {
            Text("High").font(.callout).foregroundStyle(Color.secondary)
        }
        .disabled(opaque)
        if opaque {
            Text("“Reduce transparency” is turned on in System Settings.")
                .font(.callout).foregroundStyle(.secondary)
        }
        Button("Reset") {
            (look, glow, clarity) = (.system, .provider, Look.clarity)
        }
    }

    private func swatch(_ choice: Glow) -> some View {
        Button { glow = choice } label: {
            Circle()
                .fill(fill(choice))
                .overlay { if choice == .none { Image(systemName: "slash.circle").foregroundStyle(.secondary) } }
                .frame(width: 22, height: 22)
                .padding(3)
                .overlay(Circle().strokeBorder(.primary, lineWidth: glow == choice ? 2 : 0))
                .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .help(choice.rawValue)
        .accessibilityLabel(choice.rawValue)
        .accessibilityAddTraits(glow == choice ? .isSelected : [])
    }

    private func fill(_ choice: Glow) -> AnyShapeStyle {
        choice == .provider
            ? AnyShapeStyle(.angularGradient(
                colors: [.red, .orange, .green, .blue, .purple, .red], center: .center,
                startAngle: .zero, endAngle: .degrees(360)))
            : AnyShapeStyle(choice.color.gradient)
    }
}
