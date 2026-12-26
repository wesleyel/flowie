import Foundation

/// Flat Monday-first calendar grid cell with distinct `String` ID namespaces (`w-`, `l-`, `d-`)
/// so SwiftUI's `LazyVGrid` never collides weekday, leading-blank, and day `Int` identifiers.
public enum CalendarGridCell: Identifiable, Equatable, Sendable {
    case weekday(index: Int, symbol: String)
    case leading(index: Int)
    case day(Int)

    public var id: String {
        switch self {
        case .weekday(let index, _): return "w-\(index)"
        case .leading(let index): return "l-\(index)"
        case .day(let day): return "d-\(day)"
        }
    }

    public static func build(
        weekdaySymbols: [String],
        year: Int,
        month: Int,
        calendar: Calendar = Calendar(identifier: .gregorian)
    ) -> (leading: Int, days: Int, cells: [CalendarGridCell]) {
        var comps = DateComponents()
        comps.year = year
        comps.month = month
        comps.day = 1
        let (leading, days): (Int, Int)
        if let first = calendar.date(from: comps),
           let range = calendar.range(of: .day, in: .month, for: first) {
            let weekday = calendar.component(.weekday, from: first) // 1 = Sun, 2 = Mon, ..., 7 = Sat
            leading = (weekday + 5) % 7
            days = range.count
        } else {
            leading = 0
            days = 30
        }
        var cells: [CalendarGridCell] = []
        cells.reserveCapacity(weekdaySymbols.count + leading + days)
        for (index, symbol) in weekdaySymbols.enumerated() {
            cells.append(.weekday(index: index, symbol: symbol))
        }
        for index in 0..<leading {
            cells.append(.leading(index: index))
        }
        if days >= 1 {
            for day in 1...days {
                cells.append(.day(day))
            }
        }
        return (leading, days, cells)
    }
}

#if canImport(UIKit)
import SwiftUI
import UIKit
import FlowieFFI

/// Month calendar sheet showing existing journal pages (accent ring) and bullets mentioning dates
/// (accent dot beneath the day number). Tapping a day opens its journal page; long-pressing offers
/// searching mentions (`date:YYYY-MM-DD`).
public struct CalendarPickerSheet: View {
    private struct YearMonth: Equatable {
        var year: Int
        var month: Int

        mutating func step(_ delta: Int) {
            var total = year * 12 + (month - 1) + delta
            if total < 0 { total = 0 }
            year = total / 12
            month = (total % 12) + 1
        }
    }

    @ObservedObject var store: OutlineStore
    let selectedDay: String?
    let onSelectDay: (String) -> Void
    let onSearchMentions: (String) -> Void
    let onClose: () -> Void
    @StateObject private var displayedMonth: Local<YearMonth>

    public init(
        store: OutlineStore,
        selectedDay: String? = nil,
        onSelectDay: @escaping (String) -> Void,
        onSearchMentions: @escaping (String) -> Void = { _ in },
        onClose: @escaping () -> Void
    ) {
        self.store = store
        self.selectedDay = selectedDay
        self.onSelectDay = onSelectDay
        self.onSearchMentions = onSearchMentions
        self.onClose = onClose
        let seed = selectedDay ?? LaunchMemory.today
        let parts = seed.split(separator: "-").compactMap { Int($0) }
        let initial: YearMonth
        if parts.count == 3, (1...12).contains(parts[1]) {
            initial = YearMonth(year: parts[0], month: parts[1])
        } else {
            let todayParts = LaunchMemory.today.split(separator: "-").compactMap { Int($0) }
            initial = todayParts.count == 3
                ? YearMonth(year: todayParts[0], month: todayParts[1])
                : YearMonth(year: 2026, month: 1)
        }
        _displayedMonth = StateObject(wrappedValue: Local(initial))
    }

