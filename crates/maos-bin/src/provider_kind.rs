//! The provider API families a Host's configuration can name. Every build that reads the configuration has the word; what
//! meters a family's traffic is `egress_usage`'s, on Unix.

/// A provider API family a configured endpoint speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// Anthropic: `/v1/messages` and its OpenAI-compatible `/v1/chat/completions`.
    Anthropic,
    /// OpenAI: `/v1/chat/completions` and `/v1/responses`.
    OpenAi,
}

impl ProviderKind {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Anthropic, Self::OpenAi]
            .into_iter()
            .find(|kind| kind.name() == name)
    }
}
