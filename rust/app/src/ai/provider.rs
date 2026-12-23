//! Die zwei Anbieter-Formate (main/ai/providers): Ollamas natives /api/chat (NDJSON) und
//! /v1/chat/completions der OpenAI-kompatiblen Dienste (SSE). Bewusst kein SDK.

use pn_core::settings::AiProfile;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct ChatImage {
    /// Base64 ohne „data:“-Präfix.
    pub data: String,
    pub mime: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
    /// Anbieterspezifisches Beiwerk (Gemini: thought_signature).
    pub extra: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    pub images: Vec<ChatImage>,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
}

impl ChatMessage {
    pub fn new(role: Role, content: impl Into<String>) -> ChatMessage {
        ChatMessage { role, content: content.into(), images: vec![], tool_calls: vec![], tool_call_id: None, tool_name: None }
    }
    pub fn tool(id: &str, name: &str, content: impl Into<String>) -> ChatMessage {
        ChatMessage { role: Role::Tool, content: content.into(), images: vec![], tool_calls: vec![], tool_call_id: Some(id.into()), tool_name: Some(name.into()) }
    }
}

#[derive(Clone, Debug)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, Default)]
pub struct ChatResult {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
}

/// Abbruch: wird zwischen den Zeilen des Antwortstroms geprüft.
pub type Cancel = Arc<AtomicBool>;

fn agent(timeout: Option<Duration>) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(timeout)
        .build()
        .into()
}

fn describe_error(err: &ureq::Error, kind: &str, base: &str) -> String {
    let msg = err.to_string();
    let refused = matches!(err, ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused)
        || matches!(err, ureq::Error::ConnectionFailed | ureq::Error::HostNotFound)
        || msg.contains("Connection refused");
    if refused {
        return refused_hint(kind, base);
    }
    if matches!(err, ureq::Error::Timeout(_)) {
        return format!("{base} antwortet nicht rechtzeitig. Der Dienst ist möglicherweise überlastet oder die Verbindung ist langsam.");
    }
    msg
}

/// Läuft der Dienst auf diesem Rechner? Nur dann verlassen keine Notizen das Gerät.
pub fn is_local(base: &str) -> bool {
    let host = base.split("://").nth(1).unwrap_or(base).split('/').next().unwrap_or("");
    let host = host.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()).map_or(host, |(h, _)| h);
    ["localhost", "127.0.0.1", "[::1]", "0.0.0.0"].contains(&host)
}

/// Hinweis bei fehlender Verbindung, passend zum Anbieter: Nur ein lokales Ollama muss man
/// selbst starten; bei Cloud-Diensten liegt es meist an Netz oder Adresse.
fn refused_hint(kind: &str, base: &str) -> String {
    let local = is_local(base);
    if kind == "ollama" && local {
        format!("Keine Verbindung zu {base}. Prüfe, ob Ollama läuft (ollama serve) und die Adresse in den Einstellungen stimmt.")
    } else if local {
        format!("Keine Verbindung zu {base}. Prüfe, ob der lokale Modell-Server läuft und die Adresse in den Einstellungen stimmt.")
    } else {
        let host = base.split("://").nth(1).unwrap_or(base).split('/').next().unwrap_or(base);
        format!("Keine Verbindung zu {host}. Prüfe deine Internetverbindung und die Adresse in den Einstellungen.")
    }
}

pub struct Provider {
    pub kind: String,
    pub base: String,
    pub api_key: Option<String>,
    pub timeout: Option<Duration>,
}

impl Provider {
    pub fn for_profile(p: &AiProfile) -> Provider {
        Provider { kind: p.provider.clone(), base: p.base_url.trim_end_matches('/').to_string(), api_key: p.api_key.clone().filter(|k| !k.is_empty()), timeout: None }
    }

    fn openai(&self) -> bool {
        self.kind == "openai"
    }

    fn post(&self, path: &str, body: &Value) -> Result<ureq::http::Response<ureq::Body>, String> {
        let url = format!("{}{}", self.base, path);
        let mut req = agent(self.timeout).post(&url).header("Content-Type", "application/json");
        if let Some(k) = &self.api_key {
            req = req.header("Authorization", &format!("Bearer {k}"));
        }
        req.send(body.to_string().as_bytes()).map_err(|e| describe_error(&e, &self.kind, &self.base))
    }

