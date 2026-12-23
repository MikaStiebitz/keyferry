import SwiftUI

/// How a kind of secret looks. The color belongs to the secret, not to the state of the app.
struct Provider: Equatable {
    let name: String
    let symbol: String
    let color: Color
    let logo: String?

    private init(_ name: String, _ symbol: String, _ hex: UInt32, logo: String? = nil) {
        self.name = name
        self.symbol = symbol
        self.logo = logo
        color = Color(
            red: Double(hex >> 16) / 255, green: Double(hex >> 8 & 255) / 255, blue: Double(hex & 255) / 255)
    }

    /// Test and live keys of one service belong together.
    var family: String { logo ?? name.lowercased() }

    /// "Stripe" for "Stripe, Testmodus".
    var brand: String { String(name.prefix { $0 != "," }) }

    static let other = Provider("Sonstiges", "key.horizontal", 0xC2412D)

    /// Many keys have no telling shape. Then the name decides: "paypal-shop" belongs to PayPal.
    static func of(_ id: String?, name: String = "") -> Provider {
        if let id, !["other", "jwt", "database-url"].contains(id), let provider = known[id] { return provider }
        let words = name.split(separator: "-").map { String($0) }
        let named = words.lazy.compactMap { known[aliases[$0] ?? $0] }.first
        return named ?? id.flatMap { known[$0] } ?? .other
    }

    private static let aliases = [
        "claude": "anthropic", "fly": "flyio", "postgresql": "postgres", "gcp": "google", "gemini": "google",
        "mongo": "mongodb", "hf": "huggingface", "jira": "atlassian", "s3": "aws",
    ]

    // White text sits on these, so each one keeps at least 4.5:1 against white.
    private static let known: [String: Provider] = [
        "github": Provider("GitHub", "arrow.triangle.branch", 0x2F5FD0, logo: "github"),
        "gitlab": Provider("GitLab", "arrow.triangle.branch", 0xC2410C, logo: "gitlab"),
        "openai": Provider("OpenAI", "sparkles", 0x0B7A66, logo: "openai"),
        "anthropic": Provider("Anthropic", "sparkles", 0xB04A28, logo: "anthropic"),
        "stripe": Provider("Stripe", "creditcard", 0x6D3FE0, logo: "stripe"),
        "stripe-live": Provider("Stripe, Live-Modus", "creditcard", 0x6D3FE0, logo: "stripe"),
        "stripe-test": Provider("Stripe, Testmodus", "creditcard", 0x6D3FE0, logo: "stripe"),
        "stripe-webhook": Provider("Stripe-Webhook", "creditcard", 0x6D3FE0, logo: "stripe"),
        "supabase": Provider("Supabase", "cylinder.split.1x2", 0x15803D, logo: "supabase"),
        "vercel": Provider("Vercel", "triangle", 0x3F3F46, logo: "vercel"),
        "cloudflare": Provider("Cloudflare", "cloud", 0xB84A0E, logo: "cloudflare"),
        "netlify": Provider("Netlify", "cloud", 0x0F766E, logo: "netlify"),
        "firebase": Provider("Firebase", "flame", 0xC03A12, logo: "firebase"),
        "clerk": Provider("Clerk", "person.badge.key", 0x5B45E0, logo: "clerk"),
        "aws": Provider("AWS", "cloud", 0xB45309, logo: "aws"),
        "google": Provider("Google", "cloud", 0x1D67CC, logo: "google"),
        "digitalocean": Provider("DigitalOcean", "cloud", 0x1467D6, logo: "digitalocean"),
        "railway": Provider("Railway", "tram", 0x5B3A8C, logo: "railway"),
        "render": Provider("Render", "cloud", 0x4A5168, logo: "render"),
        "flyio": Provider("Fly.io", "paperplane", 0x6D3FC4, logo: "flyio"),
        "docker": Provider("Docker", "shippingbox", 0x1D63C7, logo: "docker"),
        "neon": Provider("Neon", "cylinder.split.1x2", 0x0B7A5B, logo: "neon"),
        "planetscale": Provider("PlanetScale", "cylinder.split.1x2", 0x52525B, logo: "planetscale"),
        "mongodb": Provider("MongoDB", "cylinder.split.1x2", 0x2C7A3F, logo: "mongodb"),
        "redis": Provider("Redis", "cylinder.split.1x2", 0xC4302B, logo: "redis"),
        "postgres": Provider("PostgreSQL", "cylinder.split.1x2", 0x336791, logo: "postgres"),
        "database-url": Provider("Datenbank-Adresse", "cylinder.split.1x2", 0x0E7490),
        "slack": Provider("Slack", "bubble.left.and.bubble.right", 0x8E2A7E, logo: "slack"),
        "discord": Provider("Discord", "bubble.left.and.bubble.right", 0x4B57D6, logo: "discord"),
        "telegram": Provider("Telegram", "paperplane", 0x1A73A6, logo: "telegram"),
        "twilio": Provider("Twilio", "phone", 0xC8283C, logo: "twilio"),
        "sendgrid": Provider("SendGrid", "envelope", 0x17719C, logo: "sendgrid"),
        "resend": Provider("Resend", "envelope", 0x4A5168, logo: "resend"),
        "npm": Provider("npm", "shippingbox", 0xC4302B, logo: "npm"),
        "pypi": Provider("PyPI", "shippingbox", 0x2F6E9F, logo: "pypi"),
        "expo": Provider("Expo", "iphone", 0x3F3F46, logo: "expo"),
        "revenuecat": Provider("RevenueCat", "creditcard", 0xC93A3A, logo: "revenuecat"),
        "paypal": Provider("PayPal", "creditcard", 0x1F4FA3, logo: "paypal"),
        "huggingface": Provider("Hugging Face", "sparkles", 0x996000, logo: "huggingface"),
        "groq": Provider("Groq", "sparkles", 0xC2410C),
        "replicate": Provider("Replicate", "sparkles", 0x57534E, logo: "replicate"),
        "openrouter": Provider("OpenRouter", "sparkles", 0x4F46E5, logo: "openrouter"),
        "perplexity": Provider("Perplexity", "sparkles", 0x1B7480, logo: "perplexity"),
        "mistral": Provider("Mistral", "sparkles", 0xC2410C, logo: "mistral"),
        "deepseek": Provider("DeepSeek", "sparkles", 0x3F57E0, logo: "deepseek"),
        "xai": Provider("xAI", "sparkles", 0x3F3F46),
        "elevenlabs": Provider("ElevenLabs", "waveform", 0x3F3F46, logo: "elevenlabs"),
        "shopify": Provider("Shopify", "bag", 0x4A7610, logo: "shopify"),
        "airtable": Provider("Airtable", "tablecells", 0x1577A8, logo: "airtable"),
        "hubspot": Provider("HubSpot", "person.2", 0xC2410C, logo: "hubspot"),
        "atlassian": Provider("Atlassian", "checklist", 0x1457C4, logo: "atlassian"),
        "linear": Provider("Linear", "checklist", 0x5258C7, logo: "linear"),
        "notion": Provider("Notion", "doc.text", 0x57575F, logo: "notion"),
        "figma": Provider("Figma", "paintbrush.pointed", 0xBE3F1E, logo: "figma"),
        "dropbox": Provider("Dropbox", "folder", 0x1458D6, logo: "dropbox"),
        "mapbox": Provider("Mapbox", "map", 0x3B5BDB, logo: "mapbox"),
        "algolia": Provider("Algolia", "magnifyingglass", 0x2F4FE0, logo: "algolia"),
        "posthog": Provider("PostHog", "chart.bar", 0xB45309, logo: "posthog"),
        "sentry": Provider("Sentry", "ladybug", 0x6B3FA0, logo: "sentry"),
        "datadog": Provider("Datadog", "chart.xyaxis.line", 0x632CA6, logo: "datadog"),
        "doppler": Provider("Doppler", "key.horizontal", 0x4048C8),
        "tailscale": Provider("Tailscale", "network", 0x475569, logo: "tailscale"),
        "1password": Provider("1Password", "key.horizontal", 0x1A5FD0, logo: "1password"),
        "jwt": Provider("JSON Web Token", "person.text.rectangle", 0x7A3EB1, logo: "jwt"),
        "private-key": Provider("Privater Schlüssel", "key.horizontal", 0x475569),
    ]
}

