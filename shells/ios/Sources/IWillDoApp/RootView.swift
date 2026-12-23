// The root: the destinations, the pushed detail, the overlay, the modals,
// the snackbar and the select bar, all read from `AppScreen` (IWillDoKit,
// tested on Linux against every fixture). SwiftUI only; parsed on Linux.
#if os(iOS)
import IWillDoCore
import IWillDoUI
import SwiftUI
import UIKit

struct RootView: View {
    @ObservedObject var model: AppModel
    @ObservedObject var core: Core
    @Environment(\.colorScheme) private var scheme
    @State private var shaken = false

    var body: some View {
        let screen = AppScreen(core.view)
        content(screen)
            .overlay(alignment: .bottom) { ToastView(toast: screen.toast, send: model.send) }
            .sheet(isPresented: overlayShown(screen)) {
                if let overlay = screen.overlay {
                    OverlayView(overlay: overlay, model: model)
                        .modifier(Modals(screen: screen, host: .overlay, model: model))
                        .themed(screen.theme)
                        .presentationBackground(.popup)
                }
            }
            .modifier(Modals(screen: screen, host: .root, model: model))
            .onReceive(NotificationCenter.default.publisher(for: .deviceDidShake)) { _ in
                if screen.ready { shaken = true }
            }
            .alert(ShakeUndo.title(screen.view.toast), isPresented: $shaken) {
                Button("Undo") { model.send(ShakeUndo.undo) }
                Button("Redo") { model.send(ShakeUndo.redo) }
                Button("Cancel", role: .cancel) {}
            }
            .onChange(of: scheme) { _, _ in model.systemTheme(dark: AppModel.systemIsDark()) }
            .themed(screen.theme)
    }

    @ViewBuilder
    private func content(_ screen: AppScreen) -> some View {
        switch screen.root {
        case .loading:
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity).background(.window)
        case .welcome(let welcome):
            WelcomeView(welcome: welcome, sync: screen.chrome.syncLabel, debug: AppModel.debugBuild, send: model.send)
        case .ready:
            ReadyView(screen: screen, model: model)
        }
    }

    /// Closing an overlay (swipe down) is Back; the core closing it dismisses it.
    private func overlayShown(_ screen: AppScreen) -> Binding<Bool> {
        Binding(
            get: { screen.overlay != nil },
            set: { shown in if !shown && screen.overlay != nil { model.send(OverlayModel.close) } })
    }
}

extension View {
    /// The core's theme, on every presented view too: its colours, and the
    /// light or dark system controls and keyboard that go with it (`System`
    /// follows the phone; Light and Dark force it).
    func themed(_ theme: Theme) -> some View {
        wearing(theme).preferredColorScheme(theme.choice == .system ? nil : (theme.dark ? .dark : .light))
    }
}

// MARK: welcome

struct WelcomeView: View {
    let welcome: WelcomeModel
    let sync: String
    let debug: Bool
    let send: (Event) -> Void

    var body: some View {
        VStack(spacing: 16) {
            Spacer()
            Text(welcome.vm.title).font(.largeTitle.weight(.semibold)).multilineTextAlignment(.center)
            if !welcome.vm.message.isEmpty {
                Text(welcome.vm.message).foregroundStyle(.muted).multilineTextAlignment(.center)
            }
            Button(welcome.vm.signIn) { send(welcome.signIn) }.buttonStyle(BlockButton(lit: true))
            if debug {
                Button("Server…") { send(welcome.openSettings) }.font(.footnote)
            }
            if !sync.isEmpty { Text(sync).font(.footnote).foregroundStyle(.muted) }
            Spacer()
        }
        .padding()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.window)
    }
}

// MARK: the destinations

