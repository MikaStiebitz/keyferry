import SwiftUI

struct SecretDetail: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    @State private var replacing = false
    @State private var newValue = ""
    @State private var lifetime: Int?
    @FocusState private var editing: Bool

    private var copied: Copied? { model.copied?.name == secret.name ? model.copied : nil }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                card
                if replacing { replaceForm }
                HStack(spacing: 12) {
                    ProjectMenu(secret: secret)
                    Menu {
                        PlaceChoices(secret: secret)
                    } label: {
                        if let environment = secret.environment {
                            HStack(spacing: 7) {
                                PlaceDot(environment: environment)
                                Text(environment.name)
                            }
                        } else {
                            Label("Umgebung", systemImage: "square.stack.3d.up")
                        }
                    }
                    .menuStyle(.button).buttonStyle(QuietButtonStyle()).fixedSize()
                    .accessibilityLabel(secret.environment.map { "Umgebung \($0.name)" } ?? "Umgebung wählen")
                    NoteLine(secret: secret)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .top, spacing: 18) {
                        approvals.frame(minWidth: 330)
                        runs.frame(width: 250)
                    }
                    VStack(spacing: 18) {
                        approvals
                        runs
                    }
                }
                facts
            }
            .frame(maxWidth: 820)
            .padding(.horizontal, 26)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity)
        }
        .scrollEdgeEffectStyle(.soft, for: .top)
        .navigationTitle(secret.name)
        .toolbar(removing: .title)  // The name stands on the card, large and selectable.
        .toolbar {
            ToolbarSpacer(.flexible)
            ToolbarItemGroup {
                Button("Wert ersetzen", systemImage: "arrow.triangle.2.circlepath") { replacing = true }
                    .help("Wert ersetzen")
                Button("Secret entfernen", systemImage: "trash") { Task { await model.remove(secret) } }
                    .help("Secret entfernen, fragt nach Touch ID")
            }
        }
        .animation(.smooth(duration: 0.25), value: replacing)
    }

    private var card: some View {
        SecretCard(provider: secret.kind, name: secret.name, daysLeft: secret.daysLeft, countdown: copied) {
            if let copied {
                TimelineView(.periodic(from: copied.start, by: 1)) { context in
                    let left = max(0, Int(copied.end.timeIntervalSince(context.date).rounded(.up)))
                    Text("Kopiert, wird in \(left) s geleert").monospacedDigit()
                }
            } else if secret.source != nil {
                Label {
                    Text("Der Wert liegt in 1Password")
                } icon: {
                    ProviderMark(provider: .of(secret.source), size: 16)
                }
            } else {
                MaskedValue()
            }
        } action: {
            Button {
                Task { await model.copy(secret) }
            } label: {
                Label(copied == nil ? "Kopieren" : "Kopiert", systemImage: copied == nil ? "touchid" : "checkmark")
                    .contentTransition(.symbolEffect(.replace))
            }
            .buttonStyle(CardButtonStyle(ink: secret.kind.color))
            .disabled(model.busy)
            .help("Fragt nach Touch ID (⇧⌘C)")
        }
    }

    private var replaceForm: some View {
        Pane(title: "Wert ersetzen") {
            Field(label: "Neuer Wert", focused: editing) {
                HStack {
                    SecureField("Neuer Wert", text: $newValue, prompt: Text("Key oder Token")).focused($editing)
                    PasteButton(payloadType: String.self) { newValue = $0.first ?? "" }.labelStyle(.titleOnly).tint(.primary)
                }
            } hint: {
                Text("Name und freigegebene Befehle bleiben erhalten.")
            }
            LifetimePicker(days: $lifetime)
            HStack {
                Spacer()
                Button("Abbrechen", role: .cancel, action: closeReplace)
                    .buttonStyle(QuietButtonStyle()).keyboardShortcut(.cancelAction)
                Button("Ersetzen") {
                    Task {
                        if await model.replace(secret, value: newValue, days: lifetime) { closeReplace() }
                    }
                }
                .buttonStyle(.glassProminent).tint(secret.kind.color)
                .disabled(newValue.count < 8 || model.busy)
                .keyboardShortcut(.defaultAction)
            }
            .controlSize(.large)
        }
        .onAppear { editing = true }
    }

    private func closeReplace() {
        newValue = ""
        replacing = false
    }

    private var approvals: some View {
        let entries = model.approvals(for: secret)
        return Pane(title: "Darf es benutzen") {
            if entries.isEmpty {
                Text("Noch kein Befehl. Will dein Agent dieses Secret benutzen, fragt Touch ID dich zuerst.")
                    .foregroundStyle(.secondary)
            }
            ForEach(entries) { entry in
                ApprovalRow(entry: entry)
                if entry != entries.last { Divider() }
            }
        }
    }

    private var runs: some View {
        let entries = Run.grouped(model.runs(of: secret)).prefix(6)
        return Pane(title: "Zuletzt benutzt") {
            if entries.isEmpty { Text("Noch nie.").foregroundStyle(.secondary) }
            ForEach(entries) { run in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Image(systemName: run.succeeded ? "checkmark.circle.fill" : "xmark.circle.fill")
                        .foregroundStyle(run.succeeded ? .green : .red)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(run.count > 1 ? "\(run.program) (\(run.count)-mal)" : run.program)
                            .fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                        Text("\(run.outcome), \(run.time.relative)").font(.callout).foregroundStyle(.secondary)
                    }
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    private var facts: some View {
        Pane(title: "Angaben") {
            HStack(alignment: .top, spacing: 36) {
                fact("Angelegt", secret.createdAt.day)
                fact("Läuft ab", secret.expiresAt?.day ?? "Nie")
                if let owner = secret.resourceOwner { fact("Besitzer", owner) }
                if !secret.requestedPermissions.isEmpty {
                    fact("Angeforderte Rechte", secret.requestedPermissions.sorted { $0.key < $1.key }
                        .map { "\($0.key): \($0.value)" }.joined(separator: "\n"))
                }
            }
        }
    }

    private func fact(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.callout).foregroundStyle(.secondary)
            Text(value).textSelection(.enabled)
        }
        .accessibilityElement(children: .combine)
    }
}

