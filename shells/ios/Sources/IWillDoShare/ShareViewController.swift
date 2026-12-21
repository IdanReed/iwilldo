// The share extension: "Share → IWillDo" from any app. It doesn't run the
// core (an extension shouldn't hold the replica's SQLite lock in a shared
// container while suspended); it queues the shared text in the App Group
// (`CaptureQueue`) and the app sends it as `Event::Capture` when it next
// comes to the screen or refreshes in the background, so the quick-capture
// syntax works as everywhere else (PLAN §5). Compiles only against the
// Darwin SDK (parsed on Linux); unverified until the SDK is in (docs/ios.md).
#if canImport(UIKit) && canImport(SwiftUI) && os(iOS)
import IWillDoKit
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The extension's entry point: SwiftPM builds the extension as an
/// executable, so `main` hands over to Foundation's extension runtime, which
/// creates `NSExtensionPrincipalClass` (Support/IWillDoShare-Info.plist).
@main
enum ShareExtensionMain {
    static func main() {
        _ = NSExtensionMain(CommandLine.argc, CommandLine.unsafeArgv)
    }
}

@_silgen_name("NSExtensionMain")
func NSExtensionMain(_ argc: Int32, _ argv: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>) -> Int32

@objc(IWillDoShareViewController)
final class ShareViewController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        let items = (extensionContext?.inputItems as? [NSExtensionItem]) ?? []
        Task { @MainActor in
            let shared = await ShareInput.read(items)
            let host = UIHostingController(
                rootView: ShareView(
                    initial: CaptureQueue.line(text: shared.text, url: shared.url) ?? "",
                    save: { [weak self] line in self?.save(line) },
                    cancel: { [weak self] in self?.cancel() }))
            addChild(host)
            host.view.frame = view.bounds
            host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            view.addSubview(host.view)
            host.didMove(toParent: self)
        }
    }

    private func save(_ line: String) {
        if let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: AppGroup.current),
            let capture = CaptureQueue.line(text: line, url: nil)
        {
            try? CaptureQueue(container: container).enqueue(capture)
        }
        extensionContext?.completeRequest(returningItems: nil)
    }

    private func cancel() {
        extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
    }
}

/// What the share sheet hands over: plain text and/or a URL.
enum ShareInput {
    static func read(_ items: [NSExtensionItem]) async -> (text: String?, url: String?) {
        var text: String?
        var url: String?
        for provider in items.flatMap({ $0.attachments ?? [] }) {
            if url == nil, provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
                let value = try? await provider.loadItem(forTypeIdentifier: UTType.url.identifier) as? URL
            {
                url = value.absoluteString
            } else if text == nil, provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
                let value = try? await provider.loadItem(forTypeIdentifier: UTType.plainText.identifier) as? String
            {
                text = value
            }
        }
        if text == nil { text = items.first?.attributedContentText?.string }
        return (text, url)
    }
}

/// One line, editable before adding (the core parses it when the app opens).
struct ShareView: View {
    let save: (String) -> Void
    let cancel: () -> Void
    @State private var line: String

    init(initial: String, save: @escaping (String) -> Void, cancel: @escaping () -> Void) {
        self.save = save
        self.cancel = cancel
        _line = State(initialValue: initial)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Task @today #project !r +stash", text: $line, axis: .vertical)
                } footer: {
                    Text("Added to IWillDo the next time it opens.")
                }
            }
            .navigationTitle("Add to IWillDo")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: cancel) }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add") { save(line) }.disabled(line.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
    }
}
#endif
