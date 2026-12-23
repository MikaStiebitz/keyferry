import SwiftUI

/// Calendar days in the time zone of the user. The daemon lets a secret work until the day ends.
enum Day {
    static let english = Locale(identifier: "en_US")
    /// English names, but the week starts where the user is used to it.
    static var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.locale = english
        calendar.firstWeekday = Calendar.current.firstWeekday
        return calendar
    }

    static var today: Date { calendar.startOfDay(for: .now) }
    static var last: Date { today.adding(3650) }

    static func count(from start: Date, to end: Date) -> Int {
        calendar.dateComponents([.day], from: calendar.startOfDay(for: start), to: calendar.startOfDay(for: end)).day ?? 0
    }

    static func code(_ date: Date) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", parts.year!, parts.month!, parts.day!)
    }
}

extension Date {
    func adding(_ days: Int) -> Date { Day.calendar.date(byAdding: .day, value: days, to: self) ?? self }
    var month: Date { Day.calendar.dateInterval(of: .month, for: self)?.start ?? self }
    fileprivate func adding(months: Int) -> Date { Day.calendar.date(byAdding: .month, value: months, to: self) ?? self }
}

/// Common lifetimes at a click, and any day from the calendar.
struct ExpiryPicker: View {
    @Binding var date: Date?
    @State private var choosing = false

    private let lifetimes = [("30 days", 30), ("90 days", 90), ("1 year", 365)]
    private var days: Int? { date.map { Day.count(from: .now, to: $0) } }
    private var custom: Bool { days.map { days in !lifetimes.contains { $0.1 == days } } ?? false }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Expires").fontWeight(.medium)
            Flow(spacing: 8, lineSpacing: 8) {
                chip("Never", on: date == nil) { date = nil }
                ForEach(lifetimes, id: \.1) { name, length in
                    chip(name, on: days == length) { date = Day.today.adding(length) }
                }
                chip(custom ? date?.day ?? "" : "Pick a date", icon: "calendar", on: custom) { choosing = true }
                    .popover(isPresented: $choosing, arrowEdge: .bottom) {
                        DayCalendar(date: date) {
                            date = $0
                            choosing = false
                        }
                    }
            }
            if let date, !custom {
                Text("Works until the end of \(date.day).").font(.callout).foregroundStyle(.secondary)
            } else if let days {
                Text(days == 0 ? "Works until the end of today." : "Works for \(days) more \(days == 1 ? "day" : "days").")
                    .font(.callout).foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Expires")
    }

    private func chip(_ text: String, icon: String? = nil, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if let icon { Image(systemName: icon) }
                Text(text).monospacedDigit()
            }
        }
        .buttonStyle(ChipStyle(on: on))
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

private struct ChipStyle: ButtonStyle {
    let on: Bool
    @State private var hovered = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .fontWeight(.medium)
            .foregroundStyle(on ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
            .padding(.horizontal, 14)
            .frame(minHeight: 32)
            .background(
                on ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary.opacity(configuration.isPressed ? 0.2 : hovered ? 0.15 : 0.08)),
                in: .capsule)
            .contentShape(.capsule)
            .onHover { hovered = $0 }
            .animation(.smooth(duration: 0.15), value: hovered)
    }
}

/// The date in the details. A click opens the calendar.
struct ExpiryFact: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    @State private var choosing = false

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text("Expires").font(.callout).foregroundStyle(.secondary)
            Button { choosing = true } label: {
                HStack(spacing: 6) {
                    Text(secret.expiresAt?.day ?? "Never")
                    Image(systemName: "calendar").foregroundStyle(.secondary)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .disabled(model.busy)
            .help("Change the expiry date, asks for Touch ID")
            .accessibilityLabel("Expires: \(secret.expiresAt?.day ?? "never")")
            .popover(isPresented: $choosing, arrowEdge: .bottom) {
                DayCalendar(date: secret.expiresAt, clearable: secret.expiresAt != nil) { date in
                    choosing = false
                    Task { await model.expire(secret, on: date) }
                }
            }
        }
    }
}

/// One month at a time. A click on the title shows the months of a year, for dates further away.
struct DayCalendar: View {
    let done: (Date?) -> Void
    private let clearable: Bool
    private let chosen: Date?
    @State private var cursor: Date
    @State private var months = false
    @FocusState private var focused: Bool
    @Environment(\.accessibilityReduceMotion) private var still

    init(date: Date?, clearable: Bool = false, done: @escaping (Date?) -> Void) {
        self.done = done
        self.clearable = clearable
        chosen = date.map(Day.calendar.startOfDay)
        _cursor = State(initialValue: min(max(chosen ?? Day.today.adding(30), Day.today), Day.last))
    }

    private static let side: CGFloat = 36
    private let grid = Array(repeating: GridItem(.fixed(side), spacing: 2), count: 7)

    var body: some View {
        VStack(spacing: 12) {
            header
            if months { year } else { month }
            footer
        }
        .padding(16)
        .frame(width: 7 * Self.side + 12 + 32)
        .focusable().focusEffectDisabled().focused($focused)
        .onAppear { focused = true }
        .onMoveCommand { move($0) }
        .onKeyPress(.return) {
            if months { months = false } else { done(cursor) }
            return .handled
        }
        .onKeyPress(.pageUp) { go(-1) }
        .onKeyPress(.pageDown) { go(1) }
        .animation(still ? nil : .smooth(duration: 0.2), value: months)
    }

