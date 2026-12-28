import SwiftUI

struct SecretDetail: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    @State private var replacing = false
    @State private var newValue = ""
    @State private var expires: Date?
    @FocusState private var editing: Bool

    private var copied: Copied? { model.copied?.name == secret.name ? model.copied : nil }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                if let request = model.request { RequestCard(request: request) }
                card
                if replacing { replaceForm }
                Flow(spacing: 12) {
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
                            Label("Environment", systemImage: "square.stack.3d.up")
                        }
                    }
                    .menuStyle(.button).buttonStyle(QuietButtonStyle()).fixedSize()
                    .accessibilityLabel(secret.environment.map { "Environment \($0.name)" } ?? "Choose an environment")
                    NoteLine(secret: secret).layoutValue(key: Flow.FillsRow.self, value: 180)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .top, spacing: 18) {
                        approvals.frame(minWidth: 330)
                        runs.frame(minWidth: 230, maxWidth: 300)
                    }
                    VStack(spacing: 18) {
                        approvals
                        runs
                    }
                }
                facts
            }
            .frame(maxWidth: 980)
            .contentMargin()
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity)
        }
        .scrollEdgeEffectStyle(.soft, for: .top)
        .navigationTitle(secret.name)
        .toolbar(removing: .title)  // The name stands on the card, large and selectable.
        .toolbar {
            ToolbarSpacer(.flexible)
            ToolbarItem { UpdateButton() }.sharedBackgroundVisibility(.hidden)
            ToolbarItemGroup {
                Button("Replace Value", systemImage: "arrow.triangle.2.circlepath") { replacing = true }
                    .help("Replace Value")
                Button("Remove Secret", systemImage: "trash") { Task { await model.remove(secret) } }
                    .help("Remove this secret, asks for Touch ID")
            }
        }
        .animation(.smooth(duration: 0.25), value: replacing)
    }

    private var card: some View {
        SecretCard(provider: secret.kind, name: secret.name, daysLeft: secret.daysLeft, countdown: copied) {
            if let copied {
                TimelineView(.periodic(from: copied.start, by: 1)) { context in
                    let left = max(0, Int(copied.end.timeIntervalSince(context.date).rounded(.up)))
                    Text("Copied, clears in \(left) s").monospacedDigit()
                }
            } else if secret.source != nil {
                Label {
                    Text("The value lives in 1Password")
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
                Label(copied == nil ? "Copy" : "Copied", systemImage: copied == nil ? "touchid" : "checkmark")
                    .contentTransition(.symbolEffect(.replace))
            }
            .buttonStyle(CardButtonStyle(ink: secret.kind.color))
            .disabled(model.busy)
            .help("Asks for Touch ID (⇧⌘C)")
        }
    }

    private var replaceForm: some View {
        Pane(title: "Replace Value") {
            Field(label: "New value", focused: editing) {
                HStack {
                    SecureField("New value", text: $newValue, prompt: Text("Key or token")).focused($editing)
                    PasteButton(payloadType: String.self) { newValue = $0.first ?? "" }.labelStyle(.titleOnly).tint(.primary)
                }
            } hint: {
                Text("The name and the approved commands stay.")
            }
            ExpiryPicker(date: $expires)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel, action: closeReplace)
                    .buttonStyle(QuietButtonStyle()).keyboardShortcut(.cancelAction)
                Button("Replace") {
                    Task {
                        if await model.replace(secret, value: newValue, expires: expires) { closeReplace() }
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
        return Pane(title: "Allowed to use it") {
            if entries.isEmpty {
                Text("No command yet. When your agent wants to use this secret, Touch ID asks you first.")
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
        return Pane(title: "Recently used") {
            if entries.isEmpty { Text("Never.").foregroundStyle(.secondary) }
            ForEach(entries) { run in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Image(systemName: run.succeeded ? "checkmark.circle.fill" : "xmark.circle.fill")
                        .foregroundStyle(run.succeeded ? .green : .red)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(run.count > 1 ? "\(run.program) (\(run.count) times)" : run.program)
                            .fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                        Text("\(run.outcome), \(run.time.relative)").font(.callout).foregroundStyle(.secondary)
                    }
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    private var facts: some View {
        Pane(title: "Details") {
            Flow(spacing: 36, lineSpacing: 16) {
                fact("Created", secret.createdAt.day)
                ExpiryFact(secret: secret)
                if let owner = secret.resourceOwner { fact("Owner", owner) }
                if !secret.requestedPermissions.isEmpty {
                    fact("Requested permissions", secret.requestedPermissions.sorted { $0.key < $1.key }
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
            Label(secret.project ?? "Add to Project", systemImage: "folder")
        }
        .menuStyle(.button).buttonStyle(QuietButtonStyle()).fixedSize()
        .accessibilityLabel(secret.project.map { "Project \($0)" } ?? "Add to Project")
        .modifier(ProjectPrompt(title: "New Project", shown: $naming) { name in
            await model.update(secret, project: name)
        })
    }
}

struct ProjectChoices: View {
    @Environment(VaultModel.self) private var model
    let secret: Secret
    let create: () -> Void

    var body: some View {
        ForEach(model.choices, id: \.self) { project in
            Toggle(project == VaultModel.shared ? "Shared with all projects" : project, isOn: Binding(
                get: { secret.project == project },
                set: { on in Task { await model.update(secret, project: on ? project : "") } }))
        }
        Divider()
        Button("New Project …", action: create)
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
                Button("Save") { Task { await done(name) } }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || name.count > 40)
                Button("Cancel", role: .cancel) {}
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
            TextField("Note", text: Binding(get: { draft }, set: { self.draft = String($0.prefix(200)) }))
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
                Text(secret.note ?? "Add a note")
                    .foregroundStyle(secret.note == nil ? .secondary : .primary)
                    .frame(maxWidth: .infinity, minHeight: 28, alignment: .leading)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain).help("Edit the note")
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
            Button("Revoke") { Task { await model.forget(entry) } }
                .buttonStyle(QuietButtonStyle())
                .disabled(model.busy)
                .accessibilityLabel("Revoke approval: \(command)")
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
        exitCode == 0 ? "succeeded" : exitCode.map { "error \($0)" } ?? "cancelled"
    }

    static func grouped(_ entries: [Activity]) -> [Run] {
        entries.reduce(into: []) { runs, entry in
            let program = ((entry.programPath ?? "Unknown") as NSString).lastPathComponent
            if let last = runs.last, last.program == program, last.exitCode == entry.exitCode {
                runs[runs.count - 1].count += 1
            } else {
                runs.append(Run(id: entry.id, program: program, exitCode: entry.exitCode, time: entry.time))
            }
        }
    }
}
