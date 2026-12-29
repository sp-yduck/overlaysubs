//! OpenAI-compatible clients for cloud speech recognition and translation.
//! API keys are held in the OS credential store and never included in settings snapshots or logs.
use crate::engine::{app_code, whisper_code};
use overlaysubs_core::chat::language;
use overlaysubs_core::pfml::TranslateRequest;
use overlaysubs_core::session::{Asr, Transcript, Translator};
use reqwest::blocking::{multipart, Client, Response};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::time::Duration;
use url::Url;

const SERVICE: &str = "jp.sp-yduck.OverlaySubs";

#[derive(Debug, Clone, Copy)]
pub enum ApiKind {
    Asr,
    Translator,
}

impl ApiKind {
    fn account(self) -> &'static str {
        match self {
            Self::Asr => "cloud-api-asr",
            Self::Translator => "cloud-api-translator",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "asr" => Ok(Self::Asr),
            "translator" => Ok(Self::Translator),
            _ => Err("E_CLOUD_CONFIG|unknown API type".into()),
        }
    }
}

/// The key saved for the server of `base_url`; None when there is none or it was saved for another server, which
/// must never be sent this one.
pub fn key(kind: ApiKind, base_url: &str) -> Result<Option<String>, String> {
    let server = server(base_url)?;
    Ok(stored(kind)?.and_then(|saved| key_for(&saved, &server)))
}

/// Saves `value` as the key for the server of `base_url`, or removes the saved key. Returns whether one is saved.
pub fn set_key(kind: ApiKind, base_url: &str, value: Option<&str>) -> Result<bool, String> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => store(kind, Some(&format!("{} {value}", server(base_url)?))),
        None => store(kind, None),
    }
}

/// Scheme, host and port of an API base URL.
fn server(base_url: &str) -> Result<String, String> {
    Ok(endpoint(base_url, "")?.origin().ascii_serialization())
}

/// The key in `saved` ("<server> <key>") when it is for `server`.
fn key_for(saved: &str, server: &str) -> Option<String> {
    saved.split_once(' ').filter(|(s, _)| *s == server).map(|(_, key)| key.into())
}

