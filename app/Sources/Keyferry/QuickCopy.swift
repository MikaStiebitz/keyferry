import SwiftUI

/// The menu bar panel: copies a secret from any app, without opening the vault first.
struct QuickCopy: View {
    @Environment(VaultModel.self) private var model
    @Environment(AppLock.self) private var lock
    @Environment(Updater.self) private var updater
    @Environment(\.openWindow) private var openWindow
    @State private var search = ""
    @FocusState private var searching: Bool

    private var matches: [Secret] { model.matching(search) }

    var body: some View {
        VStack(spacing: 10) {
            UpdateCard()
            if lock.locked { locked } else { list }
        }
        .padding(12)
        .frame(width: 320)
        .task { await model.refresh() }
        .task { await updater.look() }
    }

    private var locked: some View {
        VStack(spacing: 14) {
            Text("Keyferry is locked").font(.headline)
            Button { Task { await lock.unlock() } } label: { Label("Unlock", systemImage: "touchid") }
                .buttonStyle(.glassProminent).tint(.accentFill).controlSize(.large)
                .disabled(lock.asking)
        }
        .frame(maxWidth: .infinity).padding(.vertical, 14)
    }

    private var list: some View {
        VStack(spacing: 10) {
            if let request = model.request { RequestCard(request: request, compact: true) }
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
                TextField("Search", text: $search, prompt: Text("Copy a secret"))
                    .textFieldStyle(.plain).font(.title3).focused($searching)
                    .onSubmit { if let first = matches.first { copy(first) } }
            }
            .padding(.horizontal, 14)
            .frame(height: 40)
            .glassEffect(.regular, in: .capsule)
            if matches.isEmpty {
                Text(empty).foregroundStyle(.secondary).frame(maxWidth: .infinity, minHeight: 90)
            } else {
                ScrollView {
                    VStack(spacing: 2) {
                        ForEach(matches) { secret in
                            QuickRow(secret: secret, copied: model.copied?.name == secret.name) { copy(secret) }
                        }
                    }
                }
                .frame(height: min(CGFloat(matches.count) * 48, 336))
                .disabled(model.busy)
            }
            HStack {
                Button("Open Vault") { show() }
                Button("New", systemImage: "plus") {
                    model.pane = .new
                    show()
                }
                Spacer()
                Button("Quit", systemImage: "power") { NSApp.terminate(nil) }
                    .labelStyle(.iconOnly).help("Quit the Keyferry app")
            }
            .buttonStyle(QuietButtonStyle())
        }
        .onAppear { searching = true }
    }

    private var empty: String {
        switch model.phase {
        case .loading: "Loading …"
        case .offline: "Keyferry is not running."
        case .broken: "The vault cannot be opened."
        case .ready: model.secrets.isEmpty ? "Your vault is empty." : "Nothing found."
        }
    }

    private func copy(_ secret: Secret) { Task { await model.copy(secret) } }

    private func show() {
        openWindow(id: "vault")
        NSApp.activate()
    }
}

private struct QuickRow: View {
    let secret: Secret
    let copied: Bool
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 11) {
                ProviderTile(provider: secret.kind, size: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text(secret.name).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                    if copied {
                        Text("Copied").font(.callout).foregroundStyle(.secondary)
                    } else {
                        SecretStatus(secret: secret)
                    }
                }
                Spacer(minLength: 0)
                Image(systemName: copied ? "checkmark" : "touchid")
                    .foregroundStyle(copied ? AnyShapeStyle(.green) : AnyShapeStyle(.secondary))
                    .opacity(hovered || copied ? 1 : 0)
                    .contentTransition(.symbolEffect(.replace))
            }
            .padding(.horizontal, 8)
            .frame(height: 46)
            .background(.primary.opacity(hovered ? 0.1 : 0), in: .rect(cornerRadius: 12))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .animation(.smooth(duration: 0.15), value: hovered)
        .accessibilityLabel("Copy \(secret.name), \(secret.kind.name)\(secret.environment.map { ", \($0.name)" } ?? "")")
    }
}
