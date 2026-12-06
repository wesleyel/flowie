#if canImport(UIKit)
import PhotosUI
import UIKit
import UniformTypeIdentifiers
import FlowieFFI

/// Presents `PHPickerViewController` (Photo Library) or `UIDocumentPickerViewController` (`[.image, .svg]`),
/// copies or transcodes picked images into Flowie's supported formats (`.png`, `.jpg`, `.gif`, `.webp`, `.svg`),
/// inserts them via `PageModel.insertImages`, and cleans up temporary files.
@MainActor
final class ImagePickerCoordinator: NSObject, PHPickerViewControllerDelegate, UIDocumentPickerDelegate {
    private weak var page: PageModel?
    private let targetRow: RowView?
    private var onDone: (() -> Void)?

    init(page: PageModel, targetRow: RowView?, onDone: @escaping () -> Void) {
        self.page = page
        self.targetRow = targetRow
        self.onDone = onDone
    }

    func presentActionSheet(from presenter: UIViewController, sourceView: UIView?) {
        let sheet = UIAlertController(
            title: NSLocalizedString("Insert Image", comment: "Title of action sheet for inserting images"),
            message: nil,
            preferredStyle: .actionSheet
        )
        sheet.addAction(UIAlertAction(
            title: NSLocalizedString("Photo Library", comment: "Insert image from Photos"),
            style: .default
        ) { [weak self, weak presenter] _ in
            guard let self, let presenter else { return }
            self.presentPhotoPicker(from: presenter)
        })
        sheet.addAction(UIAlertAction(
            title: NSLocalizedString("Choose Image File…", comment: "Insert image or SVG from Files"),
            style: .default
        ) { [weak self, weak presenter] _ in
            guard let self, let presenter else { return }
            self.presentDocumentPicker(from: presenter)
        })
        sheet.addAction(UIAlertAction(
            title: NSLocalizedString("Cancel", comment: "Closes a picker without choosing"),
            style: .cancel
        ) { [weak self] _ in
            self?.finish()
        })
        if let popover = sheet.popoverPresentationController {
            let anchor = sourceView ?? presenter.view!
            popover.sourceView = anchor
            popover.sourceRect = CGRect(x: anchor.bounds.midX, y: anchor.bounds.midY, width: 1, height: 1)
            popover.permittedArrowDirections = []
        }
        presenter.present(sheet, animated: true)
    }

    func presentPhotoPicker(from presenter: UIViewController) {
        var config = PHPickerConfiguration()
        config.filter = .images
        config.selectionLimit = 10
        config.preferredAssetRepresentationMode = .current
        let picker = PHPickerViewController(configuration: config)
        picker.delegate = self
        presenter.present(picker, animated: true)
    }

