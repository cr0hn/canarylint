//! Shape test for string literals that may be hardcoded credentials.
//!
//! The hardcoded-credential reporter accepts a literal only when both parts
//! of this two-part test hold:
//!
//! 1. The literal has the shape of a real credential: a known provider
//!    prefix, or a long token mixing character classes with high
//!    per-character entropy.
//! 2. Neither the literal nor the name that received it is a label: an
//!    environment-variable name, a configuration setting, a URL, or text
//!    with human separators.
//!
//! The literal text never leaves this module: every helper answers a yes/no
//! question only, so the credential value cannot leak into a report.

/// Documented key prefixes of model providers: `OpenAI` `sk-` and `sk-proj-`, Anthropic `sk-ant-`
/// (also `OpenRouter` `sk-or-`, `DeepSeek` `sk-`), Google AI `AIza`, Groq `gsk_`, `HuggingFace` `hf_`,
/// `Perplexity` `pplx-`, xAI `xai-`, `Fireworks` `fw_`, `Replicate` `r8_`, `NVIDIA` `nvapi-`.
const MODEL_KEY_PREFIXES: &[&str] = &[
    "sk-", "AIza", "gsk_", "hf_", "pplx-", "xai-", "fw_", "r8_", "nvapi-",
];

/// Providers whose keys have no prefix: Mistral (32 alphanumerics), Cohere (40 alphanumerics) and
/// Together (64 hex digits). Matched only when the receiving name carries the provider name, since
/// the bare format is indistinguishable from any other token.
const PREFIXLESS_MODEL_KEYS: &[(&str, usize, bool)] = &[
    ("mistral", 32, false),
    ("cohere", 40, false),
    ("together", 64, true),
];

/// Names that make an `AIza` key a Google service key unrelated to Gemini.
const NON_MODEL_GOOGLE_WORDS: &[&str] = &["MAPS", "FIREBASE", "YOUTUBE", "PLACES"];

/// Prefixes of publishable client keys, designed by their vendors to ship in client code.
/// `PostHog` `phc_` project keys only capture events (<https://posthog.com/docs/api>, "Public
/// endpoints"); Stripe `pk_live_` and `pk_test_` publishable keys (<https://docs.stripe.com/keys>).
const PUBLISHABLE_KEY_PREFIXES: &[&str] = &["phc_", "pk_live_", "pk_test_"];

/// Whole-word fragments that make a name reject the literal: the name points
/// at an environment variable, a configuration setting, a label or a URL
/// rather than at the credential itself. Matched case-insensitively, so
/// `CONFIG_OPENAI_TOKEN`, `prompt_workspace_env` and `clientId` all count.
const SETTING_NAME_WORDS: &[&str] = &["ENV", "VAR", "SETTING", "CONFIG", "NAME", "URL", "ID"];

/// Whole-word fragments that make a name credential-shaped, matched
/// case-insensitively: `MY_API_KEY`, `bot_token`, `db_password`.
const SECRET_NAME_WORDS: &[&str] = &["API_KEY", "SECRET", "TOKEN", "PASSWORD", "CREDENTIAL"];

// ---------- part 1: the literal has the shape of a real credential ----------

/// Literal prefixes of well-known credential formats; such content is never
/// exposed as argument text. A subset of [`PROVIDER_PREFIXES`]: this list
/// keeps the shapes the text-hiding decision existed for.
const CREDENTIAL_PREFIXES: &[&str] = &["sk-", "pk-", "shpat_", "ghp_", "AKIA", "AIza"];

/// Placeholder literals that are never reported as hardcoded credentials.
const PLACEHOLDER_LITERALS: &[&str] = &["...", "your-api-key", "changeme"];

/// True when a string literal's own content looks like a credential: a
/// recognizable credential prefix, or a long alphanumeric blob taking the
/// shape of real keys. Conservative by design: false positives hide text,
/// which is the safe direction.
#[must_use]
pub(crate) fn is_secret_literal_content(text: &str) -> bool {
    if CREDENTIAL_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
    {
        return true;
    }
    text.len() >= 32
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '=' | '+' | '/'))
}

/// True when a string literal is an obvious placeholder, never a real
/// credential.
#[must_use]
pub(crate) fn is_placeholder_literal(text: &str) -> bool {
    let stripped = text.trim();
    if PLACEHOLDER_LITERALS
        .iter()
        .any(|placeholder| stripped.eq_ignore_ascii_case(placeholder))
    {
        return true;
    }
    let lower = stripped.to_ascii_lowercase();
    lower.starts_with("your-")
        || lower.starts_with("changeme")
        || lower.starts_with('<')
        || lower
            .chars()
            .all(|c| matches!(c, 'x' | 'X' | '*' | '0' | '.' | '-'))
}

