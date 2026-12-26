#if canImport(UIKit)
import UIKit
import FlowieFFI

/// Actions triggered by confirming an item in `InlineCompletionView`.
enum InlineCompletionAction {
    case kind(String)
    case format(TextFormat)
    case color(UInt8?)
    case insertText(String)
    case pickDate
    case note
    case duplicate
    case mirror
    case image
    case moveTo
    case star
    case complete
    case delete
    case template(String)
    case linkBullet(BulletView)
    case createPageAndLink(String)
    case tag(String)
}

/// One row displayed in `InlineCompletionView`.
struct InlineCompletionItem {
    let id: String
    let title: String
    let subtitle: String?
    let badge: String?
    let image: UIImage?
    let tintColor: UIColor?
    let action: InlineCompletionAction
}

/// Built-in `/` and `、` slash commands, searched alongside user templates.
enum SlashCatalog {
    struct Entry {
        let id: String
        let title: String
        let subtitle: String?
        let aliases: String
        let image: UIImage?
        let tintColor: UIColor?
        let action: InlineCompletionAction
    }

    static func entries() -> [Entry] {
        var list: [Entry] = [
            Entry(id: "h1", title: BlockKindOption.h1.title, subtitle: "/h1", aliases: "heading 1 title 标题1 一级标题", image: UIImage(systemName: BlockKindOption.h1.symbol), tintColor: FlowieTheme.text, action: .kind("h1")),
            Entry(id: "h2", title: BlockKindOption.h2.title, subtitle: "/h2", aliases: "heading 2 标题2 二级标题", image: UIImage(systemName: BlockKindOption.h2.symbol), tintColor: FlowieTheme.text, action: .kind("h2")),
            Entry(id: "h3", title: BlockKindOption.h3.title, subtitle: "/h3", aliases: "heading 3 标题3 三级标题", image: UIImage(systemName: BlockKindOption.h3.symbol), tintColor: FlowieTheme.text, action: .kind("h3")),
            Entry(id: "todo", title: BlockKindOption.todo.title, subtitle: "/todo", aliases: "checkbox task check 待办 任务 复选框", image: UIImage(systemName: BlockKindOption.todo.symbol), tintColor: FlowieTheme.text, action: .kind("todo")),
            Entry(id: "bullet", title: BlockKindOption.bullet.title, subtitle: "/bullet", aliases: "list item normal 列表 条目 圆点", image: UIImage(systemName: BlockKindOption.bullet.symbol), tintColor: FlowieTheme.text, action: .kind("bullet")),
            Entry(id: "numbered", title: BlockKindOption.numbered.title, subtitle: "/numbered", aliases: "ordered list number 有序 编号 数字", image: UIImage(systemName: BlockKindOption.numbered.symbol), tintColor: FlowieTheme.text, action: .kind("numbered")),
            Entry(id: "quote", title: BlockKindOption.quote.title, subtitle: "/quote", aliases: "blockquote 引用 引文", image: UIImage(systemName: BlockKindOption.quote.symbol), tintColor: FlowieTheme.text, action: .kind("quote")),
            Entry(id: "code", title: BlockKindOption.code.title, subtitle: "/code", aliases: "code_block pre monospace 代码 代码块", image: UIImage(systemName: BlockKindOption.code.symbol), tintColor: FlowieTheme.text, action: .kind("code")),
            Entry(id: "paragraph", title: BlockKindOption.paragraph.title, subtitle: "/paragraph", aliases: "text plain 正文 段落", image: UIImage(systemName: BlockKindOption.paragraph.symbol), tintColor: FlowieTheme.text, action: .kind("paragraph")),

            Entry(id: "math", title: TextFormat.math.title, subtitle: "/math", aliases: "latex formula equation katex 公式 数学 行内公式", image: UIImage(systemName: TextFormat.math.symbol), tintColor: FlowieTheme.accent, action: .format(.math)),
            Entry(id: "display", title: TextFormat.displayMath.title, subtitle: "/display", aliases: "display_math latex block equation 块级公式 独立公式", image: UIImage(systemName: TextFormat.displayMath.symbol), tintColor: FlowieTheme.accent, action: .format(.displayMath)),
            Entry(id: "bold", title: TextFormat.bold.title, subtitle: "/bold", aliases: "strong 加粗 粗体", image: UIImage(systemName: TextFormat.bold.symbol), tintColor: FlowieTheme.text, action: .format(.bold)),
            Entry(id: "italic", title: TextFormat.italic.title, subtitle: "/italic", aliases: "emphasis 斜体", image: UIImage(systemName: TextFormat.italic.symbol), tintColor: FlowieTheme.text, action: .format(.italic)),
            Entry(id: "strikethrough", title: TextFormat.strikethrough.title, subtitle: "/strikethrough", aliases: "strike 删除线", image: UIImage(systemName: TextFormat.strikethrough.symbol), tintColor: FlowieTheme.text, action: .format(.strikethrough)),
            Entry(id: "highlight", title: TextFormat.highlight.title, subtitle: "/highlight", aliases: "mark 高亮 标记", image: UIImage(systemName: TextFormat.highlight.symbol), tintColor: FlowieTheme.text, action: .format(.highlight)),
            Entry(id: "inline_code", title: TextFormat.code.title, subtitle: "/inline_code", aliases: "code 行内代码", image: UIImage(systemName: TextFormat.code.symbol), tintColor: FlowieTheme.text, action: .format(.code)),
            Entry(id: "link", title: TextFormat.link.title, subtitle: "/link", aliases: "url reference 链接", image: UIImage(systemName: TextFormat.link.symbol), tintColor: FlowieTheme.text, action: .format(.link)),

            Entry(id: "today", title: NSLocalizedString("Today’s Date", comment: "Slash command: insert today's ISO date"), subtitle: "/today", aliases: "now 今天 今日", image: UIImage(systemName: "sun.max"), tintColor: FlowieTheme.date, action: .insertText("\(LaunchMemory.today) ")),
            Entry(id: "tomorrow", title: NSLocalizedString("Tomorrow’s Date", comment: "Slash command: insert tomorrow's ISO date"), subtitle: "/tomorrow", aliases: "next day 明天 明日", image: UIImage(systemName: "sunrise"), tintColor: FlowieTheme.date, action: .insertText("\(LaunchMemory.day(LaunchMemory.today, offset: 1)) ")),
            Entry(id: "date", title: NSLocalizedString("Choose Date…", comment: "Slash command: pick and insert an ISO date"), subtitle: "/date", aliases: "calendar 日期 日历", image: UIImage(systemName: "calendar"), tintColor: FlowieTheme.date, action: .pickDate),

            Entry(id: "note", title: NSLocalizedString("Note", comment: "Menu item and title of the sheet with a bullet's note"), subtitle: "/note", aliases: "comment description 备注 笔记", image: UIImage(systemName: "note.text"), tintColor: FlowieTheme.text, action: .note),
            Entry(id: "duplicate", title: NSLocalizedString("Duplicate", comment: "Menu item: duplicate bullet"), subtitle: "/duplicate", aliases: "clone copy 副本 复制", image: UIImage(systemName: "plus.square.on.square"), tintColor: FlowieTheme.text, action: .duplicate),
            Entry(id: "mirror", title: NSLocalizedString("Insert Mirror…", comment: "Slash command: insert a live mirror of another bullet"), subtitle: "/mirror", aliases: "clone live copy 镜像 引用块", image: UIImage(systemName: "square.on.square"), tintColor: FlowieTheme.accent, action: .mirror),
            Entry(id: "image", title: NSLocalizedString("Insert Image…", comment: "Slash command: pick and insert an image"), subtitle: "/image", aliases: "picture photo 图片 照片 插图", image: UIImage(systemName: "photo.badge.plus"), tintColor: FlowieTheme.text, action: .image),
            Entry(id: "moveto", title: NSLocalizedString("Move To…", comment: "Menu item"), subtitle: "/moveto", aliases: "move relocate 移动 移动到", image: UIImage(systemName: "arrow.turn.down.right"), tintColor: FlowieTheme.text, action: .moveTo),
            Entry(id: "star", title: NSLocalizedString("Toggle Star", comment: "Slash command: star or unstar bullet"), subtitle: "/star", aliases: "favorite bookmark 星标 收藏", image: UIImage(systemName: "star"), tintColor: FlowieTheme.text, action: .star),
            Entry(id: "complete", title: NSLocalizedString("Complete", comment: "Keyboard bar button"), subtitle: "/complete", aliases: "done check finish 完成 勾选", image: UIImage(systemName: "checkmark.circle"), tintColor: FlowieTheme.text, action: .complete),
            Entry(id: "delete", title: NSLocalizedString("Delete", comment: "Menu item: move a bullet to Recently Deleted"), subtitle: "/delete", aliases: "remove trash 删除", image: UIImage(systemName: "trash"), tintColor: FlowieTheme.danger, action: .delete),
        ]

        let colorAliases: [TextColorOption: (id: String, aliases: String)] = [
            .red: ("red", "color 红色 红"),
            .orange: ("orange", "color 橙色 橙"),
            .yellow: ("yellow", "color 黄色 黄"),
            .green: ("green", "color 绿色 绿"),
            .blue: ("blue", "color 蓝色 蓝"),
            .purple: ("purple", "color 紫色 紫"),
            .gray: ("gray", "color grey 灰色 灰"),
            .clear: ("clear", "color default reset 默认 清除颜色"),
        ]
        for option in TextColorOption.allCases {
            if let meta = colorAliases[option] {
                list.append(Entry(
                    id: meta.id,
                    title: option == .clear ? NSLocalizedString("Clear Color", comment: "Slash command: clear custom text color") : option.title,
                    subtitle: "/\(meta.id)",
                    aliases: meta.aliases,
                    image: option.swatchImage,
                    tintColor: option.colorIndex == nil ? FlowieTheme.muted : nil,
                    action: .color(option.colorIndex)
                ))
            }
        }
        return list
    }