/// Shows the project and moves the secret to another one.
private struct ProjectMenu: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    @State private var naming = false

    var body: some View {
        Menu {
            ProjectChoices(secret: secret) { naming = true }
        } label: {
            Label(secret.project ?? "Projekt zuordnen", systemImage: "folder")
        }
        .menuStyle(.button).buttonStyle(QuietButtonStyle()).fixedSize()
        .accessibilityLabel(secret.project.map { "Projekt \($0)" } ?? "Projekt zuordnen")
        .modifier(ProjectPrompt(title: "Neues Projekt", shown: $naming) { name in
            await model.update(secret, project: name)
        })
    }
}

struct ProjectChoices: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    let create: () -> Void

    var body: some View {
        ForEach(model.projects, id: \.self) { project in
            Toggle(project, isOn: Binding(
                get: { secret.project == project },
                set: { on in Task { await model.update(secret, project: on ? project : "") } }))
        }
        if !model.projects.isEmpty { Divider() }
        Button("Neues Projekt …", action: create)
    }
}

struct PlaceChoices: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret

    var body: some View {
        ForEach(Place.allCases, id: \.self) { environment in
            Toggle(environment.name, isOn: Binding(
                get: { secret.environment == environment },
                set: { on in Task { await model.update(secret, environment: .some(on ? environment : nil)) } }))
        }
    }
}

/// Asks for the name of a project.
struct ProjectPrompt: ViewModifier {
    let title: String
    @Binding var shown: Bool
    var start = ""
    let done: (String) async -> Void
    @State private var name = ""

    func body(content: Content) -> some View {
        content
            .onChange(of: shown) { if shown { name = start } }
            .alert(title, isPresented: $shown) {
                TextField("Name", text: $name)
                Button("Sichern") { Task { await done(name) } }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || name.count > 40)
                Button("Abbrechen", role: .cancel) {}
            }
    }
}

/// The note turns into a text field when clicked.
private struct NoteLine: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    @State private var draft: String?
    @FocusState private var editing: Bool

    var body: some View {
        if let draft {
            TextField("Notiz", text: Binding(get: { draft }, set: { self.draft = String($0.prefix(200)) }))
                .textFieldStyle(.plain).focused($editing)
                .padding(.horizontal, 12).frame(minHeight: 28)
                .background(.primary.opacity(0.07), in: .capsule)
                .overlay(Capsule().strokeBorder(.tint, lineWidth: 2))
                .onAppear { editing = true }
                .onSubmit(save)
                .onExitCommand { self.draft = nil }
                .onChange(of: editing) { if !editing { save() } }
        } else {
            Button { draft = secret.note ?? "" } label: {
                Text(secret.note ?? "Notiz hinzufügen")
                    .foregroundStyle(secret.note == nil ? .secondary : .primary)
                    .frame(maxWidth: .infinity, minHeight: 28, alignment: .leading)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain).help("Notiz bearbeiten")
        }
    }

    private func save() {
        guard let text = draft else { return }
        draft = nil
        if text != secret.note ?? "" { Task { await model.update(secret, note: text) } }
    }
}

private struct ApprovalRow: View {
    @Environment(VaultModel.self) private var model
    let entry: Approval

    private var command: String { entry.argv.joined(separator: " ") }

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(command).font(.callout.monospaced().weight(.medium)).lineLimit(3).textSelection(.enabled)
                Text((entry.cwd as NSString).abbreviatingWithTildeInPath)
                    .font(.callout).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 0)
            Button("Entziehen") { Task { await model.forget(entry) } }
                .buttonStyle(QuietButtonStyle())
                .disabled(model.busy)
                .accessibilityLabel("Freigabe entziehen: \(command)")
        }
    }
}

/// The same command run several times in a row counts as one line.
private struct Run: Identifiable {
    let id: UUID
    let program: String
    let exitCode: Int?
    let time: Date
    var count = 1

    var succeeded: Bool { exitCode == 0 }
    var outcome: String {
        exitCode == 0 ? "erfolgreich" : exitCode.map { "Fehler \($0)" } ?? "abgebrochen"
    }

    static func grouped(_ entries: [Activity]) -> [Run] {
        entries.reduce(into: []) { runs, entry in
            let program = ((entry.programPath ?? "Unbekannt") as NSString).lastPathComponent
            if let last = runs.last, last.program == program, last.exitCode == entry.exitCode {
                runs[runs.count - 1].count += 1
            } else {
                runs.append(Run(id: entry.id, program: program, exitCode: entry.exitCode, time: entry.time))
            }
        }
    }
}