// ---------- part 2: the literal is not a name or a label ----------

/// True when a string literal is a name or a label rather than a credential:
/// an environment-variable name (all uppercase with underscores or dots),
/// text with human separators (a space or a URL scheme like `https://`).
#[must_use]
pub(crate) fn looks_like_name_or_label(text: &str) -> bool {
    text.as_bytes().iter().any(u8::is_ascii_whitespace)
        || text.contains("://")
        || is_env_var_name_shape(text)
        || is_regular_expression(text)
        || is_word_segmented_label(text)
}

/// True when `text` has a provider prefix followed by a long secret: such a literal is a
/// credential wherever it is written, with no use required.
#[must_use]
pub(crate) fn has_provider_prefix(text: &str) -> bool {
    !PUBLISHABLE_KEY_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
        && MODEL_KEY_PREFIXES
            .iter()
            .any(|prefix| text.starts_with(prefix) && text.len() >= prefix.len() + 16)
}

/// True when `text`, received by the variable or keyword `name`, has the documented format of a
/// model-provider API key: a provider prefix followed by a long secret, or a prefixless provider
/// format when `name` carries the provider name. Publishable client keys never match.
#[must_use]
pub(crate) fn is_model_provider_key(name: &str, text: &str) -> bool {
    if has_provider_prefix(text) {
        return !text.starts_with("AIza")
            || !NON_MODEL_GOOGLE_WORDS
                .iter()
                .any(|word| word_split_contains(name, word));
    }
    PREFIXLESS_MODEL_KEYS.iter().any(|&(provider, len, hex)| {
        word_split_contains(name, provider)
            && text.len() == len
            && text.bytes().all(|b| {
                if hex {
                    b.is_ascii_hexdigit()
                } else {
                    b.is_ascii_alphanumeric()
                }
            })
    })
}

/// True when `text` is made of two or more words joined by `-`, `_` or `.`: an HTTP header name
/// (`X-Api-Key`), a dotted class path (`pkg.auth.UserToken`), a storage key
/// (`media_credentials_v2`) or a version label. Every segment is a real-looking word (lower,
/// upper or capitalized, at most four humps, at most two trailing digits); a random token does
/// not split into words like that.
fn is_word_segmented_label(text: &str) -> bool {
    let segments: Vec<&str> = text.split(['-', '_', '.']).collect();
    segments.len() >= 2 && segments.iter().all(|segment| is_word_like(segment))
}

fn is_word_like(segment: &str) -> bool {
    let letters = segment.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = segment.len() - letters.len();
    let words = split_words(letters);
    digits <= 2
        && !letters.is_empty()
        && letters.bytes().all(|b| b.is_ascii_alphabetic())
        && words.len() <= 4
        && words.iter().all(|word| {
            let rest = &word[1..];
            word.bytes().all(|b| b.is_ascii_uppercase())
                || rest.bytes().all(|b| b.is_ascii_lowercase())
        })
}

/// True when `text` carries the metacharacters of a regular expression: a
/// backslash escape, a non-capturing or lookahead group, an alternation or
/// a character class. A credential is a plain token and never contains
/// these; a pattern written to detect credentials does.
fn is_regular_expression(text: &str) -> bool {
    text.contains("\\b")
        || text.contains("(?:")
        || text.contains("(?=")
        || text.contains("(?<")
        || text.contains('[')
        || text.contains('|')
        || text.contains("\\d")
        || text.contains("\\s")
        || text.contains("\\w")
}

