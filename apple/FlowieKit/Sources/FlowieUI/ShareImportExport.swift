#if canImport(UIKit)
import SwiftUI
import UIKit
import UniformTypeIdentifiers
import FlowieFFI

/// Shared UTType helper for `.flowie` share packages (`flowie.spokey.cn.package`).
public enum FlowieDocumentTypes {
    public static let packageIdentifier = "flowie.spokey.cn.package"

    public static var flowiePackage: UTType {
        if Bundle.main.object(forInfoDictionaryKey: "UTExportedTypeDeclarations") != nil {
            return UTType(exportedAs: packageIdentifier, conformingTo: .data)
        }
        return UTType(packageIdentifier) ?? UTType(filenameExtension: "flowie", conformingTo: .data) ?? .data
    }

    public static var importableTypes: [UTType] {
        [flowiePackage, .plainText, .utf8PlainText, .xml, .data]
    }
}

private struct ExportedFileItem: Identifiable {
    let id = UUID()
    let url: URL
    let cleanupDirectory: URL
}

/// Export sheet: exports the current page or whole outline as `.flowie`, `.md`, `.txt`, or `.opml`,
/// writing to a sanitized temporary file URL and presenting `UIActivityViewController`.
public struct ExportSheet: View {
    public enum Kind: String, CaseIterable {
        case package
        case markdown
        case plainText
        case opml

        var title: String {
            switch self {
            case .package: return NSLocalizedString("Flowie Package (.flowie)", comment: "Export format option")
            case .markdown: return NSLocalizedString("Markdown (.md)", comment: "Export format option")
            case .plainText: return NSLocalizedString("Plain Text (.txt)", comment: "Export format option")
            case .opml: return NSLocalizedString("OPML (.opml)", comment: "Export format option")
            }
        }

        var fileExtension: String {
            switch self {
            case .package: return "flowie"
            case .markdown: return "md"
            case .plainText: return "txt"
            case .opml: return "opml"
            }
        }

        var textFormat: ExportFormat? {
            switch self {
            case .package: return nil
            case .markdown: return .markdown
            case .plainText: return .plainText
            case .opml: return .opml
            }
        }
    }

    @ObservedObject var store: OutlineStore
    let pageRoot: String?
    let pageTitle: String
    let onClose: () -> Void

    @StateObject private var selectedKind = Local<Kind>(.package)
    @StateObject private var exportWholeOutline = Local(false)
    @StateObject private var includeCompletion = Local(true)
    @StateObject private var includeNotes = Local(true)
    @StateObject private var includeImages = Local(true)
    @AppStorage("export.authorName") private var authorName = ""
    @StateObject private var exportedItem = Local<ExportedFileItem?>(nil)
    @StateObject private var exportError = Local<String?>(nil)

    public init(store: OutlineStore, pageRoot: String?, pageTitle: String, onClose: @escaping () -> Void) {
        self.store = store
        self.pageRoot = pageRoot
        self.pageTitle = pageTitle
        self.onClose = onClose
    }

    private var effectiveRoot: String? {
        exportWholeOutline.value ? nil : pageRoot
    }

    private var baseFilename: String {
        let raw = (effectiveRoot == nil ? "Flowie" : pageTitle).trimmingCharacters(in: .whitespacesAndNewlines)
        let invalid = CharacterSet(charactersIn: "/\\:?%*|\"<>")
        let cleaned = raw.components(separatedBy: invalid).joined(separator: "-").trimmingCharacters(in: .whitespacesAndNewlines)
        return cleaned.isEmpty ? "Flowie" : String(cleaned.prefix(64))
    }