    static func filter(query: String, templates: [TemplateView]) -> [InlineCompletionItem] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        var exactAbbrMatches: [InlineCompletionItem] = []
        var prefixMatches: [InlineCompletionItem] = []
        var containsMatches: [InlineCompletionItem] = []

        let templateLabel = NSLocalizedString("Template", comment: "Subtitle for user templates in slash menu")
        for tpl in templates {
            guard let rank = tpl.slashMatchRank(query: q, templateLabel: templateLabel) else { continue }
            let item = InlineCompletionItem(
                id: "tpl:\(tpl.bullet.id)",
                title: tpl.displayTitle,
                subtitle: tpl.slashSubtitle(templateLabel: templateLabel),
                badge: nil,
                image: UIImage(systemName: "doc.on.doc"),
                tintColor: FlowieTheme.accent,
                action: .template(tpl.bullet.id)
            )
            switch rank {
            case 0:
                exactAbbrMatches.append(item)
            case 1:
                prefixMatches.append(item)
            default:
                containsMatches.append(item)
            }
        }

        for entry in entries() {
            let lowerTitle = entry.title.lowercased()
            let lowerAliases = entry.aliases.lowercased()
            let item = InlineCompletionItem(
                id: entry.id,
                title: entry.title,
                subtitle: entry.subtitle,
                badge: nil,
                image: entry.image,
                tintColor: entry.tintColor,
                action: entry.action
            )
            if q.isEmpty {
                prefixMatches.append(item)
            } else if entry.id.hasPrefix(q) || lowerTitle.hasPrefix(q) || lowerAliases.split(separator: " ").contains(where: { $0.hasPrefix(q) }) {
                prefixMatches.append(item)
            } else if entry.id.contains(q) || lowerTitle.contains(q) || lowerAliases.contains(q) {
                containsMatches.append(item)
            }
        }

