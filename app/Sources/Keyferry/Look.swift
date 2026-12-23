import SwiftUI

/// What the user can change about the look, and what it starts with.
enum Look: String, CaseIterable {
    case system = "System", light = "Hell", dark = "Dunkel"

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
    case provider = "Nach Anbieter", violet = "Violett", blue = "Blau", green = "Grün", coral = "Koralle", none = "Ohne"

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
    @AppStorage(AppLock.key) private var lockable = false
    @AppStorage(AppLock.delayKey) private var delay = AppLock.delay
    @AppStorage(Look.key) private var look = Look.system
    @AppStorage(Glow.key) private var glow = Glow.provider
    @AppStorage(Look.clarityKey) private var clarity = Look.clarity
    @Environment(\.accessibilityReduceTransparency) private var opaque

    var body: some View {
        Form {
            Section("Aussehen") { appearance }
            Section {
                Toggle(isOn: Binding(get: { lockable }, set: { on in Task { await lock.set(on) } })) {
                    Text("App sperren")
                    Text("Öffnet sich mit Touch ID oder dem Passwort deines Macs.")
                }
                .disabled(lock.asking)
                if lockable {
                    Picker("Sperren nach", selection: $delay) {
                        Text("1 Minute").tag(1)
                        Text("5 Minuten").tag(5)
                        Text("15 Minuten").tag(15)
                        Text("1 Stunde").tag(60)
                    }
                }
            } header: {
                Text("Sicherheit")
            } footer: {
                Text("Kopieren und neue Befehle fragen immer nach Touch ID, auch ohne diese Sperre.")
                    .font(.callout).foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .scrollDisabled(true)
        .frame(width: 480)
        .fixedSize()
    }

    @ViewBuilder private var appearance: some View {
        Picker("Erscheinungsbild", selection: $look) {
            ForEach(Look.allCases, id: \.self) { Text($0.rawValue) }
        }
        .pickerStyle(.segmented)
        .onChange(of: look) { look.apply() }
        LabeledContent("Farbe im Glas") {
            HStack(spacing: 10) {
                ForEach(Glow.allCases, id: \.self) { choice in swatch(choice) }
            }
        }
        Slider(value: $clarity, in: 0...1) {
            Text("Durchsicht")
        } minimumValueLabel: {
            Text("Wenig").font(.callout).foregroundStyle(Color.secondary)
        } maximumValueLabel: {
            Text("Viel").font(.callout).foregroundStyle(Color.secondary)
        }
        .disabled(opaque)
        if opaque {
            Text("In den Systemeinstellungen ist „Transparenz reduzieren“ eingeschaltet.")
                .font(.callout).foregroundStyle(.secondary)
        }
        Button("Zurücksetzen") {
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
