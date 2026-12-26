//! Prompts for translation models that take chat messages, which llama.cpp formats with the model's
//! own chat template.
use crate::pfml::TranslateRequest;
use serde::{Deserialize, Serialize};

/// The messages a chat translation model gets for each sentence (`"engine": {"type": "chat", ...}` in
/// `models.json`). `{target}` becomes the target language's English name and `{text}` the sentence; an
/// empty `system` sends no system message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    #[serde(default)]
    pub system: String,
    pub user: String,
}

impl Prompt {
    /// `(role, content)` pairs for the chat template.
    pub fn messages(&self, r: &TranslateRequest) -> Vec<(&'static str, String)> {
        // `{text}` goes in last, so a sentence that happens to contain `{target}` is left as spoken.
        let fill = |t: &str| t.replace("{target}", language(r.target_lang)).replace("{text}", r.text);
        let system = (!self.system.is_empty()).then(|| ("system", fill(&self.system)));
        system.into_iter().chain([("user", fill(&self.user))]).collect()
    }
}

/// The English name of a target language the app offers, as an instruction to a model names it.
fn language(code: &str) -> &str {
    match code {
        "en" => "English",
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh-hans" => "Simplified Chinese",
        "zh-hant" => "Traditional Chinese",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "it" => "Italian",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "vi" => "Vietnamese",
        "th" => "Thai",
        "id" => "Indonesian",
        "ar" => "Arabic",
        "hi" => "Hindi",
        "nl" => "Dutch",
        "pl" => "Polish",
        _ => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_the_target_language_and_the_sentence() {
        let p = Prompt { system: "Translate to {target}.".into(), user: "{text}".into() };
        let r = TranslateRequest { text: "Say {target}.", target_lang: "ja", ..Default::default() };
        assert_eq!(p.messages(&r), [("system", "Translate to Japanese.".to_string()), ("user", "Say {target}.".to_string())]);
        let r = TranslateRequest { text: "x", target_lang: "zh-hant", ..Default::default() };
        assert_eq!(p.messages(&r)[0].1, "Translate to Traditional Chinese.");
        let one = Prompt { system: String::new(), user: "Translate to {target}: {text}".into() };
        let r = TranslateRequest { text: "x", target_lang: "xx", ..Default::default() };
        assert_eq!(one.messages(&r), [("user", "Translate to xx: x".to_string())], "no system message; an unknown code as is");
    }
}