        return exactAbbrMatches + prefixMatches + containsMatches
    }
}

/// Floating card pinned above the keyboard / accessory bar for `/`, `[[`, `#`, and `@` completions.
final class InlineCompletionView: UIView, UITableViewDataSource, UITableViewDelegate {
    static let maxVisibleHeight: CGFloat = 220
    private static let rowHeight: CGFloat = 44

    var onConfirm: ((InlineCompletionItem, InlineTrigger) -> Void)?

    private let card = UIView()
    private let tableView = UITableView(frame: .zero, style: .plain)
    private var heightConstraint: NSLayoutConstraint!

    private(set) var items: [InlineCompletionItem] = []
    private(set) var activeTrigger: InlineTrigger?
    private(set) var selectedIndex = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        isHidden = true
        translatesAutoresizingMaskIntoConstraints = false

        layer.shadowColor = UIColor(red: 28 / 255, green: 27 / 255, blue: 34 / 255, alpha: 1).cgColor
        layer.shadowOffset = CGSize(width: 0, height: 8)
        layer.shadowRadius = 20
        updateAppearance()

        card.backgroundColor = FlowieTheme.surface
        card.layer.cornerRadius = 18
        card.layer.cornerCurve = .continuous
        card.layer.borderWidth = 1
        card.layer.borderColor = FlowieTheme.stroke.cgColor
        card.clipsToBounds = true
        card.translatesAutoresizingMaskIntoConstraints = false
        addSubview(card)

