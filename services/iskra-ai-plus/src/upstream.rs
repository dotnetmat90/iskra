//! The upstream providers and which one a request goes to. The keys live here and nowhere else:
//! they come from the environment or the secrets file, are read once, and are never printed.
use crate::auth::Secret;

#[derive(Clone, Debug)]
pub struct Upstream {
    pub name: &'static str,
    pub base: String,
    pub key: Secret,
    /// Headquartered in the EU and processing the data in the EU (Mistral AI, France).
    pub eu: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Upstreams {
    pub anthropic: Option<Upstream>,
    pub openai: Option<Upstream>,
    pub mistral: Option<Upstream>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    Messages,
    Chat,
    Audio,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NoUpstream {
    /// "European AI only" was asked for and no EU upstream is configured.
    Eu,
    /// Nothing is configured for this kind of request.
    None,
}

impl Upstreams {
    /// `get` reads a setting (the environment, then the secrets file).
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Upstreams {
        let one = |name: &'static str, key: &str, url: &str, default: &str, eu: bool| {
            get(key).filter(|k| !k.is_empty()).map(|k| Upstream { name, base: get(url).unwrap_or_else(|| default.into()).trim_end_matches('/').into(), key: Secret::new(k), eu })
        };
        Upstreams {
            anthropic: one("anthropic", "ANTHROPIC_API_KEY", "ISKRA_PLUS_ANTHROPIC_URL", "https://api.anthropic.com/v1", false),
            openai: one("openai", "OPENAI_API_KEY", "ISKRA_PLUS_OPENAI_URL", "https://api.openai.com/v1", false),
            mistral: one("mistral", "MISTRAL_API_KEY", "ISKRA_PLUS_MISTRAL_URL", "https://api.mistral.ai/v1", true),
        }
    }

    pub fn list(&self) -> Vec<&Upstream> {
        [&self.anthropic, &self.openai, &self.mistral].into_iter().flatten().collect()
    }

    pub fn has_eu(&self) -> bool {
        self.list().iter().any(|u| u.eu)
    }

    pub fn keys(&self) -> Vec<String> {
        self.list().iter().map(|u| u.key.expose().to_string()).collect()
    }

    /// With `eu_only` a request goes to an EU upstream or nowhere: never to another one.
    pub fn pick(&self, route: Route, eu_only: bool) -> Result<&Upstream, NoUpstream> {
        let found = match (route, eu_only) {
            // Mistral has no Messages API: a European-only client uses the OpenAI-style one.
            (Route::Messages, true) => None,
            (Route::Messages, false) => self.anthropic.as_ref(),
            (_, true) => self.mistral.as_ref(),
            (_, false) => self.openai.as_ref().or(self.mistral.as_ref()),
        };
        found.ok_or(if eu_only { NoUpstream::Eu } else { NoUpstream::None })
    }
}
