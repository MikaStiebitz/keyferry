import SwiftUI

/// Puts views next to each other and starts a new line when they no longer fit.
struct Flow: Layout {
    /// Gives a view the rest of its line, as long as at least this much is left.
    struct FillsRow: LayoutValueKey { static let defaultValue: CGFloat? = nil }

    var spacing: CGFloat = 8
    var lineSpacing: CGFloat = 10
    var centered = false

    private struct Line {
        var items: [(index: Int, size: CGSize)] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func lines(_ subviews: Subviews, in width: CGFloat) -> [Line] {
        var lines = [Line()]
        for (index, view) in subviews.enumerated() {
            let least = view[FillsRow.self]
            var size = view.sizeThatFits(.unspecified)
            if size.width > width { size = view.sizeThatFits(ProposedViewSize(width: width, height: nil)) }
            let used = lines[lines.count - 1].items.isEmpty ? 0 : lines[lines.count - 1].width + spacing
            if used > 0, used + (least ?? size.width) > width { lines.append(Line()) }
            var line = lines[lines.count - 1]
            let start = line.items.isEmpty ? 0 : line.width + spacing
            if least != nil, width.isFinite {
                size = view.sizeThatFits(ProposedViewSize(width: width - start, height: nil))
                size.width = width - start
            }
            line.items.append((index, size))
            line.width = start + size.width
            line.height = max(line.height, size.height)
            lines[lines.count - 1] = line
        }
        return lines
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let lines = lines(subviews, in: proposal.width ?? .infinity)
        return CGSize(
            width: lines.map(\.width).max() ?? 0,
            height: lines.map(\.height).reduce(0, +) + CGFloat(lines.count - 1) * lineSpacing)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for line in lines(subviews, in: bounds.width) {
            var x = bounds.minX + (centered ? (bounds.width - line.width) / 2 : 0)
            for item in line.items {
                subviews[item.index].place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(item.size))
                x += item.size.width + spacing
            }
            y += line.height + lineSpacing
        }
    }
}

/// Two fields side by side, or below each other when each would get too narrow.
struct Pair<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 16) { content.frame(minWidth: 210) }
            VStack(alignment: .leading, spacing: 18) { content }
        }
    }
}

extension View {
    /// Less empty space at the sides while the window is narrow.
    func contentMargin() -> some View { modifier(ContentMargin()) }
}

private struct ContentMargin: ViewModifier {
    @State private var width: CGFloat = 0

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, width < 520 ? 16 : 26)
            .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
    }
}
