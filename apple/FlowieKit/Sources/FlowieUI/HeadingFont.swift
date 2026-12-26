#if canImport(UIKit)
import CoreText
import Network
import UIKit

extension FlowieTheme {
    /// Page titles and headings: the desktop's serif, with its Song face for Chinese once
    /// `SongFace` has it.
    static func headingFont(ofSize size: CGFloat) -> UIFont {
        let song = SongFace.names.map { UIFontDescriptor(fontAttributes: [.name: $0]) }
        let serif = UIFontDescriptor(fontAttributes: [.name: "Georgia-Bold", .cascadeList: song])
        return UIFont(descriptor: serif, size: size)
    }
}

/// iOS offers Song as a font to download (about 44 MB, from Apple, shared by every app)
/// instead of shipping it. Headings use the system's Chinese face until it is there.
public enum SongFace {
    static let names = ["STSongti-SC-Bold", "STSongti-TC-Bold"]

    /// Make the face available for this run, for people who read Chinese. Call it once, as the
    /// app launches: a face already on the device is then there by the first page. It is
    /// fetched only over a connection that isn't metered.
    public static func prepare() {
        guard Locale.preferredLanguages.contains(where: { $0.hasPrefix("zh") }) else { return }
        let network = NWPathMonitor()
        network.start(queue: .global(qos: .utility))
        let wanted = CTFontDescriptorCreateWithAttributes([kCTFontNameAttribute: names[0]] as CFDictionary)
        CTFontDescriptorMatchFontDescriptorsWithProgressHandler([wanted] as CFArray, nil) { state, _ in
            switch state {
            case .willBeginDownloading:
                let path = network.currentPath
                return path.status == .satisfied && !path.isExpensive && !path.isConstrained
            case .didFinish:
                network.cancel()
                DispatchQueue.main.async {
                    if UIFont(name: names[0], size: 12) != nil { FlowieTheme.refresh() }
                }
            default:
                break
            }
            return true
        }
    }
}
#endif
