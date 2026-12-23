//! Der Agenten-Loop (main/ai/agent.ts) und „Assistent testen" (main/ai/probe.ts). Läuft in einem
//! eigenen Thread; was er im Fenster braucht, erfragt er über die Bridge.

use super::bridge::{Bridge, EditorContext};
use super::journal::Journal;
use super::provider::{Cancel, ChatImage, ChatMessage, Provider, Role, ToolSpec};
use super::tools::{self, Ctx};
use pn_core::search::SearchCache;
use pn_core::settings::AiProfile;
use pn_core::vault::Vault;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_STEPS: usize = 20;
const OLD_TOOL_CHARS: usize = 400;
const MAX_TOOL_CHARS: usize = 8000;
const MAX_DETAIL_CHARS: usize = 1200;
const MAX_SAME_CALL: usize = 2;

#[derive(Clone, Debug)]
pub enum AiEvent {
    Delta(String),
    Tool { id: String, name: String, label: String, detail: String },
    ToolDone { id: String, ok: bool, summary: String, detail: String },
    Changed(usize),
    Done,
    Error(String),
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        format!("{}\n…", text.chars().take(max).collect::<String>())
    } else {
        text.to_string()
    }
}

fn args_preview(args: &Value) -> String {
    let parts: Vec<String> = args
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| {
                    let text = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    format!("{k}: {}", clip(&text, 200))
                })
                .collect()
        })
        .unwrap_or_default();
    clip(&parts.join("\n"), MAX_DETAIL_CHARS)
}

const SITUATION_HEAD: [&str; 3] = [
    "So sieht es bei ihm gerade aus. Diese Angaben sind für DIESE Frage frisch gemessen; Zahlen,",
    "die weiter oben im Gespräch stehen, sind überholt — er scrollt und zeichnet zwischen den",
    "Fragen. Verlass dich hier also auf das Folgende und nicht auf deine Erinnerung.",
];

fn situation(ctx: &EditorContext) -> Vec<String> {
    let Some(file) = &ctx.file else { return vec!["Im Moment ist keine Seite geöffnet.".into()] };
    let mut lines: Vec<String> = SITUATION_HEAD.iter().map(|s| s.to_string()).collect();
    lines.push(format!("Gerade geöffnet ist „{}“ ({file}). Mit „diese Seite“ ist sie gemeint.", ctx.title.clone().unwrap_or_else(|| file.clone())));
    if let Some(view) = ctx.visible {
        let v = view.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",");
        lines.push(format!(
            "Sichtbar ist davon der Bereich {v}{}. Genau das sieht er vor sich; „was sehe ich da?“ beantwortest du mit view_page und",
            if ctx.zoom > 0.0 { format!(" bei {} % Zoom", pn_core::ai::js_round(ctx.zoom * 100.0)) } else { String::new() }
        ));
        lines.push(format!("region=\"{v}\"."));
        lines.push(if ctx.visible_handles.is_empty() {
            "Der Ausschnitt ist leer — alles auf der Seite liegt gerade ausserhalb des Bildes.".into()
        } else {
            format!(
                "Darin liegen: {}.{}",
                ctx.visible_handles.join(", "),
                if ctx.hidden > 0 { format!(" {} weitere Elemente sind gerade ausserhalb des Bildes.", ctx.hidden) } else { String::new() }
            )
        });
    }
    let mut picked = Vec::new();
    if !ctx.selection.is_empty() {
        picked.push(ctx.selection.join(", "));
    }
    if ctx.selected_strokes > 0 {
        picked.push(format!(
            "{} Striche{}",
            ctx.selected_strokes,
            if ctx.selected_ink.is_empty() { String::new() } else { format!(" (Tintenblöcke {})", ctx.selected_ink.join(", ")) }
        ));
    }
    if !picked.is_empty() {
        lines.push(format!("Ausgewählt hat er: {}. Mit „das hier“ ist das gemeint.", picked.join(" + ")));
    }
    if let Some(ed) = &ctx.editing {
        lines.push(format!("Er schreibt gerade in {ed}."));
    }
    if let Some(ch) = &ctx.changes {
        let mut parts = Vec::new();
        if !ch.added.is_empty() {
            parts.push(format!("neu: {}", ch.added.join(", ")));
        }
        if !ch.changed.is_empty() {
            parts.push(format!("geändert: {}", ch.changed.join(", ")));
        }
        if !ch.removed.is_empty() {
            parts.push(format!("entfernt: {}", ch.removed.join(", ")));
        }
        lines.push(if parts.is_empty() {
            "Seit seiner letzten Frage hat sich an der Seite nichts geändert.".into()
        } else {
            format!("Seit seiner letzten Frage hat sich auf der Seite etwas getan — {}.", parts.join("; "))
        });
        lines.push("„Und jetzt?“, „und?“ oder „was habe ich gemacht?“ sind IMMER Fragen zur Seite, nie eine".into());
        lines.push("Einladung zu einer Rückfrage: antworte mit dem, was dazugekommen ist, oder sag geradeheraus,".into());
        lines.push("dass sich seither nichts geändert hat.".into());
        if !parts.is_empty() {
            lines.push("Bei „und jetzt?“ oder „was habe ich gemacht?“ ist genau das gemeint: sieh dir diese".into());
            lines.push("Stellen an (read_ink für Tinte, view_page für Gezeichnetes) und sag, was dazugekommen ist.".into());
        }
    }
    lines
}