    pub fn list_models(&self) -> Vec<String> {
        let url = if self.openai() { format!("{}/models", self.base) } else { format!("{}/api/tags", self.base) };
        let mut req = agent(Some(Duration::from_secs(15))).get(&url);
        if let Some(k) = &self.api_key {
            req = req.header("Authorization", &format!("Bearer {k}"));
        }
        let Ok(res) = req.call() else { return vec![] };
        if !res.status().is_success() {
            return vec![];
        }
        let Ok(text) = res.into_body().read_to_string() else { return vec![] };
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let (list, key) = if self.openai() { (v.get("data"), "id") } else { (v.get("models"), "name") };
        list.and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|m| m.get(key).and_then(|n| n.as_str()).map(String::from)).collect()).unwrap_or_default()
    }

    /// Installierte Ollama-Modelle mit ihrer Grösse in Bytes, kleinste zuerst.
    pub fn ollama_installed(&self) -> Result<Vec<(String, u64)>, String> {
        let res = agent(Some(Duration::from_secs(15))).get(&format!("{}/api/tags", self.base)).call().map_err(|e| describe_error(&e, &self.kind, &self.base))?;
        let text = res.into_body().read_to_string().map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let mut out: Vec<(String, u64)> = v["models"]
            .as_array()
            .map(|a| a.iter().filter_map(|m| Some((m["name"].as_str()?.to_string(), m["size"].as_u64().unwrap_or(u64::MAX)))).collect())
            .unwrap_or_default();
        out.sort_by_key(|m| m.1);
        Ok(out)
    }

    /// Kann das Ollama-Modell Bilder lesen? `None`, wenn Ollama es nicht sagt (ältere Versionen).
    pub fn ollama_vision(&self, model: &str) -> Option<bool> {
        let res = self.post("/api/show", &json!({"model": model})).ok()?;
        let v: Value = serde_json::from_str(&res.into_body().read_to_string().ok()?).ok()?;
        Some(v["capabilities"].as_array()?.iter().any(|c| c == "vision"))
    }

    pub fn chat(&self, model: &str, messages: &[ChatMessage], tools: &[ToolSpec], cancel: &Cancel, on_delta: &mut dyn FnMut(&str)) -> Result<ChatResult, String> {
        if self.openai() {
            self.chat_openai(model, messages, tools, cancel, on_delta)
        } else {
            self.chat_ollama(model, messages, tools, cancel, on_delta)
        }
    }

    fn tools_json(tools: &[ToolSpec]) -> Value {
        Value::Array(tools.iter().map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}})).collect())
    }

    fn chat_ollama(&self, model: &str, messages: &[ChatMessage], tools: &[ToolSpec], cancel: &Cancel, on_delta: &mut dyn FnMut(&str)) -> Result<ChatResult, String> {
        let msgs: Vec<Value> = messages
            .iter()
            .map(|m| {
                let mut o = json!({"role": m.role.as_str(), "content": m.content});
                if !m.images.is_empty() {
                    o["images"] = Value::Array(m.images.iter().map(|i| Value::String(i.data.clone())).collect());
                }
                if !m.tool_calls.is_empty() {
                    o["tool_calls"] = Value::Array(m.tool_calls.iter().map(|c| json!({"function": {"name": c.name, "arguments": c.args}})).collect());
                }
                if let Some(n) = &m.tool_name {
                    o["tool_name"] = Value::String(n.clone());
                }
                o
            })
            .collect();
        let mut body = json!({"model": model, "stream": true, "messages": msgs});
        if !tools.is_empty() {
            body["tools"] = Self::tools_json(tools);
        }
        let res = self.post("/api/chat", &body)?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            let detail = res.into_body().read_to_string().unwrap_or_default();
            return Err(if status == 404 {
                format!("Modell „{model}“ ist nicht installiert. Führe zuerst `ollama pull {model}` aus.")
            } else {
                format!("{} antwortete {status}: {}", if self.api_key.is_some() { "Ollama Cloud" } else { "Ollama" }, cut(&detail, 300))
            });
        }
        let mut out = ChatResult::default();
        let reader = BufReader::new(res.into_body().into_reader());
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        for line in reader.lines() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Abgebrochen.".into());
            }
            let line = line.map_err(|e| e.to_string())?;
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(line) else { continue };
            if let Some(e) = chunk.get("error").and_then(|e| e.as_str()) {
                return Err(e.to_string());
            }
            if let Some(d) = chunk.pointer("/message/content").and_then(|c| c.as_str()) {
                if !d.is_empty() {
                    out.content.push_str(d);
                    on_delta(d);
                }
            }
            if let Some(calls) = chunk.pointer("/message/tool_calls").and_then(|c| c.as_array()) {
                for c in calls {
                    let Some(name) = c.pointer("/function/name").and_then(|n| n.as_str()) else { continue };
                    let args = match c.pointer("/function/arguments") {
                        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(json!({})),
                        Some(v @ Value::Object(_)) => v.clone(),
                        _ => json!({}),
                    };
                    out.tool_calls.push(ToolCall { id: format!("{name}-{}-{stamp}", out.tool_calls.len()), name: name.into(), args, extra: None });
                }
            }
            if chunk.get("done").and_then(|d| d.as_bool()) == Some(true) {
                break;
            }
        }
        Ok(out)
    }

    fn chat_openai(&self, model: &str, messages: &[ChatMessage], tools: &[ToolSpec], cancel: &Cancel, on_delta: &mut dyn FnMut(&str)) -> Result<ChatResult, String> {
        let gemini = self.base.to_lowercase().contains("generativelanguage.googleapis.com");
        let msgs: Vec<Value> = messages
            .iter()
            .map(|m| {
                if m.role == Role::Tool {
                    return json!({"role": "tool", "tool_call_id": m.tool_call_id.clone().or(m.tool_name.clone()), "content": m.content});
                }
                if m.role == Role::Assistant && !m.tool_calls.is_empty() {
                    let calls: Vec<Value> = m
                        .tool_calls
                        .iter()
                        .map(|c| {
                            let mut o = json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args.to_string()}});
                            if let Some(x) = &c.extra {
                                o["extra_content"] = x.clone();
                            } else if gemini {
                                o["extra_content"] = json!({"google": {"thought_signature": "skip_thought_signature_validator"}});
                            }
                            o
                        })
                        .collect();
                    return json!({"role": "assistant", "content": if m.content.is_empty() { Value::Null } else { Value::String(m.content.clone()) }, "tool_calls": calls});
                }
                let content = if m.images.is_empty() {
                    Value::String(m.content.clone())
                } else {
                    let mut parts = vec![json!({"type": "text", "text": m.content})];
                    parts.extend(m.images.iter().map(|i| json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", i.mime, i.data)}})));
                    Value::Array(parts)
                };
                json!({"role": m.role.as_str(), "content": content})
            })
            .collect();
        let mut body = json!({"model": model, "stream": true, "messages": msgs});
        if !tools.is_empty() {
            body["tools"] = Self::tools_json(tools);
        }
        let res = self.post("/chat/completions", &body)?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            let detail = res.into_body().read_to_string().unwrap_or_default();
            return Err(match status {
                401 => "Der API-Schlüssel wurde abgelehnt. Bitte prüfe ihn in den Einstellungen.".into(),
                429 => "Das Kontingent ist aufgebraucht (Rate-Limit). Versuche es später erneut oder wechsle auf ein lokales Modell.".into(),
                _ => format!("Anbieter antwortete {status}: {}", cut(&detail, 300)),
            });
        }
        let mut out = ChatResult::default();
        // Index → (id, name, args, extra)
        let mut pending: std::collections::BTreeMap<i64, (String, String, String, Option<Value>)> = Default::default();
        let reader = BufReader::new(res.into_body().into_reader());
        for line in reader.lines() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Abgebrochen.".into());
            }
            let line = line.map_err(|e| e.to_string())?;
            let line = line.trim();
            let Some(payload) = line.strip_prefix("data:") else { continue };
            let payload = payload.trim();
            if payload == "[DONE]" {
                break;
            }
            let Ok(parsed) = serde_json::from_str::<Value>(payload) else { continue };
            if let Some(e) = parsed.get("error") {
                return Err(e.get("message").and_then(|m| m.as_str()).unwrap_or("Unbekannter Fehler.").to_string());
            }
            let Some(delta) = parsed.pointer("/choices/0/delta") else { continue };
            if let Some(c) = delta.get("content").and_then(|c| c.as_str()) {
                if !c.is_empty() {
                    out.content.push_str(c);
                    on_delta(c);
                }
            }
            if let Some(calls) = delta.get("tool_calls").and_then(|c| c.as_array()) {
                for call in calls {
                    let idx = call.get("index").and_then(|i| i.as_i64()).unwrap_or(0);
                    let slot = pending.entry(idx).or_default();
                    if let Some(id) = call.get("id").and_then(|i| i.as_str()) {
                        slot.0 = id.into();
                    }
                    if let Some(x) = call.get("extra_content") {
                        if !x.is_null() {
                            slot.3 = Some(x.clone());
                        }
                    }
                    if let Some(n) = call.pointer("/function/name").and_then(|n| n.as_str()) {
                        slot.1 = n.into();
                    }
                    if let Some(a) = call.pointer("/function/arguments").and_then(|a| a.as_str()) {
                        slot.2.push_str(a);
                    }
                }
            }
        }
        for (idx, (id, name, args, extra)) in pending {
            if name.is_empty() {
                continue;
            }
            let args = if args.is_empty() { json!({}) } else { serde_json::from_str(&args).unwrap_or(json!({})) };
            out.tool_calls.push(ToolCall { id: if id.is_empty() { format!("call-{idx}") } else { id }, name, args, extra });
        }
        Ok(out)
    }
}

pub fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

#[cfg(test)]
mod hint_tests {
    use super::refused_hint;
    #[test]
    fn hint_matches_provider() {
        assert!(refused_hint("ollama", "http://localhost:11434").contains("ollama serve"));
        assert!(!refused_hint("openai", "https://api.groq.com/openai/v1").contains("Ollama"));
        assert!(refused_hint("openai", "https://api.groq.com/openai/v1").contains("api.groq.com"));
        assert!(refused_hint("openai", "http://127.0.0.1:1234/v1").contains("lokale"));
    }
}