    private func performExport() {
        exportError.value = nil
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-export-\(UUID().uuidString)")
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let kind = selectedKind.value
            let fileURL = dir.appendingPathComponent("\(baseFilename).\(kind.fileExtension)")
            if let format = kind.textFormat {
                let content = try store.outline.exportText(format: format, root: effectiveRoot)
                try Data(content.utf8).write(to: fileURL, options: .atomic)
            } else {
                try store.outline.exportPackageToPath(
                    root: effectiveRoot,
                    destPath: fileURL.path,
                    includeCompletion: includeCompletion.value,
                    includeNotes: includeNotes.value,
                    includeImages: includeImages.value,
                    authorName: authorName
                )
            }
            exportedItem.value = ExportedFileItem(url: fileURL, cleanupDirectory: dir)
        } catch {
            try? FileManager.default.removeItem(at: dir)
            exportError.value = String(describing: error)
        }
    }

    public var body: some View {
        NavigationStack {
            Form {
                if pageRoot != nil {
                    Section(NSLocalizedString("Scope", comment: "Export scope section")) {
                        Picker(NSLocalizedString("Scope", comment: "Export scope picker"), selection: $exportWholeOutline.value) {
                            Text(pageTitle).tag(false)
                            Text(NSLocalizedString("Entire Outline", comment: "Export whole outline option")).tag(true)
                        }
                        .pickerStyle(.segmented)
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }
                }

                Section(NSLocalizedString("Format", comment: "Export format section")) {
                    ForEach(Kind.allCases, id: \.self) { kind in
                        Button {
                            selectedKind.value = kind
                        } label: {
                            HStack {
                                Text(kind.title)
                                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                                Spacer()
                                if selectedKind.value == kind {
                                    Image(systemName: "checkmark")
                                        .foregroundStyle(Color(uiColor: FlowieTheme.accent))
                                        .fontWeight(.semibold)
                                }
                            }
                        }
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }
                }

                if selectedKind.value == .package {
                    Section(NSLocalizedString("Package Options", comment: "Flowie package export options")) {
                        Toggle(NSLocalizedString("Include completion state", comment: "Package export toggle"), isOn: $includeCompletion.value)
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                        Toggle(NSLocalizedString("Include notes", comment: "Package export toggle"), isOn: $includeNotes.value)
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                        Toggle(NSLocalizedString("Include images", comment: "Package export toggle"), isOn: $includeImages.value)
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                        TextField(NSLocalizedString("Author name (optional)", comment: "Package export author field"), text: $authorName)
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }
                }

                if let error = exportError.value {
                    Section {
                        Text(error)
                            .font(.footnote)
                            .foregroundStyle(Color(uiColor: FlowieTheme.danger))
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }
                }

                Section {
                    Button {
                        performExport()
                    } label: {
                        Label(NSLocalizedString("Export & Share…", comment: "Primary export share button"), systemImage: "square.and.arrow.up")
                            .frame(maxWidth: .infinity, alignment: .center)
                            .fontWeight(.semibold)
                    }
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
            .navigationTitle(NSLocalizedString("Export / Share", comment: "Title of the Export sheet"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(NSLocalizedString("Cancel", comment: "Closes a sheet"), systemImage: "xmark", action: onClose)
                }
            }
            .sheet(item: $exportedItem.value) { item in
                ActivityShareView(url: item.url) {
                    let cleanup = item.cleanupDirectory
                    exportedItem.value = nil
                    try? FileManager.default.removeItem(at: cleanup)
                    onClose()
                }
            }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .presentationCornerRadius(FlowieTheme.sheetCornerRadius)
        .presentationBackground(Color(uiColor: FlowieTheme.bg))
    }
}

private struct ActivityShareView: UIViewControllerRepresentable {
    let url: URL
    let onComplete: () -> Void

    func makeUIViewController(context: Context) -> UIActivityViewController {
        let vc = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        vc.completionWithItemsHandler = { _, _, _, _ in
            onComplete()
        }
        return vc
    }

    func updateUIViewController(_ uiViewController: UIActivityViewController, context: Context) {}
}

/// Document picker importing `.flowie` packages (via `PackageImportSheet`) or `.md`/`.txt`/`.opml` text.
public struct ImportDocumentPicker: UIViewControllerRepresentable {
    let store: OutlineStore
    let resolveTargetParent: () -> (parent: String?, title: String?)
    let onDismiss: () -> Void

    public init(store: OutlineStore, resolveTargetParent: @escaping () -> (parent: String?, title: String?), onDismiss: @escaping () -> Void) {
        self.store = store
        self.resolveTargetParent = resolveTargetParent
        self.onDismiss = onDismiss
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(store: store, resolveTargetParent: resolveTargetParent, onDismiss: onDismiss)
    }

    public func makeUIViewController(context: Context) -> UIDocumentPickerViewController {
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: FlowieDocumentTypes.importableTypes, asCopy: true)
        picker.allowsMultipleSelection = false
        picker.delegate = context.coordinator
        return picker
    }

    public func updateUIViewController(_ uiViewController: UIDocumentPickerViewController, context: Context) {}

    @MainActor
    public final class Coordinator: NSObject, UIDocumentPickerDelegate {
        let store: OutlineStore
        let resolveTargetParent: () -> (parent: String?, title: String?)
        let onDismiss: () -> Void

        init(store: OutlineStore, resolveTargetParent: @escaping () -> (parent: String?, title: String?), onDismiss: @escaping () -> Void) {
            self.store = store
            self.resolveTargetParent = resolveTargetParent
            self.onDismiss = onDismiss
        }

        public nonisolated func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
            Task { @MainActor in
                defer { self.onDismiss() }
                guard let url = urls.first else { return }
                let target = self.resolveTargetParent()
                let isPackageExt = url.pathExtension.lowercased() == "flowie"
                if isPackageExt || (try? self.store.outline.inspectPackageAtPath(path: url.path)) != nil {
                    self.store.openImportedPackage(url, targetParent: target.parent, targetPageTitle: target.title)
                    return
                }
                let accessing = url.startAccessingSecurityScopedResource()
                defer { if accessing { url.stopAccessingSecurityScopedResource() } }
                do {
                    let data = try Data(contentsOf: url)
                    guard let content = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .unicode) else {
                        self.store.problem = NSLocalizedString("Couldn’t decode file as UTF-8 text.", comment: "Import error")
                        return
                    }
                    self.store.importText(content, parent: target.parent)
                } catch {
                    self.store.problem = String(describing: error)
                }
            }
        }

        public nonisolated func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
            Task { @MainActor in
                self.onDismiss()
            }
        }
    }
}

