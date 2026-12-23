import SwiftUI

struct NewSecretView: View {
    @Environment(VaultModel.self) private var model
    @State private var name = ""
    @State private var value = ""
    @State private var note = ""
    @State private var project = ""
    @State private var suggested = ""
    @State private var chosen: Place??
    /// Follows the key until the user decides.
    private var environment: Place? { chosen ?? .guess(provider: detected, name: name) }
    @State private var detected: String?
    @State private var lifetime: Int?
    @FocusState private var focus: Entry?

    private enum Entry { case value, name, project, note }

    private var cleanValue: String { value.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var nameProblem: String? {
        if name.isEmpty { return nil }
        if name.wholeMatch(of: /[a-z0-9][a-z0-9\-]{0,39}/) == nil {
            return "Only lowercase letters, digits and hyphens, at most 40 characters."
        }
        if model.secrets.contains(where: { $0.name == name }) { return "This name is already taken." }
        return nil
    }
    private var valueProblem: String? {
        (1..<8).contains(cleanValue.count) ? "At least 8 characters, or the value cannot be redacted reliably." : nil
    }
    private var ready: Bool {
        !name.isEmpty && nameProblem == nil && cleanValue.count >= 8 && project.count <= 40 && !model.busy
    }

    private var kind: Provider { .of(detected, name: name) }

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                SecretCard(provider: kind, name: name.isEmpty ? "New Secret" : name, daysLeft: lifetime, height: 160) {
                    if cleanValue.isEmpty { Text("Paste a key and Keyferry tells you what it is.") } else { MaskedValue() }
                } action: {
                }
                form
            }
            .frame(maxWidth: 640)
            .padding(.horizontal, 26)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity)
        }
        .navigationTitle("New Secret")
        .toolbar(removing: .title)
        .tint(kind.color)
        .onAppear { focus = .value }
        .onChange(of: kind) { model.draftTint = kind.color }
        .onChange(of: project) { suggest() }
        .onDisappear {
            value = ""
            model.draftTint = nil
        }
        .task(id: value) {
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            detected = cleanValue.count >= 8 ? await model.detect(cleanValue) : nil
            suggest()
        }
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: 18) {
            Field(label: "Value", focused: focus == .value) {
                HStack {
                    SecureField("Value", text: $value, prompt: Text("Key or token")).focused($focus, equals: .value)
                    // Reads the clipboard itself, so keys with several lines stay intact.
                    PasteButton(payloadType: String.self) { value = $0.first ?? "" }.labelStyle(.titleOnly).tint(.primary)
                }
            } hint: {
                if let valueProblem {
                    problem(valueProblem)
                } else if cleanValue.isEmpty {
                    Text("You can also right-click and choose AutoFill, or paste a 1Password reference (`op://…`).")
                } else if detected == "1password" {
                    Text("The value stays in 1Password. Keyferry fetches it only when it is needed.")
                } else {
                    Text(detected == nil ? "Unknown kind, stored as a general secret." : "Recognized: \(kind.name)")
                }
            }
            HStack(alignment: .top, spacing: 16) {
                Field(label: "Name", focused: focus == .name) {
                    TextField("Name", text: $name, prompt: Text("stripe-test-1")).focused($focus, equals: .name)
                } hint: {
                    if let nameProblem { problem(nameProblem) } else { Text("Your agent uses this name.") }
                }
                Field(label: "Project", focused: focus == .project) {
                    HStack {
                        TextField("Project", text: $project, prompt: Text("Shop")).focused($focus, equals: .project)
                        if !model.projects.isEmpty {
                            Menu("Choose an existing project", systemImage: "chevron.down") {
                                ForEach(model.projects, id: \.self) { name in Button(name) { project = name } }
                            }
                            .menuStyle(.button).buttonStyle(.plain).labelStyle(.iconOnly)
                            .menuIndicator(.hidden).fixedSize()
                        }
                    }
                } hint: {
                    if project.count > 40 { problem("At most 40 characters.") }
                }
            }
            HStack(alignment: .top, spacing: 16) {
                Field(label: "Note", focused: focus == .note) {
                    TextField("Note", text: $note, prompt: Text("What is it for?")).focused($focus, equals: .note)
                } hint: {
                }
                Field(label: "Environment", focused: false) { environmentMenu } hint: {
                }
            }
            LifetimePicker(days: $lifetime)
            HStack {
                Spacer()
                Button("Cancel") { model.pane = model.visible.first.map { .secret($0.id) } }
                    .buttonStyle(QuietButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button("Save", action: save)
                    .buttonStyle(.glassProminent)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!ready)
            }
            .controlSize(.large)
        }
        .padding(20)
        .pane()
    }

    private var environmentMenu: some View {
        Menu {
            Picker("Environment", selection: Binding(get: { environment }, set: { chosen = .some($0) })) {
                Text("None").tag(Place?.none)
                ForEach(Place.allCases, id: \.self) { Text($0.name).tag(Place?.some($0)) }
            }
            .pickerStyle(.inline).labelsHidden()
        } label: {
            HStack(spacing: 8) {
                if let environment { PlaceDot(environment: environment) }
                Text(environment?.name ?? "None").foregroundStyle(environment == nil ? .secondary : .primary)
                Spacer(minLength: 0)
                Image(systemName: "chevron.down").accessibilityHidden(true)
            }
            .contentShape(.rect)
        }
        .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
        .accessibilityLabel("Environment: \(environment?.name ?? "none")")
    }

    private func problem(_ text: String) -> some View {
        Label(text, systemImage: "exclamationmark.circle").foregroundStyle(.red)
    }

    /// Fills in the name until the user picks their own: provider and project say it all.
    private func suggest() {
        guard let detected, name == suggested else { return }
        let plain = project.lowercased()
            .replacing("ä", with: "ae").replacing("ö", with: "oe").replacing("ü", with: "ue").replacing("ß", with: "ss")
            .folding(options: .diacriticInsensitive, locale: nil)
        // A reference already names the entry: op://Vault/Item/field
        let entry = cleanValue.split(separator: "/").dropFirst(2).first.map { $0.lowercased() }
        let kind = detected == "1password" ? entry ?? detected : detected
        let words = kind.split { !$0.isASCII || !($0.isLetter || $0.isNumber) }.map(String.init) + plain.split { !("a"..."z").contains($0) && !("0"..."9").contains($0) }.map(String.init)
        let base = String(words.joined(separator: "-").prefix(36))
        let taken = Set(model.secrets.map(\.name))
        let names = (1...).lazy.map { "\(base)-\($0)" }
        name = !project.isEmpty && !taken.contains(base) ? base : names.first { !taken.contains($0) }!
        suggested = name
    }

    private func save() {
        Task {
            let saved = await model.add(
                name: name, value: cleanValue, days: lifetime, note: note, project: project, environment: environment)
            if saved { value = "" }
        }
    }
}

struct LifetimePicker: View {
    @Binding var days: Int?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Expires").fontWeight(.medium)
            Picker("Expires", selection: $days) {
                Text("Never").tag(Int?.none)
                Text("30 days").tag(Int?.some(30))
                Text("90 days").tag(Int?.some(90))
                Text("1 year").tag(Int?.some(365))
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .controlSize(.large)
        }
    }
}
