import SwiftUI

struct NewSecretView: View {
    @Environment(VaultModel.self) private var model
    @State private var name = ""
    @State private var value = ""
    @State private var note = ""
    @State private var detected: String?
    @State private var lifetime: Int?
    @FocusState private var focus: Field?

    private enum Field { case value, name, note }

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
        !name.isEmpty && nameProblem == nil && cleanValue.count >= 8 && !model.busy
    }

    var body: some View {
        Form {
            SwiftUI.Section {
                HStack {
                    SecureField("Wert", text: $value, prompt: Text("Key oder Token")).focused($focus, equals: .value)
                    // Reads the clipboard itself, so keys with several lines stay intact.
                    PasteButton(payloadType: String.self) { value = $0.first ?? "" }
                        .labelStyle(.titleOnly)
                }
                if let valueProblem {
                    hint(valueProblem, isError: true)
                } else if !cleanValue.isEmpty {
                    hint(detected.map { "Erkannt: \(ProviderName.of($0))" } ?? "Art nicht erkannt, wird allgemein gespeichert.")
                }
                TextField("Name", text: $name, prompt: Text("stripe-test-1")).focused($focus, equals: .name)
                hint(nameProblem ?? "Unter diesem Namen benutzt dein Agent das Secret.", isError: nameProblem != nil)
            }
            SwiftUI.Section {
                LifetimePicker(days: $lifetime)
                TextField("Notiz", text: $note, prompt: Text("Wofür ist es?")).focused($focus, equals: .note)
            } footer: {
                HStack {
                    Spacer()
                    Button("Abbrechen") { model.pane = model.visible.first.map { .secret($0.id) } }
                        .keyboardShortcut(.cancelAction)
                    Button("Speichern", action: save)
                        .buttonStyle(.borderedProminent).tint(.accentFill)
                        .keyboardShortcut(.defaultAction)
                        .disabled(!ready)
                }
                .controlSize(.large)
                .padding(.top, 8)
            }
        }
        .formStyle(.grouped)
        .frame(maxWidth: 560)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .navigationTitle("Neues Secret")
        .onAppear { focus = .value }
        .onDisappear { value = "" }
        .task(id: value) {
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            detected = cleanValue.count >= 8 ? await model.detect(cleanValue) : nil
            if let detected, name.isEmpty { name = suggestion(for: detected) }
        }
    }

    private func hint(_ text: String, isError: Bool = false) -> some View {
        Label {
            Text(text)
        } icon: {
            if isError { Image(systemName: "exclamationmark.circle") }
        }
        .font(.callout)
        .foregroundStyle(isError ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
    }

    private func suggestion(for provider: String) -> String {
        let base = String(provider.prefix(36))
        return (1...).lazy.map { "\(base)-\($0)" }.first { candidate in
            !model.secrets.contains { $0.name == candidate }
        }!
    }

    private func save() {
        Task {
            let saved = await model.add(
                name: name, value: cleanValue, days: lifetime, note: note)
            if saved { value = "" }
        }
    }
}

struct LifetimePicker: View {
    @Binding var days: Int?

    var body: some View {
        Picker("Läuft ab", selection: $days) {
            Text("Nie").tag(Int?.none)
            Text("In 30 Tagen").tag(Int?.some(30))
            Text("In 90 Tagen").tag(Int?.some(90))
            Text("In einem Jahr").tag(Int?.some(365))
        }
    }
}

enum ProviderName {
    private static let known = [
        "github": "GitHub", "gitlab": "GitLab", "openai": "OpenAI", "anthropic": "Anthropic",
        "stripe-live": "Stripe, Live-Modus", "stripe-test": "Stripe, Testmodus", "aws": "AWS",
        "google": "Google", "slack": "Slack", "npm": "npm", "sendgrid": "SendGrid",
        "huggingface": "Hugging Face", "digitalocean": "DigitalOcean", "jwt": "JSON Web Token",
        "private-key": "Privater Schlüssel", "supabase": "Supabase", "shopify": "Shopify",
        "telegram": "Telegram", "twilio": "Twilio", "linear": "Linear", "notion": "Notion",
        "figma": "Figma", "resend": "Resend", 
        "posthog": "PostHog", "sentry": "Sentry", "database-url": "Datenbank-Adresse",
        "groq": "Groq", "replicate": "Replicate", "openrouter": "OpenRouter",
        "stripe-webhook": "Stripe-Webhook", "tailscale": "Tailscale", "other": "Sonstiges",
    ]
    static func of(_ id: String) -> String { known[id] ?? id }
}

extension Secret {
    var providerName: String { ProviderName.of(provider) }
}
