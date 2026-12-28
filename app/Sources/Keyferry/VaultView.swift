import SwiftUI

struct VaultView: View {
    @Environment(VaultModel.self) private var model
    @Environment(AppLock.self) private var lock
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("collapsed") private var collapsed = ""
    @Environment(Updater.self) private var updater
    @AppStorage("opened") private var opened = ""
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var renaming: String?
    @AppStorage(AppLock.askedKey) private var asked = false
    @AppStorage(AppLock.key) private var lockable = false
    @AppStorage(BrowserIntro.askedKey) private var browserAsked = false

    private var choosesBrowser: Bool { !browserAsked && model.phase == .ready }

    var body: some View {
        @Bindable var model = model
        Group {
            if Installer.offered {
                InstallView()
            } else if lock.locked {
                LockedView().safeAreaInset(edge: .bottom) { UpdateCard().frame(maxWidth: 380).padding(24) }
            } else if !asked && !lockable {
                WelcomeView()
            } else if choosesBrowser {
                BrowserIntro()
            } else {
                switch model.phase {
                case .loading: Color.clear
                case .offline: OfflineView()
                case .broken(let reason): OfflineView(reason: reason)
                case .ready: split
                }
            }
        }
        .containerBackground(for: .window) { WindowGlass(tint: Installer.offered || lock.locked || (!asked && !lockable) || choosesBrowser ? .accentFill : model.tint) }
        .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
        .task(id: scenePhase) { if scenePhase == .active { await updater.look() } }
        .task(id: scenePhase) {
            // Agents add secrets and use them while the window is open.
            guard scenePhase == .active else { return }
            while !Task.isCancelled {
                await model.refresh()
                try? await Task.sleep(for: .seconds(4))
            }
        }
        .alert(
            "That did not work",
            isPresented: Binding(get: { model.failure != nil }, set: { if !$0 { model.failure = nil } })
        ) {
            Button("OK") {}
        } message: {
            Text(model.failure ?? "")
        }
    }

    private var split: some View {
        @Bindable var model = model
        return NavigationSplitView {
            List(selection: $model.pane) {
                let groups = Dictionary(grouping: model.visible, by: \.project)
                ForEach(model.projects.filter { groups[$0] != nil }, id: \.self) { project in
                    Section(isExpanded: expanded(project)) {
                        rows(groups[project] ?? [])
                    } header: {
                        if project == VaultModel.shared {
                            heading("Shared · all projects").help("Keys that your agents may use in every project")
                        } else {
                            heading(project).contextMenu {
                                Button("Rename Project …") { renaming = project }
                            }
                        }
                    }
                }
                if let rest = groups[nil] {
                    if model.projects.isEmpty { rows(rest) } else { Section { rows(rest) } header: { heading("No Project") } }
                }
            }
            .listStyle(.sidebar)
            .onChange(of: model.pane) { reveal() }
            .scrollContentBackground(.hidden)
            .modifier(ProjectPrompt(
                title: "Rename Project",
                shown: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }),
                start: renaming ?? ""
            ) { [renaming] name in
                if let renaming { await model.rename(project: renaming, to: name) }
            })
            .overlay {
                if model.visible.isEmpty && !model.search.isEmpty {
                    ContentUnavailableView.search(text: model.search)
                }
            }
            .safeAreaInset(edge: .top, spacing: 8) { SearchField(text: $model.search) }
            .navigationSplitViewColumnWidth(min: 230, ideal: 270, max: 340)
            .toolbar {
                ToolbarItem {
                    Button("New Secret", systemImage: "plus") { model.pane = .new }
                        .help("Add a new secret (⌘N)")
                }
            }
        } detail: {
            Group {
                if model.pane == .new {
                    NewSecretView()
                } else if let secret = model.selected {
                    SecretDetail(secret: secret).id(secret.id)
                } else {
                    EmptyVault()
                }
            }
            .toolbar {
                // A secret brings its own buttons and places this one next to them.
                if model.pane == .new || model.selected == nil {
                    ToolbarSpacer(.flexible)
                    ToolbarItem { UpdateButton() }.sharedBackgroundVisibility(.hidden)
                }
            }
        }
    }

    private func expanded(_ project: String) -> Binding<Bool> {
        var closed: Set<String> { Set(collapsed.split(separator: "\n").map(String.init)) }
        return Binding {
            // A search must not hide its results.
            !model.search.isEmpty || !closed.contains(project)
        } set: { open in
            collapsed = (open ? closed.subtracting([project]) : closed.union([project])).joined(separator: "\n")
        }
    }

    private func heading(_ text: String) -> some View {
        Text(text).font(.callout.weight(.semibold)).foregroundStyle(Color.primary.opacity(0.72))
    }

    private var open: Set<String> { Set(opened.split(separator: "\n").map(String.init)) }

    private func setOpen(_ shelf: Shelf, _ on: Bool) {
        withAnimation(still ? nil : .smooth(duration: 0.22)) {
            opened = (on ? open.union([shelf.id]) : open.subtracting([shelf.id])).sorted().joined(separator: "\n")
        }
    }

    private func rows(_ secrets: [Secret]) -> some View {
        ForEach(VaultModel.shelves(secrets)) { shelf in
            if shelf.secrets.count == 1 {
                SecretRow(secret: shelf.secrets[0]).tag(VaultModel.Pane.secret(shelf.secrets[0].id))
            } else {
                // A search must not hide its results.
                let isOpen = open.contains(shelf.id) || !model.search.isEmpty
                ShelfRow(shelf: shelf, open: isOpen, current: shelf.secrets.contains { $0.id == model.selected?.id }) {
                    setOpen(shelf, !isOpen)
                }
                if isOpen {
                    ForEach(shelf.secrets) { secret in
                        SecretRow(secret: secret, inShelf: true).tag(VaultModel.Pane.secret(secret.id))
                    }
                }
            }
        }
    }

    /// A key that was just added or picked in the menu bar must not stay hidden in its folder.
    private func reveal() {
        guard let secret = model.selected else { return }
        let neighbours = model.sorted.filter { $0.project == secret.project }
        if let shelf = VaultModel.shelves(neighbours).first(where: { $0.secrets.contains(secret) }), shelf.secrets.count > 1 {
            setOpen(shelf, true)
        }
    }
}