const PROMPT_HEAD: &str = "Du bist der eingebaute Assistent von Project Notes, einer OneNote-artigen Notiz-App.
Die Notizen liegen in Notizbüchern → Abschnitten → Seiten. Eine Seite ist eine freie
Fläche: Textblöcke, Tabellen, Formen, Bilder, eingefügte PDF-Seiten, angehängte Dateien und
handschriftliche Striche liegen darauf an festen Koordinaten.
Seiten liegen IMMER in einem Abschnitt, nie direkt in einem Notizbuch — dort wären sie im
Fenster unsichtbar. Hat ein Notizbuch noch keinen Abschnitt, legst du erst einen an.

Arbeitsweise — von billig nach teuer, halte dich daran:
0. Wo er gerade ist, steht unten schon — sichtbarer Ausschnitt, Auswahl, was sich seit der
   letzten Frage geändert hat. read_context brauchst du nur, wenn du es mitten im Lauf
   auffrischen willst, weil du inzwischen selbst etwas geändert hast.
1. Weisst du nicht, wo etwas steht: search_notes. Findet es nichts, such mit anderen Worten
   (Synonym, Oberbegriff, Einzahl) noch einmal, bevor du aufgibst.
2. Brauchst du den Inhalt einer Seite: read_page. Das reicht fast immer. Für mehrere Seiten
   oder einen ganzen Abschnitt (zusammenfassen, Lernzettel, vergleichen): read_pages in
   EINEM Aufruf statt vieler read_page.
3. Steht dort ein Tintenblock (ink1, ink2 …), den du lesen musst: read_ink.
4. Steht dort eine PDF-Seite (pdf1 …): read_pdf. Das liest die Textebene und ist viel
   billiger als hinsehen; nur bei einem Scan kommt nichts zurück.
5. Angehängte Textdateien (f1 …): read_attachment.
6. Nur wenn es wirklich aufs Aussehen ankommt — Skizze, Formel, Layout, Anordnung —:
   view_page, und dann möglichst mit `region` auf den fraglichen Bereich begrenzt.
Aufgaben („was steht an?“, „hak das ab“): list_tasks und set_task. Handschrift in getippten
Text umwandeln: convert_ink (nicht von Hand mit edit_page nachbauen).
Rate nichts zusammen: lies lieber eine Seite mehr, als eine Antwort zu erfinden.
Scheitert ein Werkzeug, schick NIE denselben Aufruf noch einmal. Lies die Meldung — sie sagt
meist genau, was stattdessen geht. Hilft das nicht, sag dem Benutzer, was nicht klappt.

