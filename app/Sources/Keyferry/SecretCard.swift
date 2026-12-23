import SwiftUI

/// The secret as a card of colored glass. The light on it follows the pointer.
struct SecretCard<Value: View, Action: View>: View {
    let provider: Provider
    let name: String
    var daysLeft: Int?
    var countdown: Copied?
    var height: CGFloat = 190
    @ViewBuilder let value: Value
    @ViewBuilder let action: Action
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var light = UnitPoint(x: 0.15, y: 0)

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                ProviderMark(provider: provider, size: 18).accessibilityHidden(true)
                Text(provider.name).fontWeight(.medium).lineLimit(1)
                Spacer(minLength: 12)
                if let daysLeft { ExpiryLabel(days: daysLeft) }
            }
            Spacer(minLength: 16)
            Text(name)
                .font(.system(size: 30, weight: .semibold, design: .rounded))
                .lineLimit(1).minimumScaleFactor(0.6).truncationMode(.middle)
                .textSelection(.enabled)
                .accessibilityAddTraits(.isHeader)
            HStack(spacing: 16) {
                value.lineLimit(1)
                Spacer(minLength: 0)
                action
            }
            .frame(minHeight: 40)
            .padding(.top, 10)
        }
        .foregroundStyle(.white)
        .padding(22)
        .frame(maxWidth: .infinity, minHeight: height, alignment: .leading)
        .background { surface }
        .clipShape(shape)
        .overlay { rim }
        .glassEffect(.clear, in: shape)
        .shadow(color: provider.color.opacity(0.35), radius: 24, y: 12)
        .animation(.smooth(duration: 0.35), value: provider)
        .onGeometryChange(for: CGSize.self, of: \.size) { size = $0 }
        .onContinuousHover { phase in
            guard !reduceMotion, size.width > 0 else { return }
            withAnimation(.smooth(duration: 0.3)) {
                switch phase {
                case .active(let point): light = UnitPoint(x: point.x / size.width, y: point.y / size.height)
                case .ended: light = UnitPoint(x: 0.15, y: 0)
                }
            }
        }
    }

    @State private var size = CGSize.zero
    private var shape: RoundedRectangle { .rect(cornerRadius: 26) }

    private var surface: some View {
        ZStack {
            provider.color.opacity(0.86)
            LinearGradient(
                colors: [.clear, .black.opacity(0.28)], startPoint: .topLeading, endPoint: .bottomTrailing)
            ProviderMark(provider: provider, size: 210)
                .foregroundStyle(.white.opacity(0.09))
                .rotationEffect(.degrees(-12))
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
                .offset(x: 34, y: 18)
            RadialGradient(colors: [.white.opacity(0.2), .clear], center: light, startRadius: 0, endRadius: 300)
        }
        .accessibilityHidden(true)
    }

    /// The edge catches the light. While the clipboard holds the value, it runs down like a fuse.
    private var rim: some View {
        ZStack {
            shape.strokeBorder(.linearGradient(
                colors: [.white.opacity(0.7), .white.opacity(0.08), .white.opacity(0.3)],
                startPoint: .topLeading, endPoint: .bottomTrailing))
            if let countdown {
                TimelineView(.animation(minimumInterval: reduceMotion ? 1 : 1 / 30)) { context in
                    let total = countdown.end.timeIntervalSince(countdown.start)
                    let left = max(0, countdown.end.timeIntervalSince(context.date))
                    shape.inset(by: 2).trim(from: 0, to: left / total)
                        .stroke(.white, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// White on the colored card, so it is the first thing the eye finds on every color.
struct CardButtonStyle: ButtonStyle {
    let ink: Color
    @Environment(\.isEnabled) private var enabled
    @State private var hovered = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.body.weight(.semibold))
            .foregroundStyle(ink)
            .padding(.horizontal, 18)
            .frame(height: 38)
            .background(.white.opacity(hovered ? 1 : 0.92), in: .capsule)
            .contentShape(.capsule)
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .opacity(enabled ? 1 : 0.55)
            .onHover { hovered = $0 }
            .animation(.smooth(duration: 0.15), value: hovered)
            .animation(.smooth(duration: 0.15), value: configuration.isPressed)
    }
}

/// Dots instead of the value: Keyferry never shows it.
struct MaskedValue: View {
    var body: some View {
        Text(String(repeating: "●", count: 16)).font(.system(size: 9)).kerning(4).opacity(0.85)
            .accessibilityLabel("Value hidden")
    }
}

struct ExpiryLabel: View {
    let days: Int
    var short = false

    var body: some View {
        HStack(spacing: 4) {
            if days <= 3 { Image(systemName: "exclamationmark.triangle.fill").imageScale(.small) }
            Text(text).monospacedDigit()
        }
        .lineLimit(1).fixedSize()
        .fontWeight(days <= 3 ? .semibold : .regular)
    }

    private var text: String {
        switch (days, short) {
        case (..<0, _): "expired"
        case (0, true): "today"
        case (0, false): "expires today"
        case (1, true): "1 day"
        case (_, true): "\(days) days"
        case (1, false): "expires tomorrow"
        case (_, false): "expires in \(days) days"
        }
    }
}