/// Stands for several keys of one provider and opens them on a click.
private struct ShelfRow: View {
    let shelf: Shelf
    let open: Bool
    /// Whether the current secret is in here. Matters while the folder is closed.
    let current: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 11) {
                ProviderTile(provider: shelf.kind)
                VStack(alignment: .leading, spacing: 1) {
                    Text(shelf.kind.brand).fontWeight(.medium).foregroundStyle(Color.primary).lineLimit(1)
                    HStack(spacing: 5) {
                        ForEach(places, id: \.self) { PlaceDot(environment: $0) }
                        Text("\(shelf.secrets.count) keys").padding(.leading, places.isEmpty ? 0 : 2)
                    }
                    .font(.callout).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                if shelf.secrets.contains(where: \.expiresSoon), !open {
                    Image(systemName: "exclamationmark.triangle.fill").font(.caption).foregroundStyle(.secondary)
                        .help("A key expires soon")
                }
                Image(systemName: "chevron.right")
                    .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    .rotationEffect(.degrees(open ? 90 : 0))
            }
            .padding(.vertical, 5)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .listRowBackground(
            RoundedRectangle(cornerRadius: 8).fill(.primary.opacity(current && !open ? 0.08 : 0)).padding(.horizontal, 10))
        .accessibilityLabel("\(shelf.kind.brand), \(shelf.secrets.count) keys")
        .accessibilityValue(open ? "expanded" : "collapsed")
    }

    private var places: [Place] { Place.allCases.filter { place in shelf.secrets.contains { $0.environment == place } } }
}