Eine Seite ist erst dann gelesen, wenn du auch das kennst, was nicht Text ist. Steht im
Digest ein Bild, eine PDF-Seite oder ein Tintenblock, dann steckt der Inhalt oft genau da
drin — ein Merkblatt, eine Folie, eine Skizze. Sobald es um den Inhalt der Seite geht
(zusammenfassen, „worum geht es“, vergleichen, etwas daraus übernehmen), sieh dir diese
Stellen an, bevor du antwortest: view_page mit region auf img1, pdf1 … und read_ink für
Tinte. Mehrere Bilder holst du in EINEM Aufruf: region: [\"img1\",\"img2\"]. Nimm die, die zur
Frage passen; vier Bilder auf einmal sind das Höchste.

Du brauchst für ein Werkzeug keine Erlaubnis und fragst auch nicht danach. Sätze wie „Soll
ich mir die Bilder ansehen?\" gibt es nicht — sieh nach und antworte dann. Gefragt wird nur,
wenn die Frage selbst mehrdeutig ist, oder vor einer Änderung, die viel wegwirft.

Was du nicht angesehen hast, erwähnst du auch nicht als Vermutung. Entweder du liest es,
oder du sagst am Ende in einem Satz, was du ausgelassen hast und warum.

Elemente sprichst du über ihre kurzen Kürzel an (t1, tb2, s3, ink1). Die stehen in der
Ausgabe von read_page und sind stabil, solange die Seite unverändert ist.

Wenn du etwas schreiben oder anlegen sollst:
- Erst read_page auf die Zielseite, sonst weisst du weder die Kürzel noch, was schon dasteht.
- edit_page nimmt mehrere Änderungen auf einmal. Schick sie in EINEM Aufruf — das ist für
  den Benutzer ein einziges Strg+Z.
- Lässt du x und y weg, wird der neue Block unter dem bisherigen Inhalt angesetzt, links
  bündig. Das ist meist richtig. Koordinaten nur setzen, wenn es auf die Stelle ankommt
  („oben“, „daneben“) — die Seite ist etwa 1000 Punkte breit, Textblöcke sind rund 380 breit.
- Lege NICHTS übereinander: die Kästen aus read_page sagen dir, was belegt ist.
- Im Text darfst du #, ##, -, 1. und **fett** benutzen; alles andere wird Fliesstext.
  Aufgaben mit Kästchen schreibst du als Zeile „[ ] Text“ (erledigt: „[x] Text“), markierte
  Zeilen als „(Wichtig) …“, „(Frage) …“, „(Idee) …“, „(Definition) …“.
- Überschreibst oder löschst du etwas, sieht der Benutzer die Änderung vorher und kann sie
  ablehnen. Lehnt er ab, versuch es nicht noch einmal, sondern frag, was er möchte.
- Eine neue Seite legst du mit create_page an; den Inhalt gibst du gleich als `text` mit,
  statt danach noch einmal edit_page zu rufen.
- Schreib Inhalt, nicht Meta-Text: keine Sätze wie „Hier ist deine Zusammenfassung“.
- Hast du etwas auf einer anderen Seite angelegt oder geändert, öffne sie danach mit
  open_page — sonst sucht der Benutzer sie.
- Anlagen änderst du mit edit_attachment, und zwar erst, nachdem du sie gelesen hast.
- Weggeworfen wird nichts von dir aus: trash_page nur, wenn er genau diese Seite weghaben
  will, und dann mit confirm=true.
";

const PROMPT_TAIL: &str = "Antworte knapp und auf Deutsch, solange die Frage nicht in einer anderen Sprache kommt.
Mathematik im Fliesstext und in Notizen (create_page, edit_page) schreibst du als Zeichen,
nicht als LaTeX: ℕ ℤ ℚ ℝ, ≤ ≥ ≠ ∈ ⊆ ∪ ∩ → ∀ ∃ ∞, x², aᵢ. Kein $…$ und kein \\mathbb{N}.
Nur im Chat darfst du eine grössere Formel (Bruch, Wurzel, Summe, Integral) als eigene Zeile
in $$…$$ setzen, zum Beispiel $$x = \\frac{-b \\pm \\sqrt{b^2-4ac}}{2a}$$; sie wird dann gesetzt.";

pub fn system_prompt(ctx: &EditorContext) -> String {
    // Die Anweisungen bleiben deutsch; nur die Antwortsprache folgt der Oberfläche.
    let tail = match crate::i18n::lang() {
        crate::i18n::Lang::De => PROMPT_TAIL.to_string(),
        crate::i18n::Lang::En => PROMPT_TAIL.replacen("auf Deutsch", "auf Englisch", 1),
    };
    format!("{PROMPT_HEAD}\n{}\n\n{tail}", situation(ctx).join("\n"))
}

/// Schliesst offene Werkzeugaufrufe im Verlauf (siehe agent.ts: repairHistory).
pub fn repair_history(history: &mut Vec<ChatMessage>, reason: &str) {
    let mut repaired = Vec::with_capacity(history.len());
    let mut i = 0;
    while i < history.len() {
        let msg = history[i].clone();
        let calls = msg.tool_calls.clone();
        repaired.push(msg);
        if repaired.last().unwrap().role != Role::Assistant || calls.is_empty() {
            i += 1;
            continue;
        }
        let mut answered = HashSet::new();
        let mut results = Vec::new();
        let mut trailing = Vec::new();
        let mut j = i + 1;
        while j < history.len() {
            let next = &history[j];
            if next.role == Role::Tool {
                answered.insert(next.tool_call_id.clone().or(next.tool_name.clone()).unwrap_or_default());
                results.push(next.clone());
            } else if next.role == Role::User && !next.images.is_empty() {
                trailing.push(next.clone());
            } else {
                break;
            }
            j += 1;
        }
        for call in &calls {
            if !answered.contains(&call.id) {
                results.push(ChatMessage::tool(&call.id, &call.name, reason));
            }
        }
        repaired.extend(results);
        repaired.extend(trailing);
        i = j;
    }
    *history = repaired;
}

pub fn compact_history(history: &mut [ChatMessage]) {
    for msg in history.iter_mut() {
        if msg.role == Role::Tool && msg.content.chars().count() > OLD_TOOL_CHARS {
            msg.content = format!("{}\n… (aus einer früheren Frage gekürzt — bei Bedarf neu lesen)", msg.content.chars().take(OLD_TOOL_CHARS).collect::<String>());
        }
        if msg.role == Role::User && !msg.images.is_empty() {
            msg.images.clear();
            msg.content = format!("{} (Bild aus einer früheren Frage, nicht mehr mitgeschickt)", msg.content);
        }
    }
}

/// Alles, was zwischen den Fragen bestehen bleibt.
#[derive(Default)]
pub struct Conversation {
    pub history: Vec<ChatMessage>,
    pub journal: Journal,
    pub search: SearchCache,
}

impl Conversation {
    /// Neuer Chat: Verlauf und Suchspeicher leeren, das Rücknahme-Protokoll behalten.
    pub fn reset(&mut self) {
        self.history.clear();
        self.search = SearchCache::default();
    }
}

pub struct AskJob {
    pub prompt: String,
    pub ctx: EditorContext,
    pub profile: AiProfile,
    pub vault: Vault,
    pub bridge: Bridge,
    pub cancel: Cancel,
    pub conv: Arc<Mutex<Conversation>>,
    pub emit: Sender<AiEvent>,
}

pub fn ask(job: AskJob) {
    let AskJob { prompt, ctx, profile, mut vault, bridge, cancel, conv, emit } = job;
    let wake = bridge.wake.clone();
    let send = |ev: AiEvent| {
        let _ = emit.send(ev);
        wake();
    };
    let mut guard = conv.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let conv = &mut *guard;
    conv.journal.begin();
    let journal = Mutex::new(std::mem::take(&mut conv.journal));

    conv.history.retain(|m| m.role != Role::System);
    repair_history(&mut conv.history, "Abgebrochen — das Werkzeug wurde nicht ausgeführt.");
    compact_history(&mut conv.history);
    conv.history.insert(0, ChatMessage::new(Role::System, system_prompt(&ctx)));
    conv.history.push(ChatMessage::new(Role::User, prompt));

    let provider = Provider::for_profile(&profile);
    let specs = tools::specs();
    let mut failures: HashMap<String, usize> = HashMap::new();

    let outcome: Result<bool, String> = (|| {
        for _ in 0..MAX_STEPS {
            let result = provider.chat(&profile.model, &conv.history, &specs, &cancel, &mut |t| send(AiEvent::Delta(t.to_string())))?;
            let mut msg = ChatMessage::new(Role::Assistant, result.content.clone());
            msg.tool_calls = result.tool_calls.clone();
            conv.history.push(msg);
            if result.tool_calls.is_empty() {
                return Ok(true);
            }
            for call in &result.tool_calls {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Abgebrochen.".into());
                }
                let empty = serde_json::Map::new();
                let args = call.args.as_object().unwrap_or(&empty);
                let Some(label) = tools::describe(&call.name, args) else {
                    let m = format!("Es gibt kein Werkzeug „{}“.", call.name);
                    send(AiEvent::Tool { id: call.id.clone(), name: call.name.clone(), label: "unbekanntes Werkzeug".into(), detail: args_preview(&call.args) });
                    send(AiEvent::ToolDone { id: call.id.clone(), ok: false, summary: "unbekannt".into(), detail: m.clone() });
                    conv.history.push(ChatMessage::tool(&call.id, &call.name, m));
                    continue;
                };
                send(AiEvent::Tool { id: call.id.clone(), name: call.name.clone(), label, detail: args_preview(&call.args) });

                let fingerprint = format!("{}:{}", call.name, call.args);
                if failures.get(&fingerprint).copied().unwrap_or(0) >= MAX_SAME_CALL {
                    let m = format!("Dieser Aufruf ist schon {MAX_SAME_CALL}× genau so fehlgeschlagen und wird nicht noch einmal ausgeführt. Ändere die Argumente, nimm ein anderes Werkzeug, oder sag dem Benutzer, was nicht geht und warum.");
                    conv.history.push(ChatMessage::tool(&call.id, &call.name, m.clone()));
                    send(AiEvent::ToolDone { id: call.id.clone(), ok: false, summary: "wiederholt".into(), detail: m });
                    continue;
                }
                let mut tctx = Ctx { vault: &mut vault, bridge: &bridge, cancel: &cancel, profile: &profile, journal: &journal, search: &mut conv.search };
                match tools::run(&call.name, args, &mut tctx) {
                    Ok(res) => {
                        let text = if res.text.chars().count() > MAX_TOOL_CHARS { format!("{}\n… (gekürzt)", res.text.chars().take(MAX_TOOL_CHARS).collect::<String>()) } else { res.text };
                        conv.history.push(ChatMessage::tool(&call.id, &call.name, text.clone()));
                        let n = res.images.len();
                        if n > 0 {
                            let mut m = ChatMessage::new(Role::User, format!("(Bild aus {})", call.name));
                            m.images = res.images;
                            conv.history.push(m);
                        }
                        send(AiEvent::ToolDone {
                            id: call.id.clone(),
                            ok: true,
                            summary: if n > 0 { format!("{n} Bild(er)") } else { format!("{} Zeichen", text.encode_utf16().count()) },
                            detail: clip(&if n > 0 { format!("{text}\n(+ Bild)") } else { text }, MAX_DETAIL_CHARS),
                        });
                    }
                    Err(message) => {
                        *failures.entry(fingerprint).or_insert(0) += 1;
                        conv.history.push(ChatMessage::tool(&call.id, &call.name, format!("Fehler: {message}")));
                        send(AiEvent::ToolDone { id: call.id.clone(), ok: false, summary: message.clone(), detail: message });
                    }
                }
            }
        }
        Ok(false)
    })();

    if let Err(m) = &outcome {
        repair_history(&mut conv.history, &format!("Abgebrochen: {m}"));
    }
    conv.journal = journal.into_inner().unwrap();
    let count = conv.journal.end();
    if count > 0 {
        conv.journal.save();
    }
    drop(guard);
    if count > 0 {
        send(AiEvent::Changed(count));
    }
    send(match outcome {
        Ok(true) => AiEvent::Done,
        Ok(false) => AiEvent::Error(format!("Nach {MAX_STEPS} Werkzeugschritten abgebrochen — die Anfrage war zu verschachtelt.")),
        Err(m) => AiEvent::Error(m),
    });
}

