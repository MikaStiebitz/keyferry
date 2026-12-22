import SwiftUI

struct SecretDetail: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    @State private var replacing = false
    @State private var newValue = ""
    @State private var lifetime: Int?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                header
                if replacing { replaceForm } else { ValueBar(secret: secret) }
                approvals
                runs
                facts
            }
            .frame(maxWidth: 620, alignment: .leading)
            .padding(28)
            .frame(maxWidth: .infinity, alignment: .topLeading)
        }
        .navigationTitle(secret.name)
        .toolbar(removing: .title)  // The name stands right below, large and selectable.
        .toolbar {
            ToolbarItem { Spacer() }
            ToolbarItem {
                Menu("Mehr", systemImage: "ellipsis") {
                    Button("Wert ersetzen …") { replacing = true }
                    Divider()
                    Button("Secret entfernen …", role: .destructive) { Task { await model.remove(secret) } }
                }
                .menuIndicator(.hidden)
                .disabled(model.busy)
            }
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(secret.name).font(.title.weight(.semibold)).textSelection(.enabled)
            HStack(spacing: 0) {
                Text(secret.providerName)
                if let days = secret.daysLeft {
                    Text(", ")
                    ExpiryLabel(days: days)
                }
            }
            .foregroundStyle(.secondary)
        }
    }

    private var replaceForm: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                SecureField("Neuer Wert", text: $newValue).textFieldStyle(.roundedBorder).controlSize(.large)
                PasteButton(payloadType: String.self) { newValue = $0.first ?? "" }.labelStyle(.titleOnly)
            }
            LifetimePicker(days: $lifetime).fixedSize()
            HStack {
                Button("Wert ersetzen") {
                    Task {
                        if await model.replace(secret, value: newValue, days: lifetime) { closeReplace() }
                    }
                }
                .buttonStyle(.borderedProminent).tint(.accentFill)
                .disabled(newValue.count < 8 || model.busy)
                .keyboardShortcut(.defaultAction)
                Button("Abbrechen", role: .cancel, action: closeReplace).keyboardShortcut(.cancelAction)
            }
        }
    }

    private func closeReplace() {
        newValue = ""
        replacing = false
    }

    private var approvals: some View {
        let entries = model.approvals(for: secret)
        return Section("Freigegebene Befehle") {
            if entries.isEmpty {
                Text("Noch keiner. Will dein Agent dieses Secret benutzen, fragt Touch ID dich zuerst.")
                    .foregroundStyle(.secondary)
            }
            ForEach(entries) { entry in
                HStack(alignment: .firstTextBaseline, spacing: 16) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(entry.argv.joined(separator: " "))
                            .font(.callout.monospaced()).lineLimit(3).textSelection(.enabled)
                        Text((entry.cwd as NSString).abbreviatingWithTildeInPath)
                            .font(.callout).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                    }
                    Spacer(minLength: 0)
                    Button("Entziehen") { Task { await model.forget(entry) } }
                        .controlSize(.small).disabled(model.busy)
                        .accessibilityLabel("Freigabe entziehen: \(entry.argv.joined(separator: " "))")
                }
                .padding(.vertical, 6)
                if entry != entries.last { Divider() }
            }
        }
    }

    private var runs: some View {
        let entries = Array(model.runs(of: secret).prefix(8))
        return Section("Zuletzt benutzt") {
            if entries.isEmpty { Text("Noch nie.").foregroundStyle(.secondary) }
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 20, verticalSpacing: 8) {
                ForEach(entries) { entry in
                    GridRow {
                        Text(((entry.programPath ?? "Unbekannt") as NSString).lastPathComponent)
                            .font(.callout.monospaced())
                        Text(entry.exitCode == 0 ? "erfolgreich" : entry.exitCode.map { "Fehler \($0)" } ?? "abgebrochen")
                            .foregroundStyle(entry.exitCode == 0 ? .secondary : .primary)
                        Text(entry.time.relative).foregroundStyle(.secondary)
                    }
                }
            }
        }
    }

    private var facts: some View {
        Section("Angaben") {
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 20, verticalSpacing: 8) {
                if !secret.requestedPermissions.isEmpty {
                    fact("Angeforderte Rechte", secret.requestedPermissions.sorted { $0.key < $1.key }.map { "\($0.key): \($0.value)" }.joined(separator: "\n"))
                }
                if let owner = secret.resourceOwner { fact("Besitzer", owner) }
                if let note = secret.note, !note.isEmpty { fact("Notiz", note) }
                fact("Angelegt", secret.createdAt.day)
                if let expiry = secret.expiresAt { fact("Ablauf", expiry.day) }
            }
        }
    }

    private func fact(_ label: String, _ value: String) -> some View {
        GridRow {
            Text(label).foregroundStyle(.secondary)
            Text(value).textSelection(.enabled)
        }
    }
}

private struct Section<Content: View>: View {
    let title: String
    let content: Content

    init(_ title: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.headline).accessibilityAddTraits(.isHeader)
            content
        }
    }
}

/// The masked value. While the clipboard holds it, the bar drains until it is cleared.
private struct ValueBar: View {
    @Environment(VaultModel.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let secret: Secret

    private var copied: Copied? { model.copied?.name == secret.name ? model.copied : nil }

    var body: some View {
        HStack(spacing: 14) {
            Group {
                if let copied {
                    TimelineView(.periodic(from: copied.start, by: 1)) { context in
                        let left = max(0, Int(copied.end.timeIntervalSince(context.date).rounded(.up)))
                        Text("In der Zwischenablage, wird in \(left) s geleert").monospacedDigit()
                    }
                } else {
                    Text(String(repeating: "•", count: 24)).foregroundStyle(.secondary).kerning(1.5)
                        .accessibilityLabel("Wert verborgen")
                }
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            Button("Kopieren") { Task { await model.copy(secret) } }
                .buttonStyle(.borderedProminent).tint(.accentFill).controlSize(.large)
                .disabled(model.busy)
                .help("Fragt nach Touch ID (⇧⌘C)")
        }
        .padding(.leading, 16)
        .padding([.vertical, .trailing], 10)
        .background(alignment: .leading) {
            if let copied, !reduceMotion {
                TimelineView(.animation(minimumInterval: 1 / 30)) { context in
                    let total = copied.end.timeIntervalSince(copied.start)
                    let left = max(0, copied.end.timeIntervalSince(context.date))
                    Rectangle().fill(Color.accent.opacity(0.16))
                        .scaleEffect(x: left / total, anchor: .leading)
                }
            }
        }
        .background(.quaternary.opacity(0.5))
        .clipShape(.rect(cornerRadius: 10))
        .animation(.easeOut(duration: 0.2), value: copied)
    }
}
