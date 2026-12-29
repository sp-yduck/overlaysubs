use crate::chat::Prompt;
use crate::tier::Tier;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Asr,
    Translator,
    Vad,
    /// Speaker embeddings, for telling speakers apart (optional, `diarize` builds).
    Speaker,
    /// Speaker segmentation: where the speaker changes (optional, `diarize` builds).
    Segmentation,
}

/// What runs a model. `models.json` names one only where the kind's original engine does not run the model
/// (see [`ModelDef::engine`]), so files written before there was a choice keep loading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Engine {
    /// whisper.cpp.
    Whisper,
    /// sherpa-onnx's offline recognizer, on the CPU (`sherpa` builds). `model_type` is sherpa-onnx's
    /// ("transducer", "nemo_transducer"): the model's file is the encoder, and `extra` holds the
    /// `decoder`, `joiner` and `tokens` files.
    Sherpa { model_type: String },
    /// llama.cpp with PLaMo 3 Translate's PFML3 prompt (`pfml`).
    Pfml,
    /// llama.cpp with the model's own chat template, given the messages in [`Prompt`].
    Chat(Prompt),
}

impl Engine {
    /// The kind of model this engine runs.
    fn kind(&self) -> Kind {
        match self {
            Engine::Whisper | Engine::Sherpa { .. } => Kind::Asr,
            Engine::Pfml | Engine::Chat(_) => Kind::Translator,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDef {
    pub id: String,
    pub kind: Kind,
    pub label: String,
    pub url: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    /// Tiers for which this model is the automatic choice.
    #[serde(default)]
    pub default_for: Vec<Tier>,
    /// As `models.json` has it; [`ModelDef::engine`] resolves an absent one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    engine: Option<Engine>,
    /// The languages the model handles, as the app's codes (`ui/shared/i18n.js`; "zh" is both Chinese scripts); empty
    /// for every language the app offers. The settings window offers only these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub langs: Vec<String>,
    /// A license the terms of use do not name, shown on the About screen while the model is selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<License>,
    /// More files the model needs, each with the part it plays for its engine (`role`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<ModelFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct License {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelFile {
    pub role: String,
    pub url: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

impl ModelDef {
    /// Every file of the model, its own first: (url, file, size, sha256).
    pub fn files(&self) -> impl Iterator<Item = (&str, &str, u64, &str)> {
        let extra = self.extra.iter().map(|f| (f.url.as_str(), f.file.as_str(), f.size, f.sha256.as_str()));
        std::iter::once((self.url.as_str(), self.file.as_str(), self.size, self.sha256.as_str())).chain(extra)
    }

    /// The engine that runs this model: the one `models.json` names, else the one its kind always had
    /// (whisper.cpp for speech recognition, PLaMo's prompt for translation). None for the kinds that have
    /// no choice (VAD and the speaker models).
    pub fn engine(&self) -> Option<Engine> {
        self.engine.clone().or(match self.kind {
            Kind::Asr => Some(Engine::Whisper),
            Kind::Translator => Some(Engine::Pfml),
            Kind::Vad | Kind::Speaker | Kind::Segmentation => None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Registry {
    pub models: Vec<ModelDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub asr: String,
    pub translator: String,
    pub vad: String,
}

impl Registry {
    pub fn parse(json: &str) -> Result<Self, String> {
        let r: Registry = serde_json::from_str(json).map_err(|e| e.to_string())?;
        // A models.json in the config dir is the user's: refuse a model its engine cannot run here, not at load.
        // Every model's files share one folder, and sherpa-onnx models come with names like `tokens.txt`.
        let mut files = std::collections::HashSet::new();
        for m in &r.models {
            if let Some((_, file, ..)) = m.files().find(|&(_, file, ..)| !files.insert(file)) {
                return Err(format!("models.json: {}: another model has a file named {file}", m.id));
            }
            if let Some(e) = m.engine.as_ref().filter(|e| e.kind() != m.kind) {
                return Err(format!("models.json: {}: engine {e:?} does not run {:?} models", m.id, m.kind));
            }
            if let Some(Engine::Chat(p)) = &m.engine {
                if !p.user.contains("{text}") {
                    return Err(format!("models.json: {}: the chat prompt's user message has no {{text}}", m.id));
                }
            }
        }
        for t in [Tier::Cpu, Tier::Low, Tier::Mid, Tier::High] {
            r.defaults(t).ok_or_else(|| format!("models.json has no default for tier {t:?}"))?;
        }
        Ok(r)
    }

    pub fn get(&self, id: &str) -> Option<&ModelDef> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn defaults(&self, tier: Tier) -> Option<Selection> {
        let pick = |k: Kind| {
            self.models
                .iter()
                .find(|m| m.kind == k && (k == Kind::Vad || m.default_for.contains(&tier)))
                .map(|m| m.id.clone())
        };
        Some(Selection { asr: pick(Kind::Asr)?, translator: pick(Kind::Translator)?, vad: pick(Kind::Vad)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_registry_covers_every_tier() {
        let r = Registry::parse(include_str!("../../../models.json")).unwrap();
        let mid = r.defaults(Tier::Mid).unwrap();
        assert!(r.get(&mid.asr).unwrap().file.contains("turbo"));
        assert!(r.get(&mid.translator).unwrap().file.contains("plamo"));
        let files: Vec<_> = r.models.iter().flat_map(|m| m.files()).collect();
        assert!(files.iter().all(|&(url, _, _, sha256)| sha256.len() == 64 && url.starts_with("https://")));
        // A moving ref like `main` lets upstream re-uploads break the pinned sha256.
        assert!(files.iter().all(|&(url, ..)| !url.contains("/resolve/main/")));
        for k in [Kind::Speaker, Kind::Segmentation] {
            assert_eq!(r.models.iter().filter(|m| m.kind == k).count(), 1, "one {k:?} model");
        }
    }

    /// One model of each kind a session needs, the ASR and translation entries extended by `asr_extra` /
    /// `mt_extra` (JSON members).
    fn registry(asr_extra: &str, mt_extra: &str) -> Result<Registry, String> {
        let model = |id: &str, kind: &str, extra: &str| {
            format!(r#"{{"id":"{id}","kind":"{kind}","label":"x","url":"https://x","file":"{id}.bin","size":1,"sha256":"x","default_for":["cpu","low","mid","high"]{extra}}}"#)
        };
        Registry::parse(&format!(r#"{{"models":[{},{},{}]}}"#, model("a", "asr", asr_extra), model("t", "translator", mt_extra), model("v", "vad", "")))
    }

    #[test]
    fn a_model_runs_on_its_kinds_engine_unless_models_json_names_one() {
        let r = registry("", "").unwrap();
        let engines: Vec<_> = ["a", "t", "v"].iter().map(|id| r.get(id).unwrap().engine()).collect();
        assert_eq!(engines, [Some(Engine::Whisper), Some(Engine::Pfml), None]);
        assert!(!serde_json::to_string(&r).unwrap().contains("engine"), "the settings window gets the registry as before");
        let named = registry(r#","engine":{"type":"whisper"}"#, "").unwrap();
        assert_eq!(named.get("a").unwrap().engine(), Some(Engine::Whisper));
        assert!(serde_json::to_string(&named).unwrap().contains(r#""engine":{"type":"whisper"}"#));
        let err = registry(r#","engine":{"type":"pfml"}"#, "").unwrap_err();
        assert!(err.contains("a: engine Pfml does not run Asr models"), "{err}");
        assert!(registry(r#","engine":{"type":"nope"}"#, "").is_err(), "an engine this build does not know");
    }

    #[test]
    fn a_chat_model_carries_its_prompt_languages_and_license() {
        let chat = |user: &str| {
            let m = format!(r#","engine":{{"type":"chat","system":"Translate to {{target}}.","user":"{user}"}},"langs":["en","ja"],"license":{{"name":"L","url":"https://l"}}"#);
            registry("", &m)
        };
        let r = chat("{text}").unwrap();
        let t = r.get("t").unwrap();
        assert_eq!(t.engine(), Some(Engine::Chat(Prompt { system: "Translate to {target}.".into(), user: "{text}".into() })));
        assert_eq!((t.langs.join(","), t.license.as_ref().map(|l| l.url.as_str())), ("en,ja".to_string(), Some("https://l")));
        let err = chat("Translate this.").unwrap_err();
        assert!(err.contains("t: the chat prompt's user message has no {text}"), "{err}");
    }

    #[test]
    fn a_sherpa_model_lists_its_files_and_no_two_models_share_one() {
        let sherpa = |file: &str| {
            let tokens = format!(r#"{{"role":"tokens","url":"https://x/tokens.txt","file":"{file}","size":2,"sha256":"y"}}"#);
            registry(&format!(r#","engine":{{"type":"sherpa","model_type":"transducer"}},"extra":[{tokens}]"#), "")
        };
        let r = sherpa("a-tokens.txt").unwrap();
        let a = r.get("a").unwrap();
        assert_eq!(a.engine(), Some(Engine::Sherpa { model_type: "transducer".into() }));
        assert_eq!(a.files().map(|(_, file, size, _)| (file, size)).collect::<Vec<_>>(), [("a.bin", 1), ("a-tokens.txt", 2)]);
        let err = sherpa("t.bin").unwrap_err();
        assert!(err.contains("t: another model has a file named t.bin"), "{err}");
    }
}