/// Windows Credential Manager or macOS Keychain.
#[cfg(any(target_os = "windows", target_os = "macos"))]
fn stored(kind: ApiKind) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(SERVICE, kind.account())
        .map_err(|_| "E_CLOUD_SECRET_STORE|".to_string())?;
    match entry.get_password() {
        Ok(password) if !password.is_empty() => Ok(Some(password)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("E_CLOUD_SECRET_STORE|".into()),
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn store(kind: ApiKind, value: Option<&str>) -> Result<bool, String> {
    let entry = keyring::Entry::new(SERVICE, kind.account())
        .map_err(|_| "E_CLOUD_SECRET_STORE|".to_string())?;
    match value {
        Some(value) => {
            entry.set_password(value).map_err(|_| "E_CLOUD_SECRET_STORE|".to_string())?;
            match entry.get_password() {
                Ok(saved) if saved == value => Ok(true),
                _ => Err("E_CLOUD_SECRET_STORE|".into()),
            }
        }
        None => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(false),
            Err(_) => Err("E_CLOUD_SECRET_STORE|".into()),
        },
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn stored(_: ApiKind) -> Result<Option<String>, String> {
    Err("E_CLOUD_SECRET_STORE|".into())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn store(_: ApiKind, _: Option<&str>) -> Result<bool, String> {
    Err("E_CLOUD_SECRET_STORE|".into())
}

pub fn models(base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
    let client = client()?;
    let url = endpoint(base_url, "models")?;
    let response = client
        .get(url)
        .bearer_auth(api_key)
        .header(ACCEPT, "application/json")
        .send()
        .map_err(|_| "E_CLOUD_NETWORK|".to_string())?;
    let response = checked(response)?;
    let body: ModelsResponse = response
        .json()
        .map_err(|_| "E_CLOUD_RESPONSE|".to_string())?;
    let mut ids: Vec<_> = body
        .data
        .into_iter()
        .map(|m| m.id)
        .filter(|id| !id.trim().is_empty())
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

pub fn validate(base_url: &str, model: &str) -> Result<(), String> {
    validate_config(base_url, model)
}

pub struct OpenAiAsr {
    client: Client,
    url: Url,
    model: String,
    api_key: String,
}

impl OpenAiAsr {
    pub fn new(base_url: &str, model: &str, api_key: String) -> Result<Self, String> {
        validate_config(base_url, model)?;
        Ok(Self {
            client: client()?,
            url: endpoint(base_url, "audio/transcriptions")?,
            model: model.trim().into(),
            api_key,
        })
    }
}

impl Asr for OpenAiAsr {
    fn transcribe(
        &mut self,
        pcm: &[f32],
        lang: Option<&str>,
        prompt: &str,
    ) -> Result<Transcript, String> {
        // Whisper models name the language only in verbose_json, which OpenAI's later models reject.
        let whisper = self.model.to_lowercase().contains("whisper");
        let format = if whisper { "verbose_json" } else { "json" };
        let mut form = multipart::Form::new()
            .text("model", self.model.clone())
            .text("response_format", format)
            .part(
                "file",
                multipart::Part::bytes(wav_pcm16(pcm))
                    .file_name("audio.wav")
                    .mime_str("audio/wav")
                    .map_err(|_| "E_CLOUD_CONFIG|".to_string())?,
            );
        if let Some(lang) = lang {
            let field = if self.model.starts_with("gpt-transcribe") { "languages[]" } else { "language" };
            form = form.text(field, if whisper { whisper_code(lang) } else { lang }.to_string());
        }
        if !prompt.is_empty() {
            form = form.text("prompt", prompt.to_string());
        }
        let response = self
            .client
            .post(self.url.clone())
            .bearer_auth(&self.api_key)
            .multipart(form)
            .send()
            .map_err(|_| "E_CLOUD_NETWORK|".to_string())?;
        let body: TranscriptionResponse = checked(response)?
            .json()
            .map_err(|_| "E_CLOUD_RESPONSE|".to_string())?;
        Ok(Transcript {
            text: body.text.trim().to_string(),
            // "" is an unknown language to the session.
            lang: body.language_code().or(lang).unwrap_or_default().to_string(),
            word_ends: Vec::new(),
        })
    }
}

pub struct OpenAiTranslator {
    client: Client,
    url: Url,
    model: String,
    api_key: String,
}

impl OpenAiTranslator {
    pub fn new(base_url: &str, model: &str, api_key: String) -> Result<Self, String> {
        validate_config(base_url, model)?;
        Ok(Self {
            client: client()?,
            url: endpoint(base_url, "chat/completions")?,
            model: model.trim().into(),
            api_key,
        })
    }
}

impl Translator for OpenAiTranslator {
    fn translate(
        &mut self,
        req: &TranslateRequest,
        on_piece: &mut dyn FnMut(&str),
    ) -> Result<String, String> {
        let mut system = format!(
            "Translate from {} to {}. Return only the translation, with no explanation.",
            req.source_lang.map_or("the detected source language", language),
            language(req.target_lang)
        );
        if let Some(form) = req.form {
            system.push_str(match form {
                overlaysubs_core::pfml::Form::Plain => " Use plain Japanese style.",
                overlaysubs_core::pfml::Form::Polite => " Use polite Japanese style.",
            });
        }
        if let Some(context) = req.context.filter(|s| !s.trim().is_empty()) {
            system.push_str(" Topic context: ");
            system.push_str(context.trim());
        }
        if !req.glossary.is_empty() {
            system.push_str(" Follow this glossary when applicable: ");
            for (i, (source, target)) in req.glossary.iter().enumerate() {
                if i > 0 {
                    system.push_str(", ");
                }
                system.push_str(source);
                system.push_str(" = ");
                system.push_str(target);
            }
        }
        let mut messages = vec![serde_json::json!({"role":"system", "content":system})];
        for (source, translation) in req.history {
            messages.push(serde_json::json!({"role":"user", "content":source}));
            messages.push(serde_json::json!({"role":"assistant", "content":translation}));
        }
        messages.push(serde_json::json!({"role":"user", "content":req.text}));
        let mut body = serde_json::json!({"model": self.model, "messages": messages, "stream": true});
        // It reasons by default, which would hold every caption back; models that cannot turn that off reject "none".
        if self.model.starts_with("gpt-6-luna") {
            body["reasoning_effort"] = "none".into();
        }
        let response = self
            .client
            .post(self.url.clone())
            .bearer_auth(&self.api_key)
            .header(ACCEPT, "text/event-stream")
            .json(&body)
            .send()
            .map_err(|_| "E_CLOUD_NETWORK|".to_string())?;
        let response = checked(response)?;
        let is_sse = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.to_ascii_lowercase().starts_with("text/event-stream"));
        if !is_sse {
            let body: ChatResponse = response.json().map_err(|_| "E_CLOUD_RESPONSE|".to_string())?;
            let text = body.choices.first().and_then(|c| c.message.content.as_deref()).unwrap_or("").trim().to_string();
            if text.is_empty() { return Err("E_CLOUD_EMPTY|".into()); }
            on_piece(&text);
            return Ok(text);
        }
        read_stream(BufReader::new(response), on_piece)
    }
}

/// The text of a streamed chat completion (server-sent events), each piece passed on as it arrives.
fn read_stream(stream: impl BufRead, on_piece: &mut dyn FnMut(&str)) -> Result<String, String> {
    let mut out = String::new();
    for line in stream.lines() {
        let line = line.map_err(|_| "E_CLOUD_RESPONSE|".to_string())?;
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        if data == "[DONE]" {
            break;
        }
        if data.is_empty() {
            continue;
        }
        let event: ChatChunk =
            serde_json::from_str(data).map_err(|_| "E_CLOUD_RESPONSE|".to_string())?;
        if let Some(piece) = event
            .choices
            .first()
            .and_then(|c| c.delta.content.as_deref())
            .filter(|s| !s.is_empty())
        {
            out.push_str(piece);
            on_piece(piece);
        }
        if event
            .choices
            .first()
            .is_some_and(|c| c.finish_reason.as_deref() == Some("content_filter"))
        {
            return Err("E_CLOUD_FILTERED|".into());
        }
    }
    if out.trim().is_empty() {
        Err("E_CLOUD_EMPTY|".into())
    } else {
        Ok(out.trim().to_string())
    }
}

fn client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|_| "E_CLOUD_CONFIG|".into())
}

fn validate_config(base_url: &str, model: &str) -> Result<(), String> {
    if model.trim().is_empty() || base_url.trim().is_empty() {
        return Err("E_CLOUD_CONFIG|".into());
    }
    let url = Url::parse(base_url.trim()).map_err(|_| "E_CLOUD_URL|".to_string())?;
    if url.username() != ""
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("E_CLOUD_URL|".into());
    }
    if url.scheme() != "https"
        && !(url.scheme() == "http"
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
    {
        return Err("E_CLOUD_HTTPS|".into());
    }
    Ok(())
}

fn endpoint(base_url: &str, path: &str) -> Result<Url, String> {
    validate_config(base_url, "model")?;
    let mut url = Url::parse(base_url.trim()).map_err(|_| "E_CLOUD_URL|".to_string())?;
    let base_path = url.path().trim_end_matches('/');
    url.set_path(&format!("{base_path}/{path}"));
    Ok(url)
}

fn checked(response: Response) -> Result<Response, String> {
    if response.status().is_success() {
        Ok(response)
    } else {
        let status = response.status().as_u16();
        let detail = response
            .text()
            .ok()
            .and_then(|body| provider_error_detail(&body))
            .unwrap_or_default();
        if detail.is_empty() {
            Err(format!("E_CLOUD_HTTP|{status}"))
        } else {
            Err(format!("E_CLOUD_HTTP|{status} {detail}"))
        }
    }
}

fn provider_error_detail(body: &str) -> Option<String> {
    let value = serde_json::from_str::<serde_json::Value>(body).ok()?;
    let detail = ["/error/message", "/message", "/error", "/detail", "/msg"]
        .into_iter()
        .find_map(|path| value.pointer(path).and_then(serde_json::Value::as_str))?;
    let detail: String = detail
        .chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .take(240)
        .collect();
    (!detail.is_empty()).then_some(detail)
}

fn wav_pcm16(pcm: &[f32]) -> Vec<u8> {
    let data_len = pcm.len().saturating_mul(2).min(u32::MAX as usize) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32.saturating_add(data_len)).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&32_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for &sample in pcm.iter().take(data_len as usize / 2) {
        let value =
            (sample.clamp(-1.0, 1.0) * if sample < 0.0 { 32768.0 } else { 32767.0 }).round() as i16;
        wav.extend_from_slice(&value.to_le_bytes());
    }
    wav
}

#[derive(Deserialize)]
struct ModelsResponse {
    data: Vec<ModelItem>,
}
#[derive(Deserialize)]
struct ModelItem {
    id: String,
}
#[derive(Deserialize)]
struct TranscriptionResponse {
    text: String,
    /// Whisper models: a name from OpenAI ("english"), a code from some other servers.
    language: Option<String>,
    /// gpt-transcribe: empty when it could not tell.
    languages: Option<Vec<HeardLanguage>>,
}
#[derive(Deserialize)]
struct HeardLanguage {
    code: String,
}

impl TranscriptionResponse {
    /// The code of the language heard, looked up by code or name in whisper.cpp's list.
    fn language_code(&self) -> Option<&'static str> {
        let heard = self.languages.iter().flatten().next().map(|l| &l.code).or(self.language.as_ref())?.to_lowercase();
        // whisper-rs panics on NUL, and this comes from a server.
        if heard.contains('\0') {
            return None;
        }
        whisper_rs::get_lang_id(whisper_code(&heard)).and_then(app_code)
    }
}
#[derive(Deserialize)]
struct ChatChunk {
    choices: Vec<ChatChoice>,
}
#[derive(Deserialize)]
struct ChatResponse { choices: Vec<ChatResponseChoice> }
#[derive(Deserialize)]
struct ChatResponseChoice { message: ChatDelta }
#[derive(Deserialize)]
struct ChatChoice {
    delta: ChatDelta,
    finish_reason: Option<String>,
}
#[derive(Deserialize, Default)]
struct ChatDelta {
    content: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_mono_16khz_pcm16_wav() {
        let wav = wav_pcm16(&[-1.0, 0.0, 1.0]);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(
            i16::from_le_bytes(wav[44..46].try_into().unwrap()),
            i16::MIN
        );
        assert_eq!(
            i16::from_le_bytes(wav[48..50].try_into().unwrap()),
            i16::MAX
        );
    }