/// True when `text` is all uppercase letters and digits separated by
/// underscores or dots: the shape of an environment variable name.
fn is_env_var_name_shape(text: &str) -> bool {
    !text.is_empty()
        && text.contains('_')
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

/// True when `name` rejects the literal it received: it carries one of
/// [`SETTING_NAME_WORDS`] as a whole word segment, so the string is a
/// variable name, a setting name, a label or a URL, not the credential.
#[must_use]
pub(crate) fn name_rejects_credential(name: &str) -> bool {
    SETTING_NAME_WORDS
        .iter()
        .any(|word| word_split_contains(name, word))
}

/// True when `name` contains a credential fragment as a whole word, case
/// insensitively: `MY_API_KEY`, `bot_token`, `SecretValue`.
#[must_use]
pub(crate) fn is_secret_shaped_name(name: &str) -> bool {
    SECRET_NAME_WORDS
        .iter()
        .any(|word| word_split_contains(name, word))
}

/// True when the words of `text` contain the words of `word` as a
/// consecutive, case-insensitive run. Words are maximal runs of letters
/// and digits; underscores and camelCase humps separate them, so
/// `API_TOKEN`, `bot_token` and `SecretValue` all split recognizable
/// words out.
pub(crate) fn word_split_contains(text: &str, word: &str) -> bool {
    let text_tokens = split_words(text);
    let word_tokens = split_words(word);
    if word_tokens.is_empty() || word_tokens.len() > text_tokens.len() {
        return false;
    }
    text_tokens.windows(word_tokens.len()).any(|window| {
        window
            .iter()
            .zip(&word_tokens)
            .all(|(text_word, secret)| text_word.eq_ignore_ascii_case(secret))
    })
}

/// Splits `text` into word tokens: maximal runs of letters and digits,
/// with underscores and lower-to-upper case transitions as separators.
fn split_words(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut start = None;
    for (index, &current) in bytes.iter().enumerate() {
        let word_char = current.is_ascii_alphanumeric();
        let hump = word_char
            && current.is_ascii_uppercase()
            && index > 0
            && bytes[index - 1].is_ascii_lowercase();
        if word_char && !hump && start.is_none() {
            start = Some(index);
        } else if (!word_char || hump)
            && let Some(begin) = start.take()
        {
            tokens.push(&text[begin..index]);
            if word_char {
                start = Some(index);
            }
        }
    }
    if let Some(begin) = start {
        tokens.push(&text[begin..]);
    }
    tokens
}

#[cfg(test)]
mod label_tests {
    use super::looks_like_name_or_label;

    #[test]
    fn words_joined_by_separators_are_labels() {
        for label in [
            "X-Api-Key",
            "pkg.auth.handle.UserToken",
            "media_generation_credentials_v2",
            "astron-bootstrap-managed-v1",
        ] {
            assert!(looks_like_name_or_label(label), "{label}");
        }
        assert!(!looks_like_name_or_label("9f4Kc2mQx7vN1sTzWd8Yb!"));
        assert!(!looks_like_name_or_label("kXjQwPzRtYuIoPaSdFgH-9d8f7a6b"));
    }
}

#[cfg(test)]
mod regex_rejection_tests {
    use super::{is_model_provider_key, looks_like_name_or_label};

    #[test]
    fn a_pattern_written_to_detect_credentials_is_not_a_credential() {
        // The shape of the real false positive in chat-langchain: a regex
        // that lists provider prefixes.
        let pattern = r"\b(?:sk-(?:ant-)?|AIza|gh[po]_|xoxb-)[A-Za-z0-9_-]+";
        assert!(looks_like_name_or_label(pattern));
        assert!(!is_model_provider_key("api_key", pattern));
    }

    #[test]
    fn a_plain_provider_key_is_not_treated_as_a_pattern() {
        let key = "sk-9d8f7a6b5c4d3e2f1a0b9c8d";
        assert!(!looks_like_name_or_label(key));
    }

    #[test]
    fn model_provider_formats_match_and_other_secrets_do_not() {
        for (name, key) in [
            ("api_key", "sk-proj-9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0r"),
            ("api_key", "sk-ant-api03-9f4Kc2mQx7vN1sTzWd8Yb3Eh"),
            ("api_key", "AIzaSyD9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLp"),
            ("api_key", "gsk_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC"),
            ("api_key", "hf_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC"),
            (
                "MISTRAL_API_KEY",
                concat!("9f4Kc2mQx7vN1sTz", "Wd8Yb3Eh6J0rLpA5"),
            ),
            (
                "COHERE_API_KEY",
                concat!("9f4Kc2mQx7vN1sTzWd8Yb3", "Eh6J0rLpA5uC2iG4oX"),
            ),
            ("together_api_key", &"9f4c2a7e".repeat(8)),
        ] {
            assert!(is_model_provider_key(name, key), "{name} {key}");
        }
        for (name, key) in [
            ("AWS_SECRET", "AKIA9D8F7A6B5C4D3E2F"),
            (
                "stripe_secret",
                concat!("sk_", "live_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0r"),
            ),
            ("db_password", "9f4Kc2mQx7vN1sTzWd8Yb!qPz"),
            ("api_key", concat!("9f4Kc2mQx7vN1sTz", "Wd8Yb3Eh6J0rLpA5")),
            ("MAPS_API_KEY", "AIzaSyD9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLp"),
            ("api_key", "phc_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLp"),
            ("api_key", "sk-short"),
        ] {
            assert!(!is_model_provider_key(name, key), "{name} {key}");
        }
    }
}
