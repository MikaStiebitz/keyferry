import SwiftUI

/// Lets the windows behind shine through and adds a glow in the color of the current secret.
struct WindowGlass: View {
    let tint: Color
    @AppStorage(Look.clarityKey) private var clarity = Look.clarity
    @AppStorage(Glow.key) private var color = Glow.provider
    @Environment(\.accessibilityReduceTransparency) private var opaque

    var body: some View {
        ZStack {
            // Milky by default: soft shapes and colors behind, no readable text. More clarity thins it out.
            MilkGlass().opacity(1 - max(0, clarity - 0.5) * 0.9)
            Color(nsColor: .windowBackgroundColor).opacity(opaque ? 1 : 0.96 * (1 - clarity))
            glow(at: .topTrailing, radius: 620, strength: 0.62)
            glow(at: .bottomLeading, radius: 520, strength: 0.46).hueRotation(.degrees(-42))
        }
        .ignoresSafeArea()
        .animation(.smooth(duration: 0.5), value: light)
    }

    private var light: Color { color == .provider ? tint : color.color }

    private func glow(at corner: UnitPoint, radius: CGFloat, strength: Double) -> some View {
        Rectangle().fill(.radialGradient(
            colors: [light.opacity(strength), light.opacity(0)], center: corner, startRadius: 0, endRadius: radius))
    }
}

private struct MilkGlass: NSViewRepresentable {
    final class Glass: NSGlassEffectView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.isOpaque = false
            window?.backgroundColor = .clear
        }
    }

    func makeNSView(context: Context) -> Glass {
        let view = Glass()
        view.style = .regular
        view.cornerRadius = 0  // The window clips it.
        return view
    }

    func updateNSView(_ view: Glass, context: Context) {}
}

/// A pane of glass with a title for content below the card.
struct Pane<Content: View>: View {
    let title: String
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title).font(.headline).accessibilityAddTraits(.isHeader)
            content
        }
        .padding(18)
        .frame(maxWidth: .infinity, alignment: .leading)
        .pane()
    }
}

extension View {
    /// Clear glass with a light veil: bends what lies behind it, but keeps text readable.
    func pane() -> some View { modifier(PaneSurface()) }
}

private struct PaneSurface: ViewModifier {
    @Environment(\.colorScheme) private var scheme
    private let shape = RoundedRectangle(cornerRadius: 22)

    func body(content: Content) -> some View {
        content
            .background(scheme == .dark ? Color.black.opacity(0.22) : .white.opacity(0.42), in: shape)
            .overlay {
                shape.strokeBorder(.linearGradient(
                    colors: [.white.opacity(scheme == .dark ? 0.34 : 0.9), .white.opacity(0.05), .white.opacity(0.14)],
                    startPoint: .topLeading, endPoint: .bottomTrailing))
                    .allowsHitTesting(false)
            }
            .glassEffect(.clear, in: shape)
    }
}

/// For actions inside a pane, where glass on glass would turn dull.
struct QuietButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    @State private var hovered = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .fontWeight(.medium)
            .padding(.horizontal, 14)
            .frame(minHeight: 28)
            .background(.primary.opacity(configuration.isPressed ? 0.24 : hovered ? 0.2 : 0.13), in: .capsule)
            .contentShape(.capsule)
            .opacity(enabled ? 1 : 0.5)
            .onHover { hovered = $0 }
            .animation(.smooth(duration: 0.15), value: hovered)
    }
}

/// A labeled input that lights up in the color of the secret.
struct Field<Input: View, Hint: View>: View {
    let label: String
    var focused = false
    @ViewBuilder let input: Input
    @ViewBuilder let hint: Hint
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).fontWeight(.medium)
            input
                .textFieldStyle(.plain)
                .font(.title3)
                .padding(.horizontal, 12)
                .frame(minHeight: 40)
                .background(.primary.opacity(0.07), in: shape)
                .overlay(shape.strokeBorder(
                    focused ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary.opacity(contrast == .increased ? 0.6 : 0.16)),
                    lineWidth: focused ? 2 : 1))
            hint.font(.callout).foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .contain)
    }

    private var shape: RoundedRectangle { .rect(cornerRadius: 12) }
}
