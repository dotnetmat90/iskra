//! The presets: the ONE table that names providers. Nothing else in the code does, so a changed
//! country or data location is a one-line edit here. Check each row against the provider's own
//! terms before each release (docs/AI.md).

#[derive(Debug, Clone, Copy)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// "anthropic" (Messages API) or "openai" (Chat Completions, which most others speak).
    pub kind: &'static str,
    pub url: &'static str,
    pub key_needed: bool,
    pub hq_country: &'static str,
    pub data_location: &'static str,
    /// Headquartered in the EU AND processes the data in the EU (the "European AI only" switch).
    /// Loopback providers are eligible by their address, not by this flag.
    pub eu: bool,
    /// The environment variable coding agents read the key from ("" for none).
    pub key_env: &'static str,
}

pub const PROVIDERS: &[ProviderInfo] = &[
    ProviderInfo { id: "anthropic", name: "Anthropic", kind: "anthropic", url: "https://api.anthropic.com/v1", key_needed: true, hq_country: "US", data_location: "US (by default)", eu: false, key_env: "ANTHROPIC_API_KEY" },
    ProviderInfo { id: "openai", name: "OpenAI", kind: "openai", url: "https://api.openai.com/v1", key_needed: true, hq_country: "US", data_location: "US", eu: false, key_env: "OPENAI_API_KEY" },
    ProviderInfo { id: "gemini", name: "Google Gemini", kind: "openai", url: "https://generativelanguage.googleapis.com/v1beta/openai", key_needed: true, hq_country: "US", data_location: "US/global", eu: false, key_env: "GEMINI_API_KEY" },
    ProviderInfo { id: "mistral", name: "Mistral AI", kind: "openai", url: "https://api.mistral.ai/v1", key_needed: true, hq_country: "FR", data_location: "EU", eu: true, key_env: "MISTRAL_API_KEY" },
    ProviderInfo { id: "openrouter", name: "OpenRouter", kind: "openai", url: "https://openrouter.ai/api/v1", key_needed: true, hq_country: "US", data_location: "depends on the routed model", eu: false, key_env: "OPENROUTER_API_KEY" },
    ProviderInfo { id: "groq", name: "Groq", kind: "openai", url: "https://api.groq.com/openai/v1", key_needed: true, hq_country: "US", data_location: "US", eu: false, key_env: "GROQ_API_KEY" },
    ProviderInfo { id: "ollama", name: "Ollama (this computer)", kind: "openai", url: "http://127.0.0.1:11434/v1", key_needed: false, hq_country: "", data_location: "this computer", eu: false, key_env: "" },
    ProviderInfo { id: "lmstudio", name: "LM Studio (this computer)", kind: "openai", url: "http://127.0.0.1:1234/v1", key_needed: false, hq_country: "", data_location: "this computer", eu: false, key_env: "" },
    ProviderInfo { id: "mistralrs", name: "mistral.rs (this computer)", kind: "openai", url: "http://127.0.0.1:1235/v1", key_needed: false, hq_country: "", data_location: "this computer", eu: false, key_env: "" },
];

pub fn preset(id: &str) -> Option<&'static ProviderInfo> {
    PROVIDERS.iter().find(|p| p.id == id)
}

/// The host part of a URL (no scheme, user info, port or path), lower-case. "" if there is none.
pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // After the LAST '@': "http://127.0.0.1@evil.example" is evil.example.
    let auth = auth.rsplit('@').next().unwrap_or_default();
    let host = match auth.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => auth.split(':').next().unwrap_or_default(),
    };
    host.to_ascii_lowercase()
}

/// True only for an http(s) URL whose host is a loopback address or "localhost". A LAN address is
/// not local: it counts as cloud.
pub fn is_loopback(url: &str) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    let h = host(url);
    h == "localhost" || h.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The EU member states' ISO codes: "European" means headquartered in one of them AND processing
/// the data in the EU.
pub const EU_COUNTRIES: &[&str] = &[
    "AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "GR", "HU", "IE", "IT", "LV", "LT", "LU", "MT", "NL", "PL", "PT", "RO", "SK", "SI", "ES", "SE",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_eu_row_is_headquartered_and_processed_in_the_eu() {
        let eu: Vec<_> = PROVIDERS.iter().filter(|p| p.eu).collect();
        assert!(!eu.is_empty());
        for p in eu {
            assert!(EU_COUNTRIES.contains(&p.hq_country), "{}: HQ {}", p.id, p.hq_country);
            assert!(p.data_location == "EU" || EU_COUNTRIES.contains(&p.data_location), "{}: data in {}", p.id, p.data_location);
            assert!(!is_loopback(p.url), "{}: local models are allowed by their address, not by this flag", p.id);
        }
    }

    #[test]
    fn no_us_provider_is_marked_european() {
        for id in ["anthropic", "openai", "gemini", "openrouter", "groq"] {
            let p = preset(id).unwrap();
            assert!(!p.eu && p.hq_country == "US", "{id}");
        }
    }
}