    private var header: some View {
        HStack(spacing: 4) {
            Button { months.toggle() } label: {
                HStack(spacing: 5) {
                    Text(cursor.formatted(months ? .dateTime.year().locale(Day.english) : .dateTime.month(.wide).year().locale(Day.english)))
                        .font(.headline)
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                        .rotationEffect(.degrees(months ? 90 : 0))
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .help(months ? "Show the days" : "Show the months of this year")
            Spacer()
            arrow("chevron.left", months ? "Previous year" : "Previous month", -1)
            arrow("chevron.right", months ? "Next year" : "Next month", 1)
        }
        .padding(.leading, 9)
    }

    private func arrow(_ icon: String, _ name: String, _ step: Int) -> some View {
        Button(name, systemImage: icon) { _ = go(step) }
            .labelStyle(.iconOnly).buttonStyle(DayStyle(side: 28))
            .disabled(!reachable(step))
    }

    private var month: some View {
        LazyVGrid(columns: grid, spacing: 2) {
            ForEach(0..<7, id: \.self) { index in
                Text(Day.calendar.shortWeekdaySymbols[(index + Day.calendar.firstWeekday - 1) % 7].prefix(2))
                    .font(.callout).foregroundStyle(.secondary).frame(height: 24).accessibilityHidden(true)
            }
            ForEach(days, id: \.self) { day in
                let inside = day.month == cursor.month
                Button { done(day) } label: { Text(day.formatted(.dateTime.day().locale(Day.english))).monospacedDigit() }
                    .buttonStyle(DayStyle(
                        side: Self.side, chosen: day == chosen, today: day == Day.today, marked: focused && day == cursor))
                    .opacity(inside ? 1 : 0.55)
                    .disabled(day < Day.today || day > Day.last)
                    .accessibilityLabel(day.day)
                    .accessibilityAddTraits(day == chosen ? .isSelected : [])
            }
        }
    }

    /// Always six weeks, so the calendar keeps its size.
    private var days: [Date] {
        let first = cursor.month
        let offset = (Day.calendar.component(.weekday, from: first) - Day.calendar.firstWeekday + 7) % 7
        return (0..<42).map { first.adding($0 - offset) }
    }

    private var year: some View {
        let first = Day.calendar.dateInterval(of: .year, for: cursor)?.start ?? cursor
        return LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 6), count: 3), spacing: 6) {
            ForEach(0..<12, id: \.self) { index in
                let start = first.adding(months: index)
                Button {
                    cursor = clamp(start)
                    months = false
                } label: {
                    Text(start.formatted(.dateTime.month(.abbreviated).locale(Day.english)))
                }
                .buttonStyle(DayStyle(side: 50, wide: true, chosen: start == cursor.month))
                .disabled(start < Day.today.month || start > Day.last)
            }
        }
        .frame(height: 24 + 6 * Self.side + 12)
    }

    private var footer: some View {
        HStack {
            Text(distance).font(.callout).foregroundStyle(.secondary).monospacedDigit()
            Spacer()
            if clearable { Button("Never Expires") { done(nil) }.buttonStyle(QuietButtonStyle()) }
        }
        .padding(.leading, 9)
        .frame(minHeight: 28)
    }

    private var distance: String {
        let days = Day.count(from: .now, to: cursor)
        return days == 0 ? "Today" : days == 1 ? "Tomorrow" : "In \(days) days"
    }

    private func clamp(_ date: Date) -> Date { min(max(date, Day.today), Day.last) }

    private func reachable(_ step: Int) -> Bool {
        let target = cursor.adding(months: step * (months ? 12 : 1))
        return months
            ? Day.calendar.component(.year, from: target) >= Day.calendar.component(.year, from: Day.today)
                && Day.calendar.component(.year, from: target) <= Day.calendar.component(.year, from: Day.last)
            : target.month >= Day.today.month && target.month <= Day.last
    }

    private func go(_ step: Int) -> KeyPress.Result {
        guard reachable(step) else { return .ignored }
        cursor = clamp(cursor.adding(months: step * (months ? 12 : 1)))
        return .handled
    }

    private func move(_ direction: MoveCommandDirection) {
        let step = switch direction {
        case .left: -1
        case .right: 1
        case .up: months ? -3 : -7
        case .down: months ? 3 : 7
        @unknown default: 0
        }
        cursor = clamp(months ? cursor.adding(months: step) : cursor.adding(step))
    }
}

private struct DayStyle: ButtonStyle {
    let side: CGFloat
    var wide = false
    var chosen = false
    var today = false
    var marked = false
    @Environment(\.isEnabled) private var enabled
    @State private var hovered = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .fontWeight(chosen || today ? .semibold : .regular)
            .foregroundStyle(chosen ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
            .frame(maxWidth: wide ? .infinity : nil)
            .frame(width: wide ? nil : side, height: side)
            .background(
                chosen ? AnyShapeStyle(Color.accentFill) : AnyShapeStyle(.primary.opacity(hovered && enabled ? 0.12 : 0)),
                in: .capsule)
            .overlay {
                if marked && !chosen {
                    Capsule().strokeBorder(Color.accent, lineWidth: 2)
                } else if today && !chosen {
                    Capsule().strokeBorder(.primary.opacity(0.3))
                }
            }
            .contentShape(.capsule)
            .opacity(enabled ? 1 : 0.35)
            .onHover { hovered = $0 }
    }
}