    private var calendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.locale = .autoupdatingCurrent
        cal.timeZone = .current
        return cal
    }

    /// Weekday headers ordered Monday through Sunday, matching desktop Flowie's calendar.
    private var weekdaySymbols: [String] {
        let symbols = calendar.shortStandaloneWeekdaySymbols
        guard symbols.count == 7 else { return ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] }
        return Array(symbols[1...6]) + [symbols[0]]
    }

    private var monthTitle: String {
        var comps = DateComponents()
        comps.year = displayedMonth.value.year
        comps.month = displayedMonth.value.month
        comps.day = 1
        guard let date = calendar.date(from: comps) else {
            return String(format: "%04d-%02d", displayedMonth.value.year, displayedMonth.value.month)
        }
        return date.formatted(.dateTime.year().month(.wide))
    }

    private func formatDay(_ day: Int) -> String {
        String(format: "%04d-%02d-%02d", displayedMonth.value.year, displayedMonth.value.month, day)
    }

    public var body: some View {
        let _ = store.revision
        let marks = store.calendarMarks()
        let journalSet = Set(marks.journalDays)
        let datedCounts = Dictionary(uniqueKeysWithValues: marks.datedCounts.map { ($0.date, Int($0.count)) })
        let today = LaunchMemory.today
        let grid = CalendarGridCell.build(
            weekdaySymbols: weekdaySymbols,
            year: displayedMonth.value.year,
            month: displayedMonth.value.month,
            calendar: calendar
        )
        let columns = Array(repeating: GridItem(.flexible(), spacing: 4), count: 7)

        return NavigationStack {
            ScrollView {
                VStack(spacing: 16) {
                    HStack {
                        Button {
                            withAnimation(Motion.standardAnimation) {
                                displayedMonth.value.step(-1)
                            }
                        } label: {
                            Image(systemName: "chevron.left")
                                .font(.body.weight(.semibold))
                                .foregroundStyle(Color(uiColor: FlowieTheme.text))
                                .offset(x: -1)
                                .frame(width: 36, height: 36)
                                .background(Circle().fill(Color(uiColor: FlowieTheme.surface)))
                                .overlay(Circle().strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1))
                                .tapTarget()
                        }
                        .accessibilityLabel(NSLocalizedString("Previous Month", comment: "Calendar month navigation button"))

                        Spacer()

                        Button {
                            let parts = today.split(separator: "-").compactMap { Int($0) }
                            if parts.count == 3 {
                                withAnimation(Motion.standardAnimation) {
                                    displayedMonth.value = YearMonth(year: parts[0], month: parts[1])
                                }
                            }
                        } label: {
                            Text(monthTitle)
                                .font(.headline)
                                .foregroundStyle(Color(uiColor: FlowieTheme.text))
                                .tapTarget()
                        }
                        .buttonStyle(.plain)

                        Spacer()

                        Button {
                            withAnimation(Motion.standardAnimation) {
                                displayedMonth.value.step(1)
                            }
                        } label: {
                            Image(systemName: "chevron.right")
                                .font(.body.weight(.semibold))
                                .foregroundStyle(Color(uiColor: FlowieTheme.text))
                                .offset(x: 1)
                                .frame(width: 36, height: 36)
                                .background(Circle().fill(Color(uiColor: FlowieTheme.surface)))
                                .overlay(Circle().strokeBorder(Color(uiColor: FlowieTheme.stroke), lineWidth: 1))
                                .tapTarget()
                        }
                        .accessibilityLabel(NSLocalizedString("Next Month", comment: "Calendar month navigation button"))
                    }
                    .padding(.horizontal, 4)

                    LazyVGrid(columns: columns, spacing: 8) {
                        ForEach(grid.cells) { cell in
                            switch cell {
                            case .weekday(_, let name):
                                Text(name)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                                    .frame(maxWidth: .infinity)
                            case .leading:
                                Color.clear.frame(height: 44)
                            case .day(let day):
                                let date = formatDay(day)
                                let isSelected = date == selectedDay
                                let isToday = date == today
                                let hasJournal = journalSet.contains(date)
                                let mentions = datedCounts[date] ?? 0
                                CalendarDayCell(
                                    day: day,
                                    date: date,
                                    isSelected: isSelected,
                                    isToday: isToday,
                                    hasJournal: hasJournal,
                                    mentions: mentions,
                                    onSelect: {
                                        onSelectDay(date)
                                    },
                                    onSearchMentions: {
                                        onSearchMentions(date)
                                    }
                                )
                            }
                        }
                    }
                }
                .padding(.horizontal, 20)
                .padding(.top, 12)
                .padding(.bottom, 16)
            }
            .scrollIndicators(.hidden)
            .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
            .navigationTitle(NSLocalizedString("Choose Date", comment: "Title of the calendar date picker sheet"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button(NSLocalizedString("Today", comment: "Calendar button to open today's journal")) {
                        onSelectDay(today)
                    }
                    .foregroundStyle(Color(uiColor: FlowieTheme.accent))
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(NSLocalizedString("Done", comment: "Closes a sheet"), systemImage: "xmark", action: onClose)
                }
            }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(FlowieTheme.sheetCornerRadius)
        .presentationBackground(Color(uiColor: FlowieTheme.bg))
    }
}

private struct CalendarDayCell: View {
    let day: Int
    let date: String
    let isSelected: Bool
    let isToday: Bool
    let hasJournal: Bool
    let mentions: Int
    let onSelect: () -> Void
    let onSearchMentions: () -> Void

    private var numberForeground: Color {
        if isSelected { return Color(uiColor: FlowieTheme.onAccent) }
        if isToday { return Color(uiColor: FlowieTheme.accent) }
        return Color(uiColor: FlowieTheme.text)
    }

    var body: some View {
        Button(action: onSelect) {
            VStack(spacing: 3) {
                Text("\(day)")
                    .font(.subheadline.weight(isToday || isSelected ? .semibold : .regular).monospacedDigit())
                    .foregroundStyle(numberForeground)
                    .frame(width: 34, height: 34)
                    .background {
                        if isSelected {
                            Circle().fill(Color(uiColor: FlowieTheme.accent))
                        } else if isToday {
                            Circle().fill(Color(uiColor: FlowieTheme.accentSoft))
                        }
                    }
                    .overlay {
                        if hasJournal && !isSelected {
                            Circle().strokeBorder(Color(uiColor: FlowieTheme.accent), lineWidth: 1.5)
                        }
                    }

                Circle()
                    .fill(mentions > 0 ? Color(uiColor: FlowieTheme.accent) : Color.clear)
                    .frame(width: 4, height: 4)
            }
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(accessibilityText)
        .contextMenu {
            Button(NSLocalizedString("Open Journal", comment: "Calendar context menu item"), systemImage: "book.pages") {
                onSelect()
            }
            Button(NSLocalizedString("Search Mentions", comment: "Calendar context menu item"), systemImage: "magnifyingglass") {
                onSearchMentions()
            }
        }
    }

    private var accessibilityText: String {
        var parts = [DayNames.subtitle(date) ?? date]
        if hasJournal {
            parts.append(NSLocalizedString("Has journal entry", comment: "VoiceOver calendar day status"))
        }
        if mentions > 0 {
            parts.append(String.localizedStringWithFormat(NSLocalizedString("%lld mentions", comment: "VoiceOver calendar day mention count"), mentions))
        }
        return parts.joined(separator: ", ")
    }
}
#endif