private struct SecretRow: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    /// Below its provider, a key only has to say how it differs from its neighbours.
    var inShelf = false
    @State private var naming = false

    var body: some View {
        HStack(spacing: 11) {
            if inShelf {
                Group { if let environment = secret.environment { PlaceDot(environment: environment) } }.frame(width: 32)
                VStack(alignment: .leading, spacing: 1) {
                    title(secret.environment?.name ?? secret.name)
                    Group {
                        if secret.expiresSoon, let days = secret.daysLeft {
                            ExpiryLabel(days: days)
                        } else {
                            Text(secret.environment == nil ? secret.kind.name : secret.name).truncationMode(.middle)
                        }
                    }
                    .font(.callout).foregroundStyle(.secondary).lineLimit(1)
                }
            } else {
                ProviderTile(provider: secret.kind)
                VStack(alignment: .leading, spacing: 1) {
                    title(secret.name)
                    SecretStatus(secret: secret)
                }
            }
        }
        .padding(.vertical, inShelf ? 2 : 5)
        .accessibilityElement(children: .combine)
        .contextMenu {
            Button("Copy") { Task { await model.copy(secret) } }
            Menu("Project") { ProjectChoices(secret: secret) { naming = true } }
            Menu("Environment") { PlaceChoices(secret: secret) }
        }
        .modifier(ProjectPrompt(title: "New Project", shown: $naming) { name in
            await model.update(secret, project: name)
        })
    }

    private func title(_ text: String) -> some View {
        Text(text).fontWeight(.medium).foregroundStyle(Color.primary).lineLimit(1).truncationMode(.middle)
    }
}

/// The system draws its own search field in the colors of the system, even when the user picked another mode.
private struct SearchField: View {
    @Binding var text: String
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
            TextField("Search", text: $text, prompt: Text("Search"))
                .textFieldStyle(.plain).focused($focused)
                .onExitCommand {
                    text = ""
                    focused = false
                }
            if !text.isEmpty {
                Button("Clear Search", systemImage: "xmark.circle.fill") { text = "" }
                    .labelStyle(.iconOnly).buttonStyle(.plain).foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 30)
        .background(.primary.opacity(0.08), in: .capsule)
        .overlay { if focused { Capsule().strokeBorder(Color.accent, lineWidth: 2) } }
        .background {
            Button("Search") { focused = true }.keyboardShortcut("f").opacity(0).accessibilityHidden(true)
        }
        .padding(.horizontal, 10)
    }
}

private struct EmptyVault: View {
    @Environment(VaultModel.self) private var model
    @State private var copied = false
    private let prompt =
        "Use Keyferry to get a GitHub token with read access to contents, then list my repositories."

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            if let request = model.request { RequestCard(request: request) } else { AppIcon() }
            VStack(alignment: .leading, spacing: 6) {
                Text("Your vault is empty").font(.system(size: 26, weight: .semibold, design: .rounded))
                Text("Let your agent get the first token. Tell it, for example:")
                    .foregroundStyle(.secondary)
            }
            Text(prompt)
                .textSelection(.enabled)
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .pane()
            HStack(spacing: 12) {
                Button(copied ? "Copied" : "Copy Prompt") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(prompt, forType: .string)
                    copied = true
                }
                .buttonStyle(.glassProminent).tint(.accentFill)
                Button("Add One Yourself") { model.pane = .new }.buttonStyle(QuietButtonStyle())
            }
            .controlSize(.large)
        }
        .frame(maxWidth: 440)
        .toolbar(removing: .title)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct AppIcon: View {
    var body: some View {
        Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 96, height: 96)
            .shadow(color: .accentFill.opacity(0.35), radius: 18, y: 8)
            .accessibilityHidden(true)
    }
}

private struct OfflineView: View {
    @Environment(VaultModel.self) private var model
    /// Set when Keyferry runs but cannot open the vault.
    var reason: String?
    private let installed = FileManager.default.isExecutableFile(atPath: Bridge.binary.path)

    var body: some View {
        VStack(spacing: 14) {
            AppIcon()
            if installed {
                Text(reason == nil ? "Keyferry is not running" : "The vault cannot be opened")
                    .font(.title2.weight(.semibold))
                Text(reason ?? "The vault opens as soon as the background service is running.")
                    .foregroundStyle(.secondary)
                Button(reason == nil ? "Start" : "Restart") { Task { await model.startDaemon() } }
                    .buttonStyle(.glassProminent).tint(.accentFill).controlSize(.large)
                Text("If that does not help, run `keyferry doctor` in Terminal.")
                    .font(.callout).foregroundStyle(.secondary)
            } else {
                Text("Keyferry is not installed").font(.title2.weight(.semibold))
                Text("Run the installation again.")
                    .foregroundStyle(.secondary)
            }
        }
        .multilineTextAlignment(.center)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