extension Secret {
    var kind: Provider { .of(provider, name: name) }
}

/// The logo of the provider, or a symbol where there is none.
struct ProviderMark: View {
    let provider: Provider
    let size: CGFloat

    var body: some View {
        if let logo = provider.logo.flatMap(Self.image) {
            Image(nsImage: logo).resizable().scaledToFit().frame(width: size, height: size)
        } else {
            Image(systemName: provider.symbol).font(.system(size: size * 0.9, weight: .semibold))
        }
    }

    @MainActor private static var loaded: [String: NSImage] = [:]

    private static func image(_ name: String) -> NSImage? {
        if let image = loaded[name] { return image }
        guard let url = Bundle.main.url(forResource: name, withExtension: "svg", subdirectory: "logos"),
            let image = NSImage(contentsOf: url)
        else { return nil }
        image.isTemplate = true
        image.size = NSSize(width: 256, height: 256)  // Stays sharp as the large mark on the card.
        loaded[name] = image
        return image
    }
}

/// The light in front of an environment's name. The word carries the meaning, the color only helps to find it.
struct PlaceDot: View {
    let environment: Place

    var body: some View {
        Circle().fill(color).frame(width: 8, height: 8).accessibilityHidden(true)
    }

    private var color: Color {
        switch environment {
        case .development: .gray
        case .test: .green
        case .staging: .orange
        case .production: .red
        }
    }
}

/// The line below a name: where the key counts, or else what it is, and when it runs out.
struct SecretStatus: View {
    let secret: Secret

    var body: some View {
        HStack(spacing: 5) {
            if let environment = secret.environment {
                PlaceDot(environment: environment)
                Text(environment.name)
            }
            if secret.expiresSoon, let days = secret.daysLeft {
                ExpiryLabel(days: days).padding(.leading, secret.environment == nil ? 0 : 5)
            } else if secret.environment == nil {
                Text(secret.kind.name)
            }
        }
        .font(.callout).foregroundStyle(.secondary).lineLimit(1)
    }
}

/// The provider's sign: a small glossy tile, used wherever a secret appears in a list.
struct ProviderTile: View {
    let provider: Provider
    var size: CGFloat = 32

    var body: some View {
        ProviderMark(provider: provider, size: size * 0.54)
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(provider.color.gradient, in: shape)
            .overlay(shape.strokeBorder(.linearGradient(
                colors: [.white.opacity(0.55), .white.opacity(0.08)], startPoint: .top, endPoint: .bottom)))
            .accessibilityHidden(true)
    }

    private var shape: RoundedRectangle { .rect(cornerRadius: size * 0.3) }
}