struct ReadyView: View {
    let screen: AppScreen
    @ObservedObject var model: AppModel
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        NavigationStack {
            Group {
                if sizeClass == .regular {
                    // Tablets and landscape: the desktop's two sides, with drag between them.
                    SplitPanes(screen: screen, model: model)
                } else {
                    TabView(selection: tab) {
                        PlanPane(screen: screen, model: model)
                            .tabItem { Label("Plan", systemImage: "calendar") }
                            .tag(MobileTab.plan)
                        SourcesPane(screen: screen, model: model, twoPanes: false)
                            .tabItem { Label("Sources", systemImage: "tray.2") }
                            .tag(MobileTab.sources)
                    }
                    .toolbarBackground(.window, for: .tabBar)
                    .toolbarBackground(.visible, for: .tabBar)
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(.window, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
            .toolbar { toolbar }
            .navigationDestination(isPresented: detailShown) {
                // The modals are presented from the root, over the pushed detail too.
                if let detail = screen.detail {
                    DetailView(detail: detail, screen: screen, model: model)
                }
            }
        }
        .safeAreaInset(edge: .bottom) {
            if let bar = screen.selectBar { SelectBarView(bar: bar, send: model.send) }
        }
    }

    private var tab: Binding<MobileTab> {
        Binding(get: { screen.tab }, set: { model.send(screen.setTab($0)) })
    }

    /// Popping the detail is Back; the core closing it pops it.
    private var detailShown: Binding<Bool> {
        Binding(
            get: { screen.detailPushed },
            set: { shown in if !shown && screen.detailPushed { model.send(AppScreen.back) } })
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            Menu {
                ForEach(Array(screen.chrome.menu.enumerated()), id: \.offset) { _, item in
                    Button(item.label) { model.send(item.event) }
                }
                if sizeClass == .regular, let stash = screen.sources.toggleStash {
                    Button(stash.label) { model.send(stash.event) }
                }
                if !screen.chrome.spaces.isEmpty {
                    Section("Switch space") {
                        ForEach(screen.chrome.spaces, id: \.id) { space in
                            Button(space.name) { model.send(.settings(.switchSpace(space: space.id))) }
                        }
                    }
                }
            } label: {
                Image(systemName: "ellipsis.circle").accessibilityLabel("Menu")
            }
        }
        ToolbarItem(placement: .principal) {
            VStack(spacing: 0) {
                Text(screen.chrome.title).font(.headline)
                Text(screen.chrome.syncLabel).font(.caption2).foregroundStyle(.muted).lineLimit(1)
            }
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
            if let yours = screen.chrome.yours {
                Button(yours ? "Yours" : "All") { model.send(Chrome.toggleYours) }
            }
            if !screen.selectMode {
                Button("Select") { model.send(Chrome.select) }
            }
            Button {
                model.send(Chrome.quickAdd)
            } label: {
                Image(systemName: "plus").accessibilityLabel("Quick add")
            }
        }
    }
}

/// The sources on the left and the plan on the right, with the core's share
/// of the width. Dragging the divider moves it, letting go keeps the share,
/// a double tap goes back to the mode's own.
struct SplitPanes: View {
    let screen: AppScreen
    @ObservedObject var model: AppModel
    /// The plan's width while the divider is dragged.
    @State private var dragged: Double?

    var body: some View {
        GeometryReader { window in
            let total = Double(window.size.width)
            let kept = screen.split.planWidth(total: total)
            HStack(spacing: 0) {
                SourcesPane(screen: screen, model: model, twoPanes: true).frame(maxWidth: .infinity)
                divider(total: total, kept: kept)
                PlanPane(screen: screen, model: model).frame(width: dragged ?? kept)
            }
        }
        .onChange(of: screen.split) { _, _ in dragged = nil }
        .onChange(of: screen.plan.mode) { _, _ in dragged = nil }
    }

    private func divider(total: Double, kept: Double) -> some View {
        Capsule().fill(.muted).frame(width: 4, height: 40)
            .frame(width: Split.divider)
            .frame(maxHeight: .infinity)
            .background(.window)
            .contentShape(Rectangle())
            .onTapGesture(count: 2) { model.send(Split.reset) }
            .gesture(
                // Global, since the divider moves under the finger.
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { drag in
                        dragged = screen.split.planWidth(total: total, wanted: kept - Double(drag.translation.width))
                    }
                    .onEnded { _ in
                        if let width = dragged, let event = screen.split.release(width: width, total: total) {
                            model.send(event)
                        } else {
                            dragged = nil
                        }
                    }
            )
            .accessibilityLabel("Resize the plan")
    }
}

// MARK: the snackbar and the select bar

struct ToastView: View {
    let toast: ToastModel?
    let send: (Event) -> Void

    var body: some View {
        if let toast {
            HStack {
                Text(toast.message).font(.callout).lineLimit(2)
                Spacer(minLength: 8)
                if let undo = toast.undo {
                    Button("Undo") { send(undo) }.font(.callout.weight(.semibold))
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .background(.popup, in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(.border))
            .shadow(radius: 6)
            .padding(.horizontal, 12)
            .padding(.bottom, 56)
            .id(toast.id)
        }
    }
}

struct SelectBarView: View {
    let bar: SelectBar
    let send: (Event) -> Void

    var body: some View {
        VStack(spacing: 6) {
            HStack {
                Text(bar.label.isEmpty ? "Tap tasks to select them" : bar.label).font(.footnote.weight(.semibold))
                if let clipboard = bar.clipboard { Text("· \(clipboard)").font(.footnote).foregroundStyle(.muted) }
                Spacer()
                Button("Done") { send(SelectBar.done) }
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(bar.actions) { action in
                        Button(action.label) { send(action.event) }
                            .buttonStyle(BlockButton(destructive: action.destructive))
                            .disabled(!action.enabled)
                    }
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(.window)
    }
}
#endif