/// Preview and 3-way merge conflict resolution sheet for `.flowie` packages.
public struct PackageImportSheet: View {
    @ObservedObject var store: OutlineStore
    let item: PendingPackageImport

    @StateObject private var keepCompletion = Local(true)
    @StateObject private var takeTheirs = Local<Set<String>>([])

    public init(store: OutlineStore, item: PendingPackageImport) {
        self.store = store
        self.item = item
    }

    private var inspection: PackageInspection {
        item.inspection
    }

    private var activeUpdate: PackageUpdatePreview? {
        guard let update = inspection.update else { return nil }
        let hasChanges = (update.changed + update.added + update.removed) > 0 || !update.conflicts.isEmpty
        return hasChanges ? update : nil
    }

    public var body: some View {
        NavigationStack {
            List {
                Section {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(inspection.title.isEmpty ? "Flowie" : inspection.title)
                            .font(.title3.weight(.semibold))
                            .foregroundStyle(Color(uiColor: FlowieTheme.text))
                        if !inspection.author.isEmpty {
                            Label(inspection.author, systemImage: "person")
                                .font(.subheadline)
                                .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                        }
                        HStack(spacing: 12) {
                            Label(
                                String.localizedStringWithFormat(NSLocalizedString("%lld bullets", comment: "Package bullet count"), Int(inspection.nodeCount)),
                                systemImage: "list.bullet"
                            )
                            if inspection.imageCount > 0 {
                                Label(
                                    String.localizedStringWithFormat(NSLocalizedString("%lld images", comment: "Package image count"), Int(inspection.imageCount)),
                                    systemImage: "photo"
                                )
                            }
                        }
                        .font(.caption)
                        .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                    }
                    .padding(.vertical, 4)
                    .listRowBackground(Color(uiColor: FlowieTheme.surface))
                }

                if let update = activeUpdate {
                    Section(NSLocalizedString("Available Update", comment: "3-way package update section")) {
                        Text(updateSummary(update))
                            .font(.subheadline)
                            .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))

                        ForEach(update.conflicts, id: \.id) { conflict in
                            VStack(alignment: .leading, spacing: 8) {
                                Text(NSLocalizedString("Conflict", comment: "3-way merge conflict heading"))
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(Color(uiColor: FlowieTheme.accent))
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(String(format: NSLocalizedString("Mine: %@", comment: "Local bullet text in conflict"), conflict.mine))
                                        .font(.footnote)
                                        .foregroundStyle(Color(uiColor: FlowieTheme.text))
                                        .lineLimit(2)
                                    Text(String(format: NSLocalizedString("Package: %@", comment: "Incoming package bullet text in conflict"), conflict.theirs))
                                        .font(.footnote)
                                        .foregroundStyle(Color(uiColor: FlowieTheme.muted))
                                        .lineLimit(2)
                                }
                                Picker(
                                    NSLocalizedString("Resolution", comment: "Conflict resolution segmented picker"),
                                    selection: Binding(
                                        get: { takeTheirs.value.contains(conflict.id) },
                                        set: { usePackage in
                                            if usePackage {
                                                takeTheirs.value.insert(conflict.id)
                                            } else {
                                                takeTheirs.value.remove(conflict.id)
                                            }
                                        }
                                    )
                                ) {
                                    Text(NSLocalizedString("Keep Mine", comment: "Conflict choice: keep local version")).tag(false)
                                    Text(NSLocalizedString("Use Package", comment: "Conflict choice: take incoming package version")).tag(true)
                                }
                                .pickerStyle(.segmented)
                            }
                            .padding(.vertical, 4)
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                        }

                        Button {
                            store.updatePackage(atPath: item.path, takeTheirs: Array(takeTheirs.value))
                        } label: {
                            Label(NSLocalizedString("Update Existing", comment: "Apply 3-way package update button"), systemImage: "arrow.triangle.2.circlepath")
                                .fontWeight(.semibold)
                        }
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }

