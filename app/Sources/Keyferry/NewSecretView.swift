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
            return "Nur Kleinbuchstaben, Ziffern und Bindestriche, höchstens 40 Zeichen."
        }
        if model.secrets.contains(where: { $0.name == name }) { return "Dieser Name ist schon vergeben." }
        return nil
    }
    private var valueProblem: String? {
        (1..<8).contains(cleanValue.count) ? "Mindestens 8 Zeichen, sonst lässt sich der Wert nicht sicher schwärzen." : nil
    }
    private var ready: Bool {
        !name.isEmpty && nameProblem == nil && cleanValue.count >= 8 && project.count <= 40 && !model.busy
    }

    private var kind: Provider { .of(detected, name: name) }

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                SecretCard(provider: kind, name: name.isEmpty ? "Neues Secret" : name, daysLeft: lifetime, height: 160) {
                    if cleanValue.isEmpty { Text("Füge einen Key ein, dann erkennt Keyferry die Art.") } else { MaskedValue() }
                } action: {
                }
                form
            }
            .frame(maxWidth: 640)
            .padding(.horizontal, 26)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity)
        }
        .navigationTitle("Neues Secret")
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
            Field(label: "Wert", focused: focus == .value) {
                HStack {
                    SecureField("Wert", text: $value, prompt: Text("Key oder Token")).focused($focus, equals: .value)
                    // Reads the clipboard itself, so keys with several lines stay intact.
                    PasteButton(payloadType: String.self) { value = $0.first ?? "" }.labelStyle(.titleOnly).tint(.primary)
                }
            } hint: {
                if let valueProblem {
                    problem(valueProblem)
                } else if cleanValue.isEmpty {
                    Text("Auch möglich: Rechtsklick und „Automatisch ausfüllen“, oder ein 1Password-Verweis (`op://…`).")
                } else if detected == "1password" {
                    Text("Der Wert bleibt in 1Password. Keyferry holt ihn erst, wenn er gebraucht wird.")
                } else {
                    Text(detected == nil ? "Art nicht erkannt, wird allgemein gespeichert." : "Erkannt: \(kind.name)")
                }
            }
            HStack(alignment: .top, spacing: 16) {
                Field(label: "Name", focused: focus == .name) {
                    TextField("Name", text: $name, prompt: Text("stripe-test-1")).focused($focus, equals: .name)
                } hint: {
                    if let nameProblem { problem(nameProblem) } else { Text("So nennt dein Agent das Secret.") }
                }
                Field(label: "Projekt", focused: focus == .project) {
                    HStack {
                        TextField("Projekt", text: $project, prompt: Text("Shop")).focused($focus, equals: .project)
                        if !model.projects.isEmpty {
                            Menu("Vorhandenes Projekt wählen", systemImage: "chevron.down") {
                                ForEach(model.projects, id: \.self) { name in Button(name) { project = name } }
                            }
                            .menuStyle(.button).buttonStyle(.plain).labelStyle(.iconOnly)
                            .menuIndicator(.hidden).fixedSize()
                        }
                    }
                } hint: {
                    if project.count > 40 { problem("Höchstens 40 Zeichen.") }
                }
            }
            HStack(alignment: .top, spacing: 16) {
                Field(label: "Notiz", focused: focus == .note) {
                    TextField("Notiz", text: $note, prompt: Text("Wofür ist es?")).focused($focus, equals: .note)
                } hint: {
                }
                Field(label: "Umgebung", focused: false) { environmentMenu } hint: {
                }
            }
            LifetimePicker(days: $lifetime)
            HStack {
                Spacer()
                Button("Abbrechen") { model.pane = model.visible.first.map { .secret($0.id) } }
                    .buttonStyle(QuietButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button("Speichern", action: save)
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
            Picker("Umgebung", selection: Binding(get: { environment }, set: { chosen = .some($0) })) {
                Text("Keine").tag(Place?.none)
                ForEach(Place.allCases, id: \.self) { Text($0.name).tag(Place?.some($0)) }
            }
            .pickerStyle(.inline).labelsHidden()
        } label: {
            HStack(spacing: 8) {
                if let environment { PlaceDot(environment: environment) }
                Text(environment?.name ?? "Keine").foregroundStyle(environment == nil ? .secondary : .primary)
                Spacer(minLength: 0)
                Image(systemName: "chevron.down").accessibilityHidden(true)
            }
            .contentShape(.rect)
        }
        .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
        .accessibilityLabel("Umgebung: \(environment?.name ?? "keine")")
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
        // A reference already names the entry: op://Tresor/Eintrag/Feld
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
            Text("Läuft ab").fontWeight(.medium)
            Picker("Läuft ab", selection: $days) {
                Text("Nie").tag(Int?.none)
                Text("30 Tage").tag(Int?.some(30))
                Text("90 Tage").tag(Int?.some(90))
                Text("1 Jahr").tag(Int?.some(365))
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .controlSize(.large)
        }
    }
}