        tableView.backgroundColor = .clear
        tableView.separatorStyle = .none
        tableView.rowHeight = Self.rowHeight
        tableView.showsVerticalScrollIndicator = true
        tableView.keyboardDismissMode = .none
        tableView.dataSource = self
        tableView.delegate = self
        tableView.register(CompletionCell.self, forCellReuseIdentifier: "CompletionCell")
        tableView.translatesAutoresizingMaskIntoConstraints = false
        card.addSubview(tableView)

        heightConstraint = heightAnchor.constraint(equalToConstant: 0)
        NSLayoutConstraint.activate([
            heightConstraint,
            card.topAnchor.constraint(equalTo: topAnchor),
            card.leadingAnchor.constraint(equalTo: leadingAnchor),
            card.trailingAnchor.constraint(equalTo: trailingAnchor),
            card.bottomAnchor.constraint(equalTo: bottomAnchor),
            tableView.topAnchor.constraint(equalTo: card.topAnchor, constant: 4),
            tableView.leadingAnchor.constraint(equalTo: card.leadingAnchor),
            tableView.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            tableView.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -4),
        ])

        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.updateAppearance()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    private func updateAppearance() {
        card.layer.borderColor = FlowieTheme.stroke.cgColor
        layer.shadowOpacity = traitCollection.userInterfaceStyle == .dark ? 0 : 0.09
    }

    func show(items: [InlineCompletionItem], trigger: InlineTrigger) {
        guard !items.isEmpty else {
            hide()
            return
        }
        let sameKind = activeTrigger?.kind == trigger.kind && activeTrigger?.start == trigger.start
        let previousID = (sameKind && items.indices.contains(selectedIndex)) ? self.items[safe: selectedIndex]?.id : nil
        self.items = items
        self.activeTrigger = trigger
        if let previousID, let preserved = items.firstIndex(where: { $0.id == previousID }) {
            selectedIndex = preserved
        } else {
            selectedIndex = 0
        }
        let contentHeight = CGFloat(items.count) * Self.rowHeight + 8
        heightConstraint.constant = min(Self.maxVisibleHeight, contentHeight)
        tableView.isScrollEnabled = contentHeight > Self.maxVisibleHeight
        tableView.reloadData()
        scrollToSelected(animated: false)
        isHidden = false
    }

    func hide() {
        guard !isHidden || !items.isEmpty else { return }
        isHidden = true
        items = []
        activeTrigger = nil
        selectedIndex = 0
    }

    func moveSelection(delta: Int) {
        guard !isHidden, !items.isEmpty else { return }
        let count = items.count
        selectedIndex = ((selectedIndex + delta) % count + count) % count
        tableView.reloadData()
        scrollToSelected(animated: !Motion.isReduced)
    }

    @discardableResult
    func confirmSelection() -> Bool {
        guard !isHidden, items.indices.contains(selectedIndex), let trigger = activeTrigger else { return false }
        let chosen = items[selectedIndex]
        hide()
        onConfirm?(chosen, trigger)
        return true
    }

    private func scrollToSelected(animated: Bool) {
        guard items.indices.contains(selectedIndex) else { return }
        tableView.scrollToRow(at: IndexPath(row: selectedIndex, section: 0), at: .none, animated: animated)
    }

    // MARK: UITableViewDataSource & Delegate

    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        items.count
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier: "CompletionCell", for: indexPath) as! CompletionCell
        let item = items[indexPath.row]
        cell.configure(item: item, active: indexPath.row == selectedIndex)
        return cell
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: false)
        guard items.indices.contains(indexPath.row), let trigger = activeTrigger else { return }
        let chosen = items[indexPath.row]
        hide()
        onConfirm?(chosen, trigger)
    }
}