    #[test]
    fn requires_tls_except_for_loopback_services() {
        assert!(validate_config("https://example.test/v1", "asr-model").is_ok());
        assert!(validate_config("http://127.0.0.1:8080/v1", "asr-model").is_ok());
        assert!(validate_config("http://[::1]:8080/v1", "asr-model").is_ok());
        assert!(validate_config("http://example.test/v1", "asr-model").is_err());
        assert!(validate_config("https://user:pass@example.test/v1", "asr-model").is_err());
    }

    #[test]
    fn appends_openai_paths_to_base_path() {
        assert_eq!(
            endpoint("https://example.test/v1/", "chat/completions")
                .unwrap()
                .as_str(),
            "https://example.test/v1/chat/completions"
        );
    }

    #[test]
    fn extracts_provider_error_without_returning_the_full_body() {
        assert_eq!(
            provider_error_detail(r#"{"code":30001,"message":"insufficient balance"}"#),
            Some("insufficient balance".into())
        );
        assert_eq!(provider_error_detail(r#"{"message":"line 1\nline 2"}"#), Some("line 1line 2".into()));
        assert_eq!(provider_error_detail("not json"), None);
        assert_eq!(provider_error_detail(r#"{"error":{"message":"bad key","type":"x"}}"#), Some("bad key".into()), "OpenAI's own form");
    }

    #[test]
    fn a_saved_key_is_only_for_the_server_it_was_saved_for() {
        let saved = format!("{} sk-1", server("https://api.example.test/v1").unwrap());
        let key = |url: &str| key_for(&saved, &server(url).unwrap());
        assert_eq!(key("https://API.example.test:443/other").as_deref(), Some("sk-1"));
        for other in ["https://example.test/v1", "https://api.example.test:8443/v1", "https://api.example.test.other.test/v1"] {
            assert_eq!(key(other), None, "{other}");
        }
        assert_eq!(key_for("sk-1", &server("https://api.example.test/v1").unwrap()), None, "no server saved with it");
        assert!(server("http://api.example.test/v1").is_err(), "nor sent without TLS");
    }

    #[test]
    fn names_the_language_heard_by_its_code() {
        let code = |json: &str| serde_json::from_str::<TranscriptionResponse>(json).unwrap().language_code();
        assert_eq!(code(r#"{"text":"Hi","languages":[{"code":"fr"}]}"#), Some("fr"), "gpt-transcribe");
        assert_eq!(code(r#"{"text":"Hi","language":"english"}"#), Some("en"), "whisper-1");
        assert_eq!(code(r#"{"text":"Hi","language":"Japanese"}"#), Some("ja"));
        assert_eq!(code(r#"{"text":"Hi","language":"ja"}"#), Some("ja"), "servers that give the code");
        for javanese in ["javanese", "jw", "jv"] {
            assert_eq!(code(&format!(r#"{{"text":"Hi","language":"{javanese}"}}"#)), Some("jv"), "{javanese}: Whisper has it as jw");
        }
        for unknown in [r#"{"text":"Hi"}"#, r#"{"text":"Hi","languages":[]}"#, r#"{"text":"Hi","language":"\u0000"}"#] {
            assert_eq!(code(unknown), None, "{unknown}");
        }
    }

    /// A server on this PC that answers one request with `reply` and hands that request over.
    fn serve(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let request = std::thread::spawn(move || {
            let mut stream = BufReader::new(listener.accept().unwrap().0);
            let (mut head, mut len) = (String::new(), 0);
            while !head.ends_with("\r\n\r\n") {
                let from = head.len();
                assert!(stream.read_line(&mut head).unwrap() > 0, "the request ended early: {head}");
                if let Some(n) = head[from..].to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            stream.read_exact(&mut body).unwrap();
            stream.get_mut().write_all(reply.as_bytes()).unwrap();
            head + &String::from_utf8_lossy(&body)
        });
        (url, request)
    }

    #[test]
    fn asks_each_speech_model_for_what_it_can_answer() {
        let field = |name: &str, value: &str| format!("name=\"{name}\"\r\n\r\n{value}\r\n");
        for (model, format, language, code) in [("gpt-transcribe", "json", "languages[]", "jv"), ("whisper-1", "verbose_json", "language", "jw"), ("other", "json", "language", "jv")] {
            let (url, request) = serve("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n{\"text\":\" Halo. \"}");
            let heard = OpenAiAsr::new(&url, model, "sk-1".into()).unwrap().transcribe(&[0.0; 16], Some("jv"), "Taro.").unwrap();
            assert_eq!((heard.text.as_str(), heard.lang.as_str()), ("Halo.", "jv"), "{model}: the chosen language when it names none");
            let request = request.join().unwrap();
            assert!(request.starts_with("POST /v1/audio/transcriptions ") && request.contains("authorization: Bearer sk-1\r\n"), "{request}");
            for part in [field("model", model), field("response_format", format), field(language, code), field("prompt", "Taro.")] {
                assert!(request.contains(&part), "{model} without {part:?}: {request}");
            }
            assert_eq!(request.matches("name=\"language").count(), 1, "{model}: one language field");
        }
    }

    #[test]
    fn translates_over_http() {
        let req = TranslateRequest { text: "Hello", source_lang: Some("en"), target_lang: "ja", form: None, context: None, history: &[], glossary: &[] };
        let translate = |model: &str, reply| {
            let (url, request) = serve(reply);
            let translation = OpenAiTranslator::new(&url, model, "sk-1".into()).unwrap().translate(&req, &mut |_| {});
            let request = request.join().unwrap();
            assert!(request.starts_with("POST /v1/chat/completions "), "{request}");
            let body: serde_json::Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert!(body["messages"][0]["content"].as_str().unwrap().starts_with("Translate from English to Japanese."), "{body}");
            (translation, body)
        };
        let streamed = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream; charset=utf-8\r\nconnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"こんにちは\"}}]}\n\ndata: [DONE]\n\n";
        let (translation, body) = translate("gpt-6-luna", streamed);
        assert_eq!((translation.as_deref(), &body["reasoning_effort"]), (Ok("こんにちは"), &"none".into()));
        let whole = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"こんにちは\"}}]}";
        let (translation, body) = translate("other", whole);
        assert_eq!((translation.as_deref(), body.get("reasoning_effort")), (Ok("こんにちは"), None), "a server that does not stream");
        let refused = "HTTP/1.1 401 Unauthorized\r\nconnection: close\r\n\r\n{\"error\":{\"message\":\"bad key\"}}";
        assert_eq!(translate("other", refused).0, Err("E_CLOUD_HTTP|401 bad key".into()));
    }

    #[test]
    fn reads_a_streamed_translation_piece_by_piece() {
        let read = |stream: &str| {
            let mut pieces = vec![];
            (read_stream(stream.as_bytes(), &mut |p| pieces.push(p.to_string())), pieces)
        };
        let (text, pieces) = read(concat!(
            ": keep-alive\n\n",
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"こん\"},\"finish_reason\":null}]}\r\n\r\n",
            "data:{\"choices\":[{\"delta\":{\"content\":\"にちは \"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{}}\n\n",
            "data: [DONE]\n\ndata: not json\n",
        ));
        assert_eq!((text.as_deref(), pieces), (Ok("こんにちは"), vec!["こん".to_string(), "にちは ".into()]));
        assert_eq!(read("data: [DONE]\n").0, Err("E_CLOUD_EMPTY|".into()));
        assert_eq!(read("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"content_filter\"}]}\n").0, Err("E_CLOUD_FILTERED|".into()));
        assert_eq!(read("data: {\"cho\n").0, Err("E_CLOUD_RESPONSE|".into()), "cut off");
    }
}
