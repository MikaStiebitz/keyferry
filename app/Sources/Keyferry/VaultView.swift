import SwiftUI

struct VaultView: View {
    @Environment(VaultModel.self) private var model
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        @Bindable var model = model
        Group {
            switch model.phase {
            case .loading: Color.clear
            case .offline: OfflineView()
            case .broken(let reason): OfflineView(reason: reason)
            case .ready: split
            }
        }
        .task(id: scenePhase) {
            // Agents add secrets and use them while the window is open.
            guard scenePhase == .active else { return }
            while !Task.isCancelled {
                await model.refresh()
                try? await Task.sleep(for: .seconds(4))
            }
        }
        .alert(
            "Das hat nicht geklappt",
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
            List(model.visible, selection: $model.pane) { secret in
                SecretRow(secret: secret).tag(VaultModel.Pane.secret(secret.id))
            }
            .safeAreaPadding(.top, 6)
            .overlay {
                if model.visible.isEmpty && !model.search.isEmpty {
                    ContentUnavailableView.search(text: model.search)
                }
            }
            .searchable(text: $model.search, placement: .sidebar, prompt: "Suchen")
            .navigationSplitViewColumnWidth(min: 220, ideal: 260, max: 340)
            .toolbar {
                ToolbarItem {
                    Button("Neues Secret", systemImage: "plus") { model.pane = .new }
                        .help("Neues Secret anlegen (⌘N)")
                }
            }
        } detail: {
            if model.pane == .new {
                NewSecretView()
            } else if let secret = model.selected {
                SecretDetail(secret: secret).id(secret.id)
            } else {
                EmptyVault()
            }
        }
    }
}

private struct SecretRow: View {
    let secret: Secret

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            VStack(alignment: .leading, spacing: 2) {
                Text(secret.name).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                Text(secret.providerName).font(.callout).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 8)
            if let days = secret.daysLeft, days <= 14 {
                ExpiryLabel(days: days, short: true)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }
}

struct ExpiryLabel: View {
    let days: Int
    var short = false

    var body: some View {
        Text(text)
            .font(short ? .callout.monospacedDigit() : .body)
            .foregroundStyle(days <= 0 ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
            .fontWeight(days <= 3 ? .semibold : .regular)
    }

    private var text: String {
        switch (days, short) {
        case (...0, _): "abgelaufen"
        case (1, true): "1 Tag"
        case (_, true): "\(days) Tage"
        case (1, false): "läuft morgen ab"
        case (_, false): "läuft in \(days) Tagen ab"
        }
    }
}

private struct EmptyVault: View {
    @Environment(VaultModel.self) private var model
    @State private var copied = false
    private let prompt =
        "Hol dir über Keyferry einen GitHub-Token mit Leserechten auf Inhalte und liste damit meine Repositories auf."

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Dein Tresor ist leer").font(.title2.weight(.semibold))
                Text("Lass deinen Agenten den ersten Token holen. Sag ihm zum Beispiel:")
                    .foregroundStyle(.secondary)
            }
            Text(prompt)
                .textSelection(.enabled)
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 8))
            HStack(spacing: 12) {
                Button(copied ? "Kopiert" : "Satz kopieren") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(prompt, forType: .string)
                    copied = true
                }
                .buttonStyle(.borderedProminent).tint(.accentFill)
                Button("Selbst eines anlegen") { model.pane = .new }
            }
            .controlSize(.large)
        }
        .frame(maxWidth: 420)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct OfflineView: View {
    @Environment(VaultModel.self) private var model
    /// Set when Keyferry runs but cannot open the vault.
    var reason: String?
    private let installed = FileManager.default.isExecutableFile(atPath: Bridge.binary.path)

    var body: some View {
        VStack(spacing: 14) {
            if installed {
                Text(reason == nil ? "Keyferry läuft nicht" : "Der Tresor lässt sich nicht öffnen")
                    .font(.title2.weight(.semibold))
                Text(reason ?? "Der Tresor öffnet sich, sobald der Hintergrunddienst läuft.")
                    .foregroundStyle(.secondary)
                Button(reason == nil ? "Starten" : "Neu starten") { Task { await model.startDaemon() } }
                    .buttonStyle(.borderedProminent).tint(.accentFill).controlSize(.large)
                Text("Hilft das nicht, führe im Terminal `keyferry doctor` aus.")
                    .font(.callout).foregroundStyle(.secondary)
            } else {
                Text("Keyferry ist nicht installiert").font(.title2.weight(.semibold))
                Text("Führe im Projektordner `scripts/install.sh` aus.")
                    .foregroundStyle(.secondary)
            }
        }
        .multilineTextAlignment(.center)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