    func presentDocumentPicker(from presenter: UIViewController) {
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.image, .svg], asCopy: true)
        picker.allowsMultipleSelection = true
        picker.delegate = self
        presenter.present(picker, animated: true)
    }

    // MARK: PHPickerViewControllerDelegate

    nonisolated func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        Task { @MainActor in
            picker.dismiss(animated: true)
            guard !results.isEmpty else {
                self.finish()
                return
            }
            let providers = results.map(\.itemProvider)
            let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-picked-\(UUID().uuidString)")
            try? FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
            let paths = await Self.exportProviders(providers, to: tempDir)
            if !paths.isEmpty {
                self.page?.insertImages(paths: paths, at: self.targetRow)
            }
            try? FileManager.default.removeItem(at: tempDir)
            self.finish()
        }
    }

    // MARK: UIDocumentPickerDelegate

    nonisolated func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        Task { @MainActor in
            guard !urls.isEmpty else {
                self.finish()
                return
            }
            let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("flowie-files-\(UUID().uuidString)")
            try? FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
            let paths = await Task.detached(priority: .userInitiated) {
                var written: [String] = []
                for (index, url) in urls.enumerated() {
                    let accessing = url.startAccessingSecurityScopedResource()
                    defer { if accessing { url.stopAccessingSecurityScopedResource() } }
                    if let data = try? Data(contentsOf: url),
                       let saved = Self.writeSupportedImage(data: data, hintExtension: url.pathExtension, index: index, in: tempDir) {
                        written.append(saved)
                    }
                }
                return written
            }.value
            if !paths.isEmpty {
                self.page?.insertImages(paths: paths, at: self.targetRow)
            }
            try? FileManager.default.removeItem(at: tempDir)
            self.finish()
        }
    }

    nonisolated func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        Task { @MainActor in
            self.finish()
        }
    }

    private func finish() {
        let callback = onDone
        onDone = nil
        callback?()
    }

    // MARK: Conversion helpers

    private nonisolated static func exportProviders(_ providers: [NSItemProvider], to tempDir: URL) async -> [String] {
        var paths: [String] = []
        for (index, provider) in providers.enumerated() {
            if let path = await exportSingleProvider(provider, index: index, to: tempDir) {
                paths.append(path)
            }
        }
        return paths
    }

    private nonisolated static func exportSingleProvider(_ provider: NSItemProvider, index: Int, to tempDir: URL) async -> String? {
        let preferredTypes: [(UTType, String)] = [
            (.svg, "svg"),
            (.gif, "gif"),
            (.webP, "webp"),
            (.png, "png"),
            (.jpeg, "jpg"),
        ]
        for (utType, ext) in preferredTypes where provider.hasItemConformingToTypeIdentifier(utType.identifier) {
            if let data = await loadData(from: provider, typeIdentifier: utType.identifier),
               let saved = writeSupportedImage(data: data, hintExtension: ext, index: index, in: tempDir) {
                return saved
            }
        }
        if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier),
           let data = await loadData(from: provider, typeIdentifier: UTType.image.identifier),
           let saved = writeSupportedImage(data: data, hintExtension: nil, index: index, in: tempDir) {
            return saved
        }
        if provider.canLoadObject(ofClass: UIImage.self),
           let image = await loadUIImage(from: provider),
           let saved = encodeUIImage(image, index: index, in: tempDir) {
            return saved
        }
        return nil
    }

    private nonisolated static func loadData(from provider: NSItemProvider, typeIdentifier: String) async -> Data? {
        await withCheckedContinuation { continuation in
            provider.loadDataRepresentation(forTypeIdentifier: typeIdentifier) { data, _ in
                continuation.resume(returning: data)
            }
        }
    }

    private nonisolated static func loadUIImage(from provider: NSItemProvider) async -> UIImage? {
        await withCheckedContinuation { continuation in
            provider.loadObject(ofClass: UIImage.self) { object, _ in
                continuation.resume(returning: object as? UIImage)
            }
        }
    }

    private nonisolated static func writeSupportedImage(data: Data, hintExtension: String?, index: Int, in tempDir: URL) -> String? {
        guard !data.isEmpty else { return nil }
        if let nativeExt = sniffSupportedExtension(data: data, hint: hintExtension) {
            let dest = tempDir.appendingPathComponent("image-\(index).\(nativeExt)")
            if (try? data.write(to: dest, options: .atomic)) != nil {
                return dest.path
            }
        }
        guard let image = UIImage(data: data) else { return nil }
        return encodeUIImage(image, index: index, in: tempDir)
    }

    private nonisolated static func encodeUIImage(_ image: UIImage, index: Int, in tempDir: URL) -> String? {
        let normalized = normalizeOrientation(image)
        let alphaInfo = normalized.cgImage?.alphaInfo
        let hasAlpha = alphaInfo == .first || alphaInfo == .last || alphaInfo == .premultipliedFirst || alphaInfo == .premultipliedLast || alphaInfo == .alphaOnly
        if hasAlpha, let png = normalized.pngData() {
            let dest = tempDir.appendingPathComponent("image-\(index).png")
            if (try? png.write(to: dest, options: .atomic)) != nil {
                return dest.path
            }
        }
        if let jpg = normalized.jpegData(compressionQuality: 0.9) {
            let dest = tempDir.appendingPathComponent("image-\(index).jpg")
            if (try? jpg.write(to: dest, options: .atomic)) != nil {
                return dest.path
            }
        }
        if let png = normalized.pngData() {
            let dest = tempDir.appendingPathComponent("image-\(index).png")
            if (try? png.write(to: dest, options: .atomic)) != nil {
                return dest.path
            }
        }
        return nil
    }

    private nonisolated static func normalizeOrientation(_ image: UIImage) -> UIImage {
        guard image.imageOrientation != .up else { return image }
        let format = UIGraphicsImageRendererFormat()
        format.scale = image.scale
        format.opaque = false
        return UIGraphicsImageRenderer(size: image.size, format: format).image { _ in
            image.draw(in: CGRect(origin: .zero, size: image.size))
        }
    }

    private nonisolated static func sniffSupportedExtension(data: Data, hint: String?) -> String? {
        let bytes = [UInt8](data.prefix(64))
        if bytes.count >= 8 && bytes.starts(with: [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
            return "png"
        }
        if bytes.count >= 3 && bytes.starts(with: [0xFF, 0xD8, 0xFF]) {
            return "jpg"
        }
        if bytes.count >= 6 && (bytes.starts(with: Array("GIF87a".utf8)) || bytes.starts(with: Array("GIF89a".utf8))) {
            return "gif"
        }
        if bytes.count >= 12 && bytes[0...3] == [0x52, 0x49, 0x46, 0x46] && bytes[8...11] == [0x57, 0x45, 0x42, 0x50] {
            return "webp"
        }
        let headText = String(decoding: data.prefix(1024), as: UTF8.self).lowercased()
        if headText.contains("<svg") || hint?.lowercased() == "svg" && headText.contains("<?xml") {
            return "svg"
        }
        return nil
    }
}
#endif