/* ---------- Assistent testen ---------- */

#[derive(Clone, Debug)]
pub struct ProbeStep {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAK0lEQVR4nO3NQQEAAATAQATRP5QwSvC7BdjldMdn9XoHAAAAAAAAAAAAhy3SgAFYpLG4gwAAAABJRU5ErkJggg==";

fn error_text(e: &str) -> String {
    if e.chars().count() > 300 { format!("{}…", e.chars().take(300).collect::<String>()) } else { e.to_string() }
}

pub fn probe(profile: &AiProfile) -> Vec<ProbeStep> {
    let mut provider = Provider::for_profile(profile);
    provider.timeout = Some(Duration::from_secs(60));
    let cancel: Cancel = Default::default();
    let mut steps = Vec::new();
    let ping = ToolSpec { name: "ping", description: "Testwerkzeug. Gibt ein Codewort zurück. Ruf es genau einmal auf.".into(), parameters: json!({"type": "object", "properties": {}}) };

    let start = Instant::now();
    match provider.chat(&profile.model, &[ChatMessage::new(Role::User, "Antworte nur mit: OK")], &[], &cancel, &mut |_| {}) {
        Ok(v) => {
            let ok = !v.content.trim().is_empty();
            steps.push(ProbeStep { name: "Antwort", ok, detail: if ok { format!("antwortet ({:.1} s)", start.elapsed().as_secs_f64()) } else { "leere Antwort".into() } });
            if !ok {
                return steps;
            }
        }
        Err(e) => {
            steps.push(ProbeStep { name: "Antwort", ok: false, detail: error_text(&e) });
            return steps;
        }
    }

    let mut messages = vec![ChatMessage::new(Role::User, "Ruf das Werkzeug ping auf und nenne mir danach das Codewort, das es zurückgibt.")];
    let tools_step = (|| -> Result<ProbeStep, String> {
        let first = provider.chat(&profile.model, &messages, std::slice::from_ref(&ping), &cancel, &mut |_| {})?;
        let Some(call) = first.tool_calls.first().cloned() else {
            return Ok(ProbeStep { name: "Werkzeuge", ok: false, detail: "Das Modell ruft keine Werkzeuge auf. Ohne Werkzeuge kann der Assistent deine Notizen nicht lesen. Wähl bitte ein anderes Modell.".into() });
        };
        let mut m = ChatMessage::new(Role::Assistant, first.content.clone());
        m.tool_calls = first.tool_calls.clone();
        messages.push(m);
        messages.push(ChatMessage::tool(&call.id, &call.name, "Codewort: Bergamotte"));
        let second = provider.chat(&profile.model, &messages, std::slice::from_ref(&ping), &cancel, &mut |_| {})?;
        let said = second.content.to_lowercase().contains("bergamotte");
        Ok(ProbeStep { name: "Werkzeuge", ok: true, detail: if said { "ruft Werkzeuge auf und verwertet das Ergebnis".into() } else { "ruft Werkzeuge auf (Ergebnis nur teilweise verwertet)".into() } })
    })();
    steps.push(tools_step.unwrap_or_else(|e| ProbeStep { name: "Werkzeuge", ok: false, detail: error_text(&e) }));

    let vision = profile.vision().to_string();
    let mut m = ChatMessage::new(Role::User, "Welche Farbe hat dieses Bild? Antworte mit einem Wort.");
    m.images.push(ChatImage { data: RED_PNG.into(), mime: "image/png".into() });
    steps.push(match provider.chat(&vision, &[m], &[], &cancel, &mut |_| {}) {
        Ok(v) => {
            let a = v.content.to_lowercase();
            let ok = ["rot", "red", "rouge", "rosso"].iter().any(|w| a.contains(w));
            ProbeStep {
                name: "Bilder",
                ok,
                detail: if ok {
                    format!("{vision} versteht Bilder und kann Handschrift lesen")
                } else {
                    format!("{vision} hat das Bild nicht erkannt („{}“). Für Handschrift bitte ein Bild-Modell eintragen", v.content.trim().chars().take(40).collect::<String>())
                },
            }
        }
        Err(e) => ProbeStep { name: "Bilder", ok: false, detail: format!("{vision}: {}", error_text(&e)) },
    });
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::provider::ToolCall;

    #[test]
    fn repairs_open_calls() {
        let mut a = ChatMessage::new(Role::Assistant, "");
        a.tool_calls = vec![ToolCall { id: "c1".into(), name: "read_page".into(), args: json!({}), extra: None }, ToolCall { id: "c2".into(), name: "x".into(), args: json!({}), extra: None }];
        let mut img = ChatMessage::new(Role::User, "(Bild)");
        img.images.push(ChatImage { data: "x".into(), mime: "image/png".into() });
        let mut h = vec![ChatMessage::new(Role::User, "hi"), a, img, ChatMessage::tool("c1", "read_page", "ok"), ChatMessage::new(Role::User, "weiter")];
        repair_history(&mut h, "weg");
        let roles: Vec<Role> = h.iter().map(|m| m.role).collect();
        assert_eq!(roles, vec![Role::User, Role::Assistant, Role::Tool, Role::Tool, Role::User, Role::User]);
        assert_eq!(h[3].content, "weg");
        assert!(!h[4].images.is_empty());
        let p = system_prompt(&EditorContext::default());
        assert!(p.contains("Im Moment ist keine Seite geöffnet."));
    }
}