private final class CompletionCell: UITableViewCell {
    private let pill = UIView()
    private let iconView = UIImageView()
    private let titleLabel = UILabel()
    private let subtitleLabel = UILabel()
    private let badgeLabel = UILabel()

    override init(style: UITableViewCell.CellStyle, reuseIdentifier: String?) {
        super.init(style: style, reuseIdentifier: reuseIdentifier)
        backgroundColor = .clear
        selectionStyle = .none

        pill.layer.cornerRadius = 11
        pill.layer.cornerCurve = .continuous
        pill.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(pill)

        iconView.contentMode = .scaleAspectFit
        iconView.preferredSymbolConfiguration = UIImage.SymbolConfiguration(pointSize: 15, weight: .medium)
        iconView.translatesAutoresizingMaskIntoConstraints = false

        titleLabel.font = .systemFont(ofSize: 15, weight: .medium)
        titleLabel.textColor = FlowieTheme.text
        titleLabel.lineBreakMode = .byTruncatingTail

        subtitleLabel.font = .systemFont(ofSize: 12)
        subtitleLabel.textColor = FlowieTheme.muted
        subtitleLabel.lineBreakMode = .byTruncatingMiddle

        let textStack = UIStackView(arrangedSubviews: [titleLabel, subtitleLabel])
        textStack.axis = .vertical
        textStack.spacing = 1
        textStack.translatesAutoresizingMaskIntoConstraints = false

        badgeLabel.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        badgeLabel.textColor = FlowieTheme.muted
        badgeLabel.setContentHuggingPriority(.required, for: .horizontal)
        badgeLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        badgeLabel.translatesAutoresizingMaskIntoConstraints = false

        pill.addSubview(iconView)
        pill.addSubview(textStack)
        pill.addSubview(badgeLabel)

        NSLayoutConstraint.activate([
            pill.topAnchor.constraint(equalTo: contentView.topAnchor, constant: 2),
            pill.bottomAnchor.constraint(equalTo: contentView.bottomAnchor, constant: -2),
            pill.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 6),
            pill.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -6),

            iconView.leadingAnchor.constraint(equalTo: pill.leadingAnchor, constant: 10),
            iconView.centerYAnchor.constraint(equalTo: pill.centerYAnchor),
            iconView.widthAnchor.constraint(equalToConstant: 20),
            iconView.heightAnchor.constraint(equalToConstant: 20),

            textStack.leadingAnchor.constraint(equalTo: iconView.trailingAnchor, constant: 10),
            textStack.centerYAnchor.constraint(equalTo: pill.centerYAnchor),
            textStack.trailingAnchor.constraint(lessThanOrEqualTo: badgeLabel.leadingAnchor, constant: -8),

            badgeLabel.trailingAnchor.constraint(equalTo: pill.trailingAnchor, constant: -10),
            badgeLabel.centerYAnchor.constraint(equalTo: pill.centerYAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }

    func configure(item: InlineCompletionItem, active: Bool) {
        pill.backgroundColor = active ? FlowieTheme.accentSoft : .clear
        iconView.image = item.image
        iconView.tintColor = item.tintColor ?? (active ? FlowieTheme.accent : FlowieTheme.muted)
        titleLabel.text = item.title
        titleLabel.textColor = active ? FlowieTheme.accent : FlowieTheme.text
        if let sub = item.subtitle, !sub.isEmpty {
            subtitleLabel.text = sub
            subtitleLabel.isHidden = false
        } else {
            subtitleLabel.text = nil
            subtitleLabel.isHidden = true
        }
        if let badge = item.badge, !badge.isEmpty {
            badgeLabel.text = badge
            badgeLabel.isHidden = false
        } else {
            badgeLabel.text = nil
            badgeLabel.isHidden = true
        }
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
}
#endif