                    Section(NSLocalizedString("Or Import Separate Copy", comment: "Import package as copy section")) {
                        Toggle(NSLocalizedString("Keep completion state", comment: "Package import option"), isOn: $keepCompletion.value)
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                        Button {
                            store.importPackage(atPath: item.path, parent: item.targetParent, keepCompletion: keepCompletion.value)
                        } label: {
                            Label(NSLocalizedString("Import as Copy", comment: "Import package with fresh IDs"), systemImage: "plus.square.on.square")
                        }
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }
                } else {
                    Section(NSLocalizedString("Import Options", comment: "Package import options section")) {
                        Toggle(NSLocalizedString("Keep completion state", comment: "Package import option"), isOn: $keepCompletion.value)
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))

                        if let targetParent = item.targetParent {
                            let label = String(
                                format: NSLocalizedString("Import into “%@”", comment: "Import package into current page"),
                                item.targetPageTitle ?? NSLocalizedString("Current Page", comment: "Fallback current page name")
                            )
                            Button {
                                store.importPackage(atPath: item.path, parent: targetParent, keepCompletion: keepCompletion.value)
                            } label: {
                                Label(label, systemImage: "square.and.arrow.down")
                                    .fontWeight(.semibold)
                            }
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                        }

                        Button {
                            store.importPackage(atPath: item.path, parent: nil, keepCompletion: keepCompletion.value)
                        } label: {
                            Label(NSLocalizedString("Import to Home", comment: "Import package at top level of Home"), systemImage: "house")
                                .fontWeight(item.targetParent == nil ? .semibold : .regular)
                        }
                        .listRowBackground(Color(uiColor: FlowieTheme.surface))
                    }
                }

                if !inspection.preview.isEmpty {
                    Section(NSLocalizedString("Preview", comment: "Package preview rows section")) {
                        ForEach(Array(inspection.preview.prefix(30).enumerated()), id: \.offset) { _, row in
                            HStack(alignment: .top, spacing: 6) {
                                Circle()
                                    .fill(Color(uiColor: FlowieTheme.muted))
                                    .frame(width: 5, height: 5)
                                    .padding(.top, 7)
                                Text(row.text.isEmpty ? NSLocalizedString("Untitled", comment: "Empty bullet placeholder") : row.text)
                                    .font(.subheadline)
                                    .foregroundStyle(Color(uiColor: FlowieTheme.text))
                                    .lineLimit(2)
                            }
                            .padding(.leading, CGFloat(min(Int(row.depth), 5)) * 14)
                            .listRowBackground(Color(uiColor: FlowieTheme.surface))
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color(uiColor: FlowieTheme.bg).ignoresSafeArea())
            .navigationTitle(NSLocalizedString("Flowie Package", comment: "Title of the package import sheet"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(NSLocalizedString("Cancel", comment: "Closes a sheet"), systemImage: "xmark") {
                        store.dismissPendingPackageImport()
                    }
                }
            }
        }
        .tint(Color(uiColor: FlowieTheme.accent))
        .presentationCornerRadius(FlowieTheme.sheetCornerRadius)
        .presentationBackground(Color(uiColor: FlowieTheme.bg))
    }

    private func updateSummary(_ update: PackageUpdatePreview) -> String {
        var parts: [String] = []
        if update.changed > 0 {
            parts.append(String.localizedStringWithFormat(NSLocalizedString("%lld updated", comment: "Package update count"), Int(update.changed)))
        }
        if update.added > 0 {
            parts.append(String.localizedStringWithFormat(NSLocalizedString("%lld added", comment: "Package added count"), Int(update.added)))
        }
        if update.removed > 0 {
            parts.append(String.localizedStringWithFormat(NSLocalizedString("%lld removed", comment: "Package removed count"), Int(update.removed)))
        }
        if !update.conflicts.isEmpty {
            parts.append(String.localizedStringWithFormat(NSLocalizedString("%lld conflicts", comment: "Package conflict count"), update.conflicts.count))
        }
        return parts.joined(separator: " · ")
    }
}
#endif
