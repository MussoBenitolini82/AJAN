use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ortak::{Action, Button};

const MAX_UTTERANCE_CHARS: usize = 300;
const MAX_TYPE_UTTERANCE_CHARS: usize = 2000;
const REPEAT_WINDOW_MS: u64 = 15_000;
const DEFAULT_SCROLL_NORMAL: i32 = 5;
const DEFAULT_SCROLL_SMALL: i32 = 2;
const DEFAULT_SCROLL_BIG: i32 = 15;
const MAX_SCROLL_COUNT: i32 = 50;
/// Motor ve girdi katmani tek eylemde bundan fazlasini reddeder.
const MAX_SCROLL_STEP: i32 = 100;
const MAX_WORKFLOW_NAME_CHARS: usize = 60;
const MAX_WORKFLOW_ACTIONS: usize = 50;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    Actions(Vec<Action>),
    ShowNumbers,
    HideNumbers,
    ClickNamed(String),
    Stop,
    SaveWorkflow(String),
    RunWorkflow(String),
    ListWorkflows,
    NotInstant,
}

#[derive(Debug, Clone)]
struct LastRepeatable {
    actions: Vec<Action>,
    time_ms: u64,
    is_scroll: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Parser {
    last: Option<LastRepeatable>,
}

impl Parser {
    pub fn new() -> Self {
        Self { last: None }
    }

    pub fn parse(&mut self, text: &str, now_ms: u64) -> Parsed {
        let parsed = self.parse_inner(text, now_ms);
        if parsed == Parsed::NotInstant && !text.trim().is_empty() {
            // Cumle modele gitti: sonraki "tekrar" ondan onceki komutu yinelememeli.
            self.last = None;
        }
        parsed
    }

    fn parse_inner(&mut self, text: &str, now_ms: u64) -> Parsed {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Parsed::NotInstant;
        }

        let char_len = trimmed.chars().count();
        if char_len > MAX_TYPE_UTTERANCE_CHARS {
            return Parsed::NotInstant;
        }

        // Explicit type commands are allowed up to 2000 chars and preserve payload verbatim.
        if let Some(typed) = parse_explicit_type(trimmed) {
            self.last = None;
            return Parsed::Actions(vec![Action::Type { text: typed }]);
        }

        if char_len > MAX_UTTERANCE_CHARS {
            return Parsed::NotInstant;
        }

        let cleaned = strip_outer(trimmed);
        if cleaned.is_empty() {
            return Parsed::NotInstant;
        }

        let tokens = tokenize(cleaned);
        if tokens.is_empty() {
            return Parsed::NotInstant;
        }

        // 1. Stop / cancel (including repeated forms like "dur dur dur").
        if parse_stop(&tokens) {
            self.last = None;
            return Parsed::Stop;
        }

        // 2. Repeat / half-scroll repeat.
        if is_half_repeat(&tokens) {
            return self.repeat_half_scroll(now_ms);
        }
        if is_full_repeat(&tokens) {
            return self.repeat_last(now_ms);
        }

        // 3. Number overlays.
        if let Some(overlay) = parse_numbers_overlay(&tokens) {
            return overlay;
        }

        // 4. Workflows.
        if let Some(wf) = parse_workflow(cleaned, &tokens) {
            if matches!(wf, Parsed::SaveWorkflow(_) | Parsed::RunWorkflow(_)) {
                self.last = None;
            }
            return wf;
        }

        // 5. Fixed navigation / tab / zoom / editing / window shortcuts.
        if let Some((actions, repeatable)) = parse_fixed_command(&tokens) {
            if repeatable {
                self.last = Some(LastRepeatable {
                    actions: actions.clone(),
                    time_ms: now_ms,
                    is_scroll: false,
                });
            } else {
                self.last = None;
            }
            return Parsed::Actions(actions);
        }

        // 6. Scrolling.
        if let Some(actions) = parse_scroll(&tokens) {
            self.last = Some(LastRepeatable {
                actions: actions.clone(),
                time_ms: now_ms,
                is_scroll: true,
            });
            return Parsed::Actions(actions);
        }

        // 7. Numbered element clicks (before key presses so "2'ye bas" clicks element 2).
        if let Some(click) = parse_click_element(&tokens) {
            self.last = None;
            return Parsed::Actions(vec![click]);
        }

        // 8. Explicit key presses ("enter'a bas", "esc", "ctrl+s bas", "press ctrl s").
        if let Some(combo) = parse_key_command(&tokens) {
            let repeatable = is_repeatable_key(&combo);
            let actions = vec![Action::Key { combo }];
            if repeatable {
                self.last = Some(LastRepeatable {
                    actions: actions.clone(),
                    time_ms: now_ms,
                    is_scroll: false,
                });
            } else {
                self.last = None;
            }
            return Parsed::Actions(actions);
        }

        // 9. Open app or URL ("X aç" / "open X").
        if let Some(open_result) = parse_open(cleaned, &tokens) {
            self.last = None;
            return open_result;
        }

        // 10. Named element clicks ("Kaydet düğmesine tıkla", "click Save", "click the Save button").
        if let Some(name) = parse_click_named(cleaned, &tokens) {
            self.last = None;
            // Gecersiz sayi ("0'a tikla") bir ad degildir.
            if name.chars().all(|c| !c.is_alphabetic()) {
                return Parsed::NotInstant;
            }
            return Parsed::ClickNamed(name);
        }

        Parsed::NotInstant
    }

    fn repeat_last(&mut self, now_ms: u64) -> Parsed {
        if let Some(last) = self.last.as_mut() {
            if is_within_window(now_ms, last.time_ms) {
                last.time_ms = now_ms;
                return Parsed::Actions(last.actions.clone());
            }
        }
        self.last = None;
        Parsed::NotInstant
    }

    fn repeat_half_scroll(&mut self, now_ms: u64) -> Parsed {
        let Some(last) = self.last.as_ref() else {
            return Parsed::NotInstant;
        };
        if !is_within_window(now_ms, last.time_ms) {
            self.last = None;
            return Parsed::NotInstant;
        }
        if !last.is_scroll || last.actions.len() != 1 {
            return Parsed::NotInstant;
        }
        if let Action::Scroll { dx, dy, at } = last.actions[0] {
            let next = Action::Scroll {
                dx: half_step(dx),
                dy: half_step(dy),
                at,
            };
            let actions = vec![next];
            self.last = Some(LastRepeatable {
                actions: actions.clone(),
                time_ms: now_ms,
                is_scroll: true,
            });
            return Parsed::Actions(actions);
        }
        Parsed::NotInstant
    }
}

#[derive(Debug, Clone)]
pub struct Workflows {
    path: PathBuf,
    items: BTreeMap<String, Vec<Action>>,
}

impl Workflows {
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(raw) => {
                let items: BTreeMap<String, Vec<Action>> = serde_json::from_str(&raw)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                Ok(Self {
                    path: path.to_path_buf(),
                    items,
                })
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self {
                path: path.to_path_buf(),
                items: BTreeMap::new(),
            }),
            Err(e) => Err(e),
        }
    }

    pub fn save(&mut self, name: &str, actions: Vec<Action>) -> io::Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "workflow name must not be empty",
            ));
        }
        if trimmed.chars().count() > MAX_WORKFLOW_NAME_CHARS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "workflow name exceeds 60 characters",
            ));
        }
        if actions.len() > MAX_WORKFLOW_ACTIONS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "workflow exceeds 50 actions",
            ));
        }

        let mut view: BTreeMap<&str, &[Action]> = self
            .items
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_slice()))
            .collect();
        view.insert(trimmed, actions.as_slice());

        let payload = serde_json::to_vec_pretty(&view)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let tmp_path = self.create_temp_path();
        let write_result = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(&payload)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp_path, &self.path)?;
            Ok(())
        })();

        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }

        self.items.insert(trimmed.to_string(), actions);
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&[Action]> {
        if let Some(v) = self.items.get(name) {
            return Some(v.as_slice());
        }
        let trimmed = name.trim();
        if let Some(v) = self.items.get(trimmed) {
            return Some(v.as_slice());
        }
        let norm = normalize_tr(trimmed);
        let mut same = self.items.iter().filter(|(k, _)| normalize_tr(k) == norm);
        // "Sabah" ve "sabah" ayri ayri kayitliysa tahmin etme.
        match (same.next(), same.next()) {
            (Some((_, v)), None) => Some(v.as_slice()),
            _ => None,
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.items.keys().cloned().collect()
    }

    fn create_temp_path(&self) -> PathBuf {
        let base_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workflows.json");
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{base_name}.tmp.{}.{seq}", std::process::id());
        match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
            _ => PathBuf::from(tmp_name),
        }
    }
}

struct Token {
    norm: String,
    start: usize,
    end: usize,
}

fn tokenize(s: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut in_word = false;
    let mut word_start = 0;

    for (idx, ch) in s.char_indices() {
        if ch.is_whitespace() {
            if in_word {
                let raw = &s[word_start..idx];
                out.push(Token {
                    norm: normalize_tr(raw),
                    start: word_start,
                    end: idx,
                });
                in_word = false;
            }
        } else if !in_word {
            word_start = idx;
            in_word = true;
        }
    }

    if in_word {
        let raw = &s[word_start..];
        out.push(Token {
            norm: normalize_tr(raw),
            start: word_start,
            end: s.len(),
        });
    }

    out
}

fn normalize_tr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            'İ' | 'I' | 'ı' | 'i' | 'Î' | 'î' => out.push('i'),
            'Ğ' | 'ğ' => out.push('g'),
            'Ü' | 'ü' | 'Û' | 'û' => out.push('u'),
            'Ş' | 'ş' => out.push('s'),
            'Ö' | 'ö' => out.push('o'),
            'Ç' | 'ç' => out.push('c'),
            'Â' | 'â' => out.push('a'),
            '\u{0307}' => {}
            _ => {
                for lc in ch.to_lowercase() {
                    if lc != '\u{0307}' {
                        out.push(lc);
                    }
                }
            }
        }
    }
    out
}

fn is_within_window(now_ms: u64, last_ms: u64) -> bool {
    now_ms
        .checked_sub(last_ms)
        .is_some_and(|elapsed| elapsed <= REPEAT_WINDOW_MS)
}

fn half_step(v: i32) -> i32 {
    if v == 0 {
        0
    } else {
        let mag = (v.abs() / 2).max(1);
        if v < 0 {
            -mag
        } else {
            mag
        }
    }
}

fn is_trailing_punct(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | ',' | ';' | ':' | '\u{2026}')
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '\u{2032}' | '`')
}

fn split_apostrophe(s: &str) -> Option<(&str, &str)> {
    let idx = s.rfind(is_apostrophe)?;
    let ch_len = s[idx..].chars().next().map_or(0, char::len_utf8);
    let stem = &s[..idx];
    let suffix = &s[idx + ch_len..];
    if stem.is_empty() || suffix.is_empty() {
        return None;
    }
    Some((stem, suffix))
}

fn split_first_word(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    match s.find(char::is_whitespace) {
        Some(idx) => Some((&s[..idx], &s[idx..])),
        None => Some((s, "")),
    }
}

fn split_last_word(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_end();
    if s.is_empty() {
        return None;
    }
    match s.rfind(char::is_whitespace) {
        Some(idx) => {
            let ws_len = s[idx..].chars().next().map_or(0, char::len_utf8);
            Some((&s[..idx], &s[idx + ws_len..]))
        }
        None => Some(("", s)),
    }
}

fn unwrap_single_quoted(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    let open = chars.next()?;
    let close = match open {
        '"' => '"',
        '\'' => '\'',
        '\u{201C}' => '\u{201D}',
        '\u{2018}' => '\u{2019}',
        '\u{00AB}' => '\u{00BB}',
        _ => return None,
    };
    let rest = &s[open.len_utf8()..];
    let inner = rest.strip_suffix(close)?;
    if inner.contains(close) {
        return None;
    }
    Some(inner)
}

fn strip_leading_fillers_for_type(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some((word, rest)) = split_first_word(s) {
            let clean = word.trim_end_matches([',', ';']);
            let norm = normalize_tr(clean);
            if matches!(norm.as_str(), "lutfen" | "please" | "hadi" | "bi" | "bir") {
                s = rest;
                continue;
            }
        }
        break;
    }
    s.trim_start()
}

fn strip_outer(mut s: &str) -> &str {
    loop {
        let before = s;
        s = s.trim();
        s = s.trim_end_matches(is_trailing_punct).trim();
        s = s.trim_start_matches([',', ';']).trim();

        if let Some((first, rest)) = split_first_word(s) {
            let first_clean = first.trim_end_matches([',', ';']);
            let norm = normalize_tr(first_clean);
            let rest_trimmed = rest.trim_start_matches([',', ';']).trim_start();
            let strip_lead = match norm.as_str() {
                "lutfen" | "please" | "hadi" => true,
                "bi" | "bir" => {
                    let next_norm = split_first_word(rest_trimmed)
                        .map(|(w, _)| normalize_tr(w.trim_end_matches(is_trailing_punct)))
                        .unwrap_or_default();
                    !matches!(
                        next_norm.as_str(),
                        "daha" | "kez" | "kere" | "defa" | "sefer" | "sayfa" | "adim" | "satir"
                    )
                }
                _ => false,
            };
            if strip_lead {
                s = rest_trimmed;
                continue;
            }
        }

        if let Some((head, last)) = split_last_word(s) {
            let last_clean = last
                .trim_start_matches([',', ';'])
                .trim_end_matches(is_trailing_punct);
            let norm = normalize_tr(last_clean);
            let head_trimmed = head.trim_end_matches([',', ';']).trim_end();
            let strip_tail = match norm.as_str() {
                "lutfen" | "please" | "hadi" => true,
                "bi" | "bir" => {
                    let prev_norm = split_last_word(head_trimmed)
                        .map(|(_, w)| normalize_tr(w.trim_matches(is_trailing_punct)))
                        .unwrap_or_default();
                    !matches!(prev_norm.as_str(), "tikla" | "tik" | "bas" | "click")
                }
                _ => false,
            };
            if strip_tail {
                s = head_trimmed;
                continue;
            }
        }

        if s == before {
            break;
        }
    }
    s
}

/// "type c kablo ne işe yarar", "type hatası nedir": burada "type" yaz komutu degil, adin parcasi.
/// Bu metinleri yazdirmak isteyen "type: ..." diyebilir.
fn type_is_a_noun(payload: &str) -> bool {
    let norm = normalize_tr(payload);
    let norm = norm.trim_end_matches(is_trailing_punct).trim_end();
    let first = norm.split_whitespace().next().unwrap_or("");
    // USB Type-C; "c'nin" ve "c," de sayilir. "c++", "C:\\" ve "ç" sayilmaz.
    let usb_c = payload.starts_with(['c', 'C'])
        && first
            .strip_prefix('c')
            .is_some_and(|k| k.trim_end_matches(is_trailing_punct).is_empty() || k.starts_with(is_apostrophe));
    let asks_meaning = ["nedir", "ne ise yarar", "ne demek", "ne anlama gelir", "ne anlama geliyor"]
        .iter()
        .any(|q| norm.strip_suffix(q).is_some_and(|k| k.ends_with(char::is_whitespace)));
    usb_c || asks_meaning
}

fn parse_explicit_type(trimmed: &str) -> Option<String> {
    let after_lead = strip_leading_fillers_for_type(trimmed);

    // Form 1: `yaz: <X>` or `type: <X>`
    if let Some(colon_idx) = after_lead.find(':') {
        let prefix = &after_lead[..colon_idx];
        if !prefix.is_empty() && !prefix.contains(char::is_whitespace) {
            let norm = normalize_tr(prefix);
            if matches!(norm.as_str(), "yaz" | "type") {
                let payload = after_lead[colon_idx + 1..].trim_start();
                if !payload.is_empty() {
                    return Some(payload.to_string());
                }
                return None;
            }
        }
    }

    // Form 2: `type <X>`
    if let Some((first, rest)) = split_first_word(after_lead) {
        if normalize_tr(first) == "type" {
            let payload = rest.trim_start();
            if !payload.is_empty() && !type_is_a_noun(payload) {
                return Some(payload.to_string());
            }
            return None;
        }
    }

    // Form 3: `"X" yaz` (only when X is quoted)
    let outer = strip_outer(trimmed);
    if let Some((before_yaz, last)) = split_last_word(outer) {
        if normalize_tr(last) == "yaz" {
            let quoted = before_yaz.trim_end();
            if let Some(inner) = unwrap_single_quoted(quoted) {
                if !inner.is_empty() {
                    return Some(inner.to_string());
                }
            }
        }
    }

    None
}

fn norm_slice(tokens: &[Token]) -> Vec<&str> {
    tokens.iter().map(|t| t.norm.as_str()).collect()
}

fn parse_stop(tokens: &[Token]) -> bool {
    if tokens.is_empty() {
        return false;
    }
    if tokens.len() == 2 && tokens[0].norm == "iptal" && tokens[1].norm == "et" {
        return true;
    }
    if tokens.len() == 1 && tokens[0].norm == "vazgec" {
        return true;
    }
    let mut stops = false;
    tokens.iter().all(|t| {
        let w = t
            .norm
            .trim_matches(|c: char| matches!(c, ',' | '!' | '.' | ';'));
        let stop = matches!(
            w,
            "dur" | "durun" | "durdur" | "stop" | "iptal" | "cancel" | "abort"
        );
        stops |= stop;
        stop || matches!(w, "hemen" | "artik" | "now" | "it")
    }) && stops
}

fn is_half_repeat(tokens: &[Token]) -> bool {
    let words = norm_slice(tokens);
    matches!(
        words.as_slice(),
        ["biraz", "daha"]
            | ["az", "daha"]
            | ["azicik", "daha"]
            | ["birazcik", "daha"]
            | ["a", "little", "more"]
            | ["little", "more"]
            | ["a", "bit", "more"]
            | ["bit", "more"]
            | ["slightly", "more"]
    )
}

fn is_full_repeat(tokens: &[Token]) -> bool {
    let words = norm_slice(tokens);
    matches!(
        words.as_slice(),
        ["tekrar"]
            | ["tekrarla"]
            | ["tekrar", "et"]
            | ["bir", "daha"]
            | ["bi", "daha"]
            | ["yine"]
            | ["aynisini", "yap"]
            | ["again"]
            | ["repeat"]
            | ["once", "more"]
            | ["one", "more", "time"]
            | ["do", "it", "again"]
            | ["do", "that", "again"]
    )
}

fn parse_numbers_overlay(tokens: &[Token]) -> Option<Parsed> {
    let words = norm_slice(tokens);
    match words.as_slice() {
        ["numaralari", "goster"]
        | ["numaralari", "ac"]
        | ["numara", "goster"]
        | ["sayilari", "goster"]
        | ["etiketleri", "goster"]
        | ["show", "numbers"]
        | ["show", "the", "numbers"]
        | ["display", "numbers"]
        | ["turn", "on", "numbers"]
        | ["enable", "numbers"]
        | ["show", "labels"] => Some(Parsed::ShowNumbers),
        ["numaralari", "gizle"]
        | ["numaralari", "kapat"]
        | ["numaralari", "sakla"]
        | ["numara", "gizle"]
        | ["sayilari", "gizle"]
        | ["sayilari", "kapat"]
        | ["etiketleri", "gizle"]
        | ["hide", "numbers"]
        | ["hide", "the", "numbers"]
        | ["turn", "off", "numbers"]
        | ["disable", "numbers"]
        | ["hide", "labels"] => Some(Parsed::HideNumbers),
        _ => None,
    }
}

fn is_valid_phrase_name(raw: &str, max_words: usize, max_chars: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let unquoted = if let Some(inner) = unwrap_single_quoted(trimmed) {
        let inner = inner.trim();
        if inner.is_empty() || inner.chars().count() > max_chars {
            return None;
        }
        return Some(inner.to_string());
    } else {
        trimmed
    };

    if unquoted.chars().count() > max_chars {
        return None;
    }
    if unquoted.contains([',', ';', '?', '!']) {
        return None;
    }
    let toks = tokenize(unquoted);
    if toks.is_empty() || toks.len() > max_words {
        return None;
    }
    for tok in &toks {
        if matches!(
            tok.norm.as_str(),
            "ve" | "sonra" | "ama" | "fakat" | "cunku" | "then" | "but" | "because" | "veya"
        ) {
            return None;
        }
    }
    // Reject English "and" when surrounded by clause-like structure or at boundaries.
    if toks.first().is_some_and(|t| t.norm == "and") || toks.last().is_some_and(|t| t.norm == "and")
    {
        return None;
    }
    Some(unquoted.to_string())
}

/// "bu akışı kaydet", "iş akışını çalıştır", "run workflow again": ad soylenmemis.
fn workflow_name(raw: &str) -> Option<String> {
    let name = is_valid_phrase_name(raw, 6, MAX_WORKFLOW_NAME_CHARS)?;
    let unnamed = tokenize(&name).iter().all(|t| {
        matches!(
            t.norm.as_str(),
            "bu" | "su" | "o" | "is" | "yeni" | "son" | "ayni" | "ilk" | "tum" | "butun" | "hangi"
                | "as" | "it" | "this" | "that" | "again" | "now"
        )
    });
    (!unnamed).then_some(name)
}

fn parse_workflow(cleaned: &str, tokens: &[Token]) -> Option<Parsed> {
    let words = norm_slice(tokens);
    match words.as_slice() {
        ["akislari", "listele"]
        | ["akislari", "goster"]
        | ["kayitli", "akislar"]
        | ["akis", "listesi"]
        | ["list", "workflows"]
        | ["show", "workflows"]
        | ["list", "all", "workflows"]
        | ["show", "all", "workflows"] => return Some(Parsed::ListWorkflows),
        _ => {}
    }

    let n = tokens.len();

    // Turkish: "<X> akışını kaydet" / "<X> akışını çalıştır"
    if n >= 3 && matches!(tokens[n - 2].norm.as_str(), "akisini" | "akisi" | "akis") {
        let raw_name = &cleaned[tokens[0].start..tokens[n - 3].end];
        match tokens[n - 1].norm.as_str() {
            "kaydet" => {
                let name = workflow_name(raw_name)?;
                return Some(Parsed::SaveWorkflow(name));
            }
            "calistir" | "baslat" | "oynat" => {
                let name = workflow_name(raw_name)?;
                return Some(Parsed::RunWorkflow(name));
            }
            _ => {}
        }
    }

    // English: "save [the] workflow [as] <X>"
    if n >= 3 && tokens[0].norm == "save" {
        let start_idx = if tokens[1].norm == "workflow" {
            if n >= 4 && tokens[2].norm == "as" {
                Some(3)
            } else {
                Some(2)
            }
        } else if n >= 4 && tokens[1].norm == "the" && tokens[2].norm == "workflow" {
            if n >= 5 && tokens[3].norm == "as" {
                Some(4)
            } else {
                Some(3)
            }
        } else {
            None
        };
        if let Some(idx) = start_idx {
            let raw_name = &cleaned[tokens[idx].start..tokens[n - 1].end];
            let name = workflow_name(raw_name)?;
            return Some(Parsed::SaveWorkflow(name));
        }
    }

    // English: "run|execute|start [the] workflow <X>"
    if n >= 3 && matches!(tokens[0].norm.as_str(), "run" | "execute" | "start") {
        let start_idx = if tokens[1].norm == "workflow" {
            Some(2)
        } else if n >= 4 && tokens[1].norm == "the" && tokens[2].norm == "workflow" {
            Some(3)
        } else {
            None
        };
        if let Some(idx) = start_idx {
            let raw_name = &cleaned[tokens[idx].start..tokens[n - 1].end];
            let name = workflow_name(raw_name)?;
            return Some(Parsed::RunWorkflow(name));
        }
    }

    None
}

fn key_action(combo: &str) -> Vec<Action> {
    vec![Action::Key {
        combo: combo.to_string(),
    }]
}

fn parse_fixed_command(tokens: &[Token]) -> Option<(Vec<Action>, bool)> {
    let words = norm_slice(tokens);

    // Counted page up/down (e.g., "2 sayfa aşağı", "iki sayfa yukarı", "2 pages down")
    if let Some(paged) = parse_counted_page(&words) {
        return Some((paged, true));
    }

    match words.as_slice() {
        // Top / bottom
        ["en", "uste", "git"]
        | ["en", "uste"]
        | ["en", "uste", "cik"]
        | ["en", "ust"]
        | ["en", "basa", "git"]
        | ["en", "basa"]
        | ["basa", "don"]
        | ["basa", "git"]
        | ["sayfa", "basi"]
        | ["sayfanin", "basina", "git"]
        | ["sayfanin", "en", "ustune", "git"]
        | ["go", "to", "top"]
        | ["go", "to", "the", "top"]
        | ["scroll", "to", "top"]
        | ["scroll", "to", "the", "top"]
        | ["to", "top"]
        | ["top", "of", "page"]
        | ["back", "to", "top"]
        | ["go", "to", "beginning"] => Some((key_action("ctrl+home"), true)),

        ["en", "alta", "git"]
        | ["en", "alta"]
        | ["en", "alta", "in"]
        | ["en", "alt"]
        | ["en", "sona", "git"]
        | ["en", "sona"]
        | ["sona", "git"]
        | ["sayfa", "sonu"]
        | ["sayfanin", "sonuna", "git"]
        | ["sayfanin", "en", "altina", "git"]
        | ["go", "to", "bottom"]
        | ["go", "to", "the", "bottom"]
        | ["scroll", "to", "bottom"]
        | ["scroll", "to", "the", "bottom"]
        | ["to", "bottom"]
        | ["bottom", "of", "page"]
        | ["go", "to", "end"]
        | ["go", "to", "the", "end"] => Some((key_action("ctrl+end"), true)),

        // Page down / up
        ["sayfa", "asagi"]
        | ["bir", "sayfa", "asagi"]
        | ["sayfa", "asagi", "kaydir"]
        | ["sayfa", "asagi", "in"]
        | ["bir", "sayfa", "asagi", "kaydir"]
        | ["bir", "sayfa", "asagi", "in"]
        | ["page", "down"]
        | ["pagedown"]
        | ["pgdn"]
        | ["one", "page", "down"]
        | ["scroll", "a", "page", "down"] => Some((key_action("pagedown"), true)),

        ["sayfa", "yukari"]
        | ["bir", "sayfa", "yukari"]
        | ["sayfa", "yukari", "kaydir"]
        | ["sayfa", "yukari", "cik"]
        | ["bir", "sayfa", "yukari", "kaydir"]
        | ["bir", "sayfa", "yukari", "cik"]
        | ["page", "up"]
        | ["pageup"]
        | ["pgup"]
        | ["one", "page", "up"]
        | ["scroll", "a", "page", "up"] => Some((key_action("pageup"), true)),

        // Tabs
        ["sonraki", "sekme"]
        | ["sonraki", "sekmeye", "gec"]
        | ["sonraki", "sekmeye", "git"]
        | ["siradaki", "sekme"]
        | ["sagdaki", "sekme"]
        | ["diger", "sekme"]
        | ["next", "tab"]
        | ["switch", "to", "next", "tab"] => Some((key_action("ctrl+tab"), true)),

        ["onceki", "sekme"]
        | ["onceki", "sekmeye", "gec"]
        | ["onceki", "sekmeye", "git"]
        | ["soldaki", "sekme"]
        | ["previous", "tab"]
        | ["prev", "tab"]
        | ["switch", "to", "previous", "tab"] => Some((key_action("ctrl+shift+tab"), true)),

        // Open / close / reopen tab (never repeatable)
        ["yeni", "sekme"]
        | ["yeni", "sekme", "ac"]
        | ["sekme", "ac"]
        | ["new", "tab"]
        | ["open", "new", "tab"]
        | ["open", "a", "new", "tab"] => Some((key_action("ctrl+t"), false)),

        ["sekmeyi", "kapat"]
        | ["sekme", "kapat"]
        | ["bu", "sekmeyi", "kapat"]
        | ["aktif", "sekmeyi", "kapat"]
        | ["close", "tab"]
        | ["close", "this", "tab"]
        | ["close", "the", "tab"]
        | ["close", "current", "tab"] => Some((key_action("ctrl+w"), false)),

        ["kapatilan", "sekmeyi", "ac"]
        | ["kapanan", "sekmeyi", "ac"]
        | ["son", "kapatilan", "sekmeyi", "ac"]
        | ["kapali", "sekmeyi", "ac"]
        | ["sekmeyi", "geri", "ac"]
        | ["reopen", "closed", "tab"]
        | ["reopen", "tab"]
        | ["reopen", "last", "tab"]
        | ["reopen", "last", "closed", "tab"]
        | ["open", "closed", "tab"]
        | ["restore", "closed", "tab"]
        | ["undo", "close", "tab"] => Some((key_action("ctrl+shift+t"), false)),

        // Navigation
        ["geri", "git"]
        | ["geri", "don"]
        | ["geri"]
        | ["onceki", "sayfa"]
        | ["go", "back"]
        | ["back"]
        | ["navigate", "back"]
        | ["previous", "page"] => Some((key_action("alt+left"), true)),

        ["ileri", "git"]
        | ["ileri"]
        | ["sonraki", "sayfa"]
        | ["go", "forward"]
        | ["forward"]
        | ["navigate", "forward"]
        | ["next", "page"] => Some((key_action("alt+right"), true)),

        ["yenile"]
        | ["sayfayi", "yenile"]
        | ["tekrar", "yukle"]
        | ["yeniden", "yukle"]
        | ["refresh"]
        | ["reload"]
        | ["refresh", "page"]
        | ["reload", "page"]
        | ["refresh", "the", "page"]
        | ["reload", "the", "page"] => Some((key_action("f5"), true)),

        // Zoom
        ["yakinlastir"]
        | ["ekrani", "yakinlastir"]
        | ["sayfayi", "yakinlastir"]
        | ["yakinlas"]
        | ["zoom", "in"] => Some((key_action("ctrl+plus"), true)),

        ["uzaklastir"]
        | ["ekrani", "uzaklastir"]
        | ["sayfayi", "uzaklastir"]
        | ["uzaklas"]
        | ["zoom", "out"] => Some((key_action("ctrl+minus"), true)),

        ["normal", "boyut"]
        | ["normal", "boyuta", "don"]
        | ["normal", "boyuta", "getir"]
        | ["gercek", "boyut"]
        | ["yakinlastirmayi", "sifirla"]
        | ["zoom", "sifirla"]
        | ["boyutu", "sifirla"]
        | ["normal", "size"]
        | ["reset", "zoom"]
        | ["actual", "size"]
        | ["default", "zoom"]
        | ["zoom", "reset"]
        | ["zoom", "normal"] => Some((key_action("ctrl+0"), true)),

        // Editing shortcuts
        ["kaydet"] | ["dosyayi", "kaydet"] | ["save"] | ["save", "file"] => {
            Some((key_action("ctrl+s"), true))
        }
        ["kopyala"] | ["secimi", "kopyala"] | ["copy"] | ["copy", "selection"] => {
            Some((key_action("ctrl+c"), true))
        }
        ["yapistir"] | ["paste"] => Some((key_action("ctrl+v"), true)),
        ["kes"] | ["secimi", "kes"] | ["cut"] | ["cut", "selection"] => {
            Some((key_action("ctrl+x"), true))
        }
        ["geri", "al"] | ["undo"] => Some((key_action("ctrl+z"), true)),
        ["yinele"] | ["ileri", "al"] | ["redo"] => Some((key_action("ctrl+y"), true)),
        ["tumunu", "sec"] | ["hepsini", "sec"] | ["her", "seyi", "sec"] | ["select", "all"] => {
            Some((key_action("ctrl+a"), true))
        }
        ["bul"]
        | ["sayfada", "bul"]
        | ["sayfada", "ara"]
        | ["find"]
        | ["find", "in", "page"]
        | ["find", "on", "page"] => Some((key_action("ctrl+f"), true)),

        // Window management
        ["pencereyi", "kucult"]
        | ["pencere", "kucult"]
        | ["simge", "durumuna", "kucult"]
        | ["simge", "durumuna", "getir"]
        | ["simge", "durumuna", "al"]
        | ["minimize", "et"]
        | ["minimize"]
        | ["minimise"]
        | ["minimize", "window"]
        | ["minimise", "window"]
        | ["minimize", "the", "window"]
        | ["minimise", "the", "window"] => Some((key_action("win+down"), true)),

        ["pencereyi", "buyut"]
        | ["pencere", "buyut"]
        | ["ekrani", "kapla"]
        | ["ekrani", "kaplat"]
        | ["maksimize", "et"]
        | ["maximize", "et"]
        | ["maximize"]
        | ["maximise"]
        | ["maximize", "window"]
        | ["maximise", "window"]
        | ["maximize", "the", "window"]
        | ["maximise", "the", "window"] => Some((key_action("win+up"), true)),

        ["masaustunu", "goster"]
        | ["masaustune", "git"]
        | ["masaustune", "don"]
        | ["masaustu"]
        | ["show", "desktop"]
        | ["show", "the", "desktop"]
        | ["go", "to", "desktop"] => Some((key_action("win+d"), true)),

        ["pencere", "degistir"]
        | ["pencereyi", "degistir"]
        | ["diger", "pencere"]
        | ["sonraki", "pencere"]
        | ["diger", "pencereye", "gec"]
        | ["pencere", "gec"]
        | ["switch", "window"]
        | ["switch", "windows"]
        | ["next", "window"]
        | ["change", "window"]
        | ["alt", "tab"] => Some((key_action("alt+tab"), true)),

        _ => None,
    }
}

fn parse_counted_page(words: &[&str]) -> Option<Vec<Action>> {
    match words {
        [n, "sayfa", "asagi"]
        | [n, "sayfa", "asagi", "kaydir"]
        | [n, "sayfa", "asagi", "in"]
        | [n, "pages", "down"]
        | [n, "page", "down"] => {
            let count = parse_count_number(n, 10)? as usize;
            Some(vec![
                Action::Key {
                    combo: "pagedown".to_string(),
                };
                count
            ])
        }
        [n, "sayfa", "yukari"]
        | [n, "sayfa", "yukari", "kaydir"]
        | [n, "sayfa", "yukari", "cik"]
        | [n, "pages", "up"]
        | [n, "page", "up"] => {
            let count = parse_count_number(n, 10)? as usize;
            Some(vec![
                Action::Key {
                    combo: "pageup".to_string(),
                };
                count
            ])
        }
        _ => None,
    }
}

fn parse_cardinal_word(norm: &str) -> Option<u32> {
    match norm {
        "bir" | "one" => Some(1),
        "iki" | "two" => Some(2),
        "uc" | "three" => Some(3),
        "dort" | "four" => Some(4),
        "bes" | "five" => Some(5),
        "alti" | "six" => Some(6),
        "yedi" | "seven" => Some(7),
        "sekiz" | "eight" => Some(8),
        "dokuz" | "nine" => Some(9),
        "on" | "ten" => Some(10),
        _ => None,
    }
}

fn parse_count_number(norm: &str, max: i32) -> Option<i32> {
    if !norm.is_empty() && norm.bytes().all(|b| b.is_ascii_digit()) {
        let n = norm.parse::<i32>().ok()?;
        return (1..=max).contains(&n).then_some(n);
    }
    parse_cardinal_word(norm).and_then(|n| {
        let n = n as i32;
        (1..=max).contains(&n).then_some(n)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollDir {
    Down,
    Up,
    Right,
    Left,
}

fn parse_scroll(tokens: &[Token]) -> Option<Vec<Action>> {
    let words = norm_slice(tokens);
    let mut dir: Option<ScrollDir> = None;
    let mut magnitude: Option<i32> = None;
    let mut count: Option<i32> = None;
    let mut has_verb = false;
    let mut has_times = false;
    let mut has_sayfayi = false;
    let mut implied_only_in_or_cik = false;

    let mut i = 0;
    while i < words.len() {
        // Multi-word English magnitudes
        if i + 2 < words.len()
            && words[i] == "a"
            && words[i + 1] == "little"
            && words[i + 2] == "bit"
        {
            if magnitude.is_some() {
                return None;
            }
            magnitude = Some(DEFAULT_SCROLL_SMALL);
            i += 3;
            continue;
        }
        if i + 1 < words.len() && words[i] == "a" && matches!(words[i + 1], "little" | "bit") {
            if magnitude.is_some() {
                return None;
            }
            magnitude = Some(DEFAULT_SCROLL_SMALL);
            i += 2;
            continue;
        }
        if i + 1 < words.len() && words[i] == "a" && words[i + 1] == "lot" {
            if magnitude.is_some() {
                return None;
            }
            magnitude = Some(DEFAULT_SCROLL_BIG);
            i += 2;
            continue;
        }

        match words[i] {
            "asagi" | "asagiya" | "down" | "downward" | "downwards" => {
                if dir.is_some() && dir != Some(ScrollDir::Down) {
                    return None;
                }
                if dir.is_some() && !implied_only_in_or_cik {
                    return None;
                }
                dir = Some(ScrollDir::Down);
                implied_only_in_or_cik = false;
            }
            "yukari" | "yukariya" | "up" | "upward" | "upwards" => {
                if dir.is_some() && dir != Some(ScrollDir::Up) {
                    return None;
                }
                if dir.is_some() && !implied_only_in_or_cik {
                    return None;
                }
                dir = Some(ScrollDir::Up);
                implied_only_in_or_cik = false;
            }
            "saga" | "sag" | "right" => {
                if dir.is_some() {
                    return None;
                }
                dir = Some(ScrollDir::Right);
            }
            "sola" | "sol" | "left" => {
                if dir.is_some() {
                    return None;
                }
                dir = Some(ScrollDir::Left);
            }
            "kaydir" | "scroll" | "git" => {
                if has_verb {
                    return None;
                }
                has_verb = true;
            }
            "in" => {
                if has_verb {
                    return None;
                }
                if let Some(d) = dir {
                    if d != ScrollDir::Down {
                        return None;
                    }
                } else {
                    dir = Some(ScrollDir::Down);
                    implied_only_in_or_cik = true;
                }
                has_verb = true;
            }
            "cik" => {
                if has_verb {
                    return None;
                }
                if let Some(d) = dir {
                    if d != ScrollDir::Up {
                        return None;
                    }
                } else {
                    dir = Some(ScrollDir::Up);
                    implied_only_in_or_cik = true;
                }
                has_verb = true;
            }
            "sayfayi" => {
                if has_sayfayi {
                    return None;
                }
                has_sayfayi = true;
            }
            "biraz" | "az" | "azicik" | "birazcik" | "hafif" | "little" | "bit" | "slightly" => {
                if magnitude.is_some() {
                    return None;
                }
                magnitude = Some(DEFAULT_SCROLL_SMALL);
            }
            "cok" | "fazla" | "iyice" | "baya" | "bayagi" | "lot" | "much" | "way" | "far" => {
                if magnitude.is_some() {
                    return None;
                }
                magnitude = Some(DEFAULT_SCROLL_BIG);
            }
            "once" => {
                // Turkce "önce" de boyle duzlesir.
                if count.is_some() || !words.iter().any(|w| matches!(*w, "up" | "down" | "left" | "right" | "scroll")) {
                    return None;
                }
                count = Some(1);
                has_times = true;
            }
            "twice" => {
                if count.is_some() {
                    return None;
                }
                count = Some(2);
                has_times = true;
            }
            "kez" | "kere" | "defa" | "sefer" | "times" | "time" => {
                if has_times {
                    return None;
                }
                has_times = true;
            }
            other => {
                let n = parse_count_number(other, MAX_SCROLL_COUNT)?;
                if count.is_some() {
                    return None;
                }
                count = Some(n);
            }
        }
        i += 1;
    }

    let dir = dir?;

    // Reject bare 1-word "in" / "çık" (ambiguous on their own).
    if words.len() == 1 && implied_only_in_or_cik {
        return None;
    }

    // Reject dangling "kez"/"times" without a number.
    if has_times && count.is_none() {
        return None;
    }

    // If "sayfayı" is used, require an explicit verb.
    if has_sayfayi && !has_verb {
        return None;
    }

    // "2 çık", "5 in", "a bit in": kaydirma oldugu belli degil.
    let ingilizce = words.iter().any(|w| matches!(*w, "a" | "bit" | "little" | "lot" | "way" | "far" | "much" | "slightly"));
    if implied_only_in_or_cik && (ingilizce || count.is_some() && !has_times) {
        return None;
    }

    // Must have a verb, a magnitude ("biraz aşağı"), or a counted multiplier ("5 kez aşağı").
    let has_action_cue = has_verb || magnitude.is_some() || (count.is_some() && has_times);
    if !has_action_cue {
        return None;
    }

    let base = magnitude.unwrap_or(DEFAULT_SCROLL_NORMAL);
    let mult = count.unwrap_or(1);
    let steps = base.saturating_mul(mult);

    let mut actions = Vec::new();
    let mut left = steps;
    while left > 0 {
        let n = left.min(MAX_SCROLL_STEP);
        left -= n;
        let (dx, dy) = match dir {
            ScrollDir::Down => (0, n),
            ScrollDir::Up => (0, -n),
            ScrollDir::Right => (n, 0),
            ScrollDir::Left => (-n, 0),
        };
        actions.push(Action::Scroll { dx, dy, at: None });
    }
    Some(actions)
}

fn parse_click_number(norm: &str) -> Option<u32> {
    if !norm.is_empty() && norm.bytes().all(|b| b.is_ascii_digit()) {
        let n = norm.parse::<u32>().ok()?;
        return (n >= 1).then_some(n);
    }
    if let Some(n) = parse_cardinal_word(norm) {
        return Some(n);
    }
    if let Some((stem, suffix)) = split_apostrophe(norm) {
        if matches!(suffix, "e" | "a" | "ye" | "ya") {
            if !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit()) {
                let n = stem.parse::<u32>().ok()?;
                return (n >= 1).then_some(n);
            }
            if let Some(n) = parse_cardinal_word(stem) {
                return Some(n);
            }
        }
        return None;
    }
    let digit_end = norm.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_end > 0 && digit_end < norm.len() {
        let stem = &norm[..digit_end];
        let suffix = &norm[digit_end..];
        if matches!(suffix, "e" | "a" | "ye" | "ya") {
            let n = stem.parse::<u32>().ok()?;
            return (n >= 1).then_some(n);
        }
        return None;
    }
    match norm {
        "bire" => Some(1),
        "ikiye" => Some(2),
        "uce" => Some(3),
        "dorde" | "dorte" => Some(4),
        "bese" => Some(5),
        "altiya" => Some(6),
        "yediye" => Some(7),
        "sekize" => Some(8),
        "dokuza" => Some(9),
        // "ona" yok: "ona tıkla" onuncu oge degil, "su ogeye" demektir.
        _ => None,
    }
}

fn parse_click_element(tokens: &[Token]) -> Option<Action> {
    let words = norm_slice(tokens);
    // "click on": buradaki "on" Turkce 10 degildir.
    if words.iter().any(|w| w.contains("click")) && words.last() == Some(&"on") {
        return None;
    }
    let make = |no: u32, button: Button, count: u8| Action::ClickElement { no, button, count };

    match words.as_slice() {
        // Turkish: "<N>'ye tıkla" / "<N>'ye bas" / "tıkla <N>"
        [n, "tikla"] | [n, "bas"] | ["tikla", n] => {
            Some(make(parse_click_number(n)?, Button::Left, 1))
        }
        [n, "numaraya", "tikla"] | [n, "numaraya", "bas"] => {
            Some(make(parse_click_number(n)?, Button::Left, 1))
        }

        // Turkish right click
        ["sag", "tikla", n] | ["sag", "tik", n] | [n, "sag", "tikla"] | [n, "sag", "tik"] => {
            Some(make(parse_click_number(n)?, Button::Right, 1))
        }

        // Turkish middle click
        ["orta", "tikla", n] | ["orta", "tik", n] | [n, "orta", "tikla"] | [n, "orta", "tik"] => {
            Some(make(parse_click_number(n)?, Button::Middle, 1))
        }

        // Turkish double click
        ["cift", "tikla", n] | ["cift", "tik", n] | [n, "cift", "tikla"] | [n, "cift", "tik"] => {
            Some(make(parse_click_number(n)?, Button::Left, 2))
        }

        // English left click
        ["click", n] | ["click", "on", n] | ["click", "number", n] => {
            Some(make(parse_click_number(n)?, Button::Left, 1))
        }

        // English right click
        ["right", "click", n]
        | ["right", "click", "on", n]
        | ["right-click", n]
        | ["rightclick", n] => Some(make(parse_click_number(n)?, Button::Right, 1)),

        // English middle click
        ["middle", "click", n]
        | ["middle", "click", "on", n]
        | ["middle-click", n]
        | ["middleclick", n] => Some(make(parse_click_number(n)?, Button::Middle, 1)),

        // English double click
        ["double", "click", n]
        | ["double", "click", "on", n]
        | ["double-click", n]
        | ["doubleclick", n] => Some(make(parse_click_number(n)?, Button::Left, 2)),

        // Triple click
        ["triple", "click", n] | ["triple-click", n] | ["uclu", "tikla", n] => {
            Some(make(parse_click_number(n)?, Button::Left, 3))
        }

        _ => None,
    }
}

fn is_repeatable_key(combo: &str) -> bool {
    !matches!(
        combo,
        "ctrl+w" | "ctrl+f4" | "alt+f4" | "ctrl+t" | "ctrl+shift+t"
    )
}

fn parse_key_command(tokens: &[Token]) -> Option<String> {
    let words = norm_slice(tokens);
    let n = words.len();

    // Bare single key or combo (without "press" / "bas")
    if n == 1 {
        let w = words[0];
        if w.contains('+') {
            return parse_key_parts(&[w], true);
        }
        return match w {
            "esc" | "escape" => Some("esc".to_string()),
            // Tek basina "return" geri don demek de olabilir.
            "enter" => Some("enter".to_string()),
            "tab" => Some("tab".to_string()),
            "backspace" => Some("backspace".to_string()),
            "delete" | "del" => Some("delete".to_string()),
            _ if is_function_key(w) => Some(w.to_string()),
            _ => None,
        };
    }

    // English: "press [the] <key...> [key]" or "hit [the] <key...> [key]"
    if matches!(words[0], "press" | "hit") {
        let mut slice = &words[1..];
        if slice.first().copied() == Some("the") {
            slice = &slice[1..];
        }
        if slice.len() > 1 && slice.last().copied() == Some("key") {
            slice = &slice[..slice.len() - 1];
        }
        if !slice.is_empty() {
            return parse_key_parts(slice, false);
        }
        return None;
    }

    // Turkish: "<key...> tusuna bas" / "<key...> bas"
    if words[n - 1] == "bas" {
        let mut slice = &words[..n - 1];
        if slice.len() > 1 && matches!(slice[slice.len() - 1], "tusuna" | "tusa" | "tusu") {
            slice = &slice[..slice.len() - 1];
        }
        if slice.is_empty() {
            return None;
        }
        // Strip optional Turkish dative suffix on the last token of the key spec.
        let last_owned: String;
        let mut owned_parts: Vec<&str> = slice.to_vec();
        if let Some(last) = owned_parts.last_mut() {
            if let Some(stripped) = strip_key_dative(last) {
                last_owned = stripped.to_string();
                *last = last_owned.as_str();
            }
        }
        return parse_key_parts(&owned_parts, false);
    }

    None
}

fn strip_key_dative(word: &str) -> Option<&str> {
    if let Some((stem, suffix)) = split_apostrophe(word) {
        if matches!(suffix, "a" | "e" | "ya" | "ye" | "na" | "ne") {
            return Some(stem);
        }
    }
    match word {
        "entera" => Some("enter"),
        "taba" => Some("tab"),
        "bosluga" => Some("space"),
        "escye" => Some("esc"),
        _ => None,
    }
}

fn is_function_key(w: &str) -> bool {
    if let Some(rest) = w.strip_prefix('f') {
        if let Ok(num) = rest.parse::<u8>() {
            return (1..=12).contains(&num);
        }
    }
    false
}

fn split_plus_token(tok: &str) -> Vec<&str> {
    if !tok.contains('+') {
        return vec![tok];
    }
    let mut parts = Vec::new();
    let mut rest = tok;
    while !rest.is_empty() {
        if rest == "+" {
            parts.push("+");
            break;
        }
        if let Some(idx) = rest.find('+') {
            let head = &rest[..idx];
            if !head.is_empty() {
                parts.push(head);
            } else {
                parts.push("+");
            }
            rest = &rest[idx + 1..];
            if rest == "+" {
                parts.push("+");
                break;
            }
        } else {
            parts.push(rest);
            break;
        }
    }
    parts
}

fn parse_key_parts(tokens: &[&str], require_modifier: bool) -> Option<String> {
    // Expand '+' within tokens first.
    let mut flat: Vec<&str> = Vec::new();
    for tok in tokens {
        for part in split_plus_token(tok) {
            if !part.is_empty() {
                flat.push(part);
            }
        }
    }
    if flat.is_empty() {
        return None;
    }

    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut has_win = false;
    let mut main_key: Option<&str> = None;

    let mut i = 0;
    while i < flat.len() {
        // Two-word key names
        if i + 1 < flat.len() {
            let pair = (flat[i], flat[i + 1]);
            let matched_pair = match pair {
                ("page", "up") => Some("pageup"),
                ("page", "down") => Some("pagedown"),
                ("up", "arrow") | ("yukari", "ok") => Some("up"),
                ("down", "arrow") | ("asagi", "ok") => Some("down"),
                ("left", "arrow") | ("sol", "ok") => Some("left"),
                ("right", "arrow") | ("sag", "ok") => Some("right"),
                ("geri", "sil") | ("back", "space") => Some("backspace"),
                _ => None,
            };
            if let Some(k) = matched_pair {
                if main_key.is_some() {
                    return None;
                }
                main_key = Some(k);
                i += 2;
                continue;
            }
        }

        let part = flat[i];
        match part {
            "ctrl" | "control" | "kontrol" => {
                if has_ctrl || main_key.is_some() {
                    return None;
                }
                has_ctrl = true;
            }
            "alt" => {
                if has_alt || main_key.is_some() {
                    return None;
                }
                has_alt = true;
            }
            "shift" => {
                if has_shift || main_key.is_some() {
                    return None;
                }
                has_shift = true;
            }
            "win" | "windows" | "super" | "meta" | "cmd" | "command" => {
                if has_win || main_key.is_some() {
                    return None;
                }
                has_win = true;
            }
            other => {
                let key = canonical_key_name(other)?;
                if main_key.is_some() {
                    return None;
                }
                main_key = Some(key);
            }
        }
        i += 1;
    }

    let key = main_key?;
    let any_mod = has_ctrl || has_alt || has_shift || has_win;
    if require_modifier && !any_mod {
        return None;
    }

    let mut out = String::new();
    if has_ctrl {
        out.push_str("ctrl+");
    }
    if has_alt {
        out.push_str("alt+");
    }
    if has_shift {
        out.push_str("shift+");
    }
    if has_win {
        out.push_str("win+");
    }
    out.push_str(key);
    Some(out)
}

fn canonical_key_name(w: &str) -> Option<&str> {
    if w.len() == 1 && w.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(w);
    }
    if is_function_key(w) {
        return Some(w);
    }
    match w {
        "enter" | "return" => Some("enter"),
        "esc" | "escape" => Some("esc"),
        "tab" => Some("tab"),
        "space" | "spacebar" | "bosluk" => Some("space"),
        "backspace" => Some("backspace"),
        "delete" | "del" => Some("delete"),
        "insert" | "ins" => Some("insert"),
        "home" => Some("home"),
        "end" => Some("end"),
        "pageup" | "pgup" => Some("pageup"),
        "pagedown" | "pgdn" | "pgdown" => Some("pagedown"),
        "up" => Some("up"),
        "down" => Some("down"),
        "left" => Some("left"),
        "right" => Some("right"),
        "plus" | "+" | "arti" => Some("plus"),
        "minus" | "-" | "eksi" => Some("minus"),
        "printscreen" | "prtsc" => Some("printscreen"),
        "capslock" => Some("capslock"),
        _ => None,
    }
}

fn parse_open(cleaned: &str, tokens: &[Token]) -> Option<Parsed> {
    let n = tokens.len();
    if n < 2 {
        return None;
    }

    let turkish = tokens[n - 1].norm == "ac";
    let raw_target = if turkish {
        // Turkish: "<X> [uygulamasını|programını] aç" (must be a separate final token "ac")
        let end_idx = if n >= 3
            && matches!(
                tokens[n - 2].norm.as_str(),
                "uygulamasini" | "uygulamayi" | "programini" | "programi"
            ) {
            n - 3
        } else {
            n - 2
        };
        &cleaned[tokens[0].start..tokens[end_idx].end]
    } else if tokens[0].norm == "open" {
        // English: "open [the] <X>"
        let first = if n >= 3 && tokens[1].norm == "the" { 2 } else { 1 };
        &cleaned[tokens[first].start..tokens[n - 1].end]
    } else {
        return None;
    };

    let target = raw_target.trim();
    // "ders programını aç": cizelge, uygulama degil.
    if n >= 3 && tokens[n - 2].norm == "programini"
        && matches!(tokens[n - 3].norm.as_str(), "ders" | "sinav" | "calisma" | "haftalik" | "gunluk" | "tv" | "televizyon" | "yayin" | "diyet" | "antrenman")
    {
        return None;
    }
    if target.is_empty() {
        return None;
    }
    let quoted = unwrap_single_quoted(target).is_some();
    let target = unwrap_single_quoted(target).unwrap_or(target).trim();
    let target = if turkish && !quoted { strip_accusative(target) } else { target };
    if target.is_empty() {
        return None;
    }

    // Check URL / scheme classification first (reject non-http(s) schemes completely).
    match classify_url_target(target) {
        UrlClass::HttpUrl(url) => return Some(Parsed::Actions(vec![Action::OpenUrl { url }])),
        UrlClass::ForbiddenScheme => return Some(Parsed::NotInstant),
        UrlClass::NotUrl => {}
    }

    // Validate app name: reject multi-clause sentences.
    let app_name = is_valid_phrase_name(target, 5, 80)?;
    // Uygulama acicinin zaten reddettigi isaretler ve dosya adlari ("rapor.pdf").
    if app_name.contains(|c: char| is_apostrophe(c) || "\\/:*?\"<>|%^&;$=,@".contains(c))
        || (app_name.contains('.') && !normalize_tr(&app_name).ends_with(".exe"))
    {
        return None;
    }
    let app_name = if quoted { app_name } else { plain_app_name(&app_name, turkish)? };
    Some(Parsed::Actions(vec![Action::OpenApp { name: app_name }]))
}

/// "Chrome'u" -> "Chrome"
fn strip_accusative(target: &str) -> &str {
    match split_apostrophe(target) {
        Some((stem, suffix)) if matches!(normalize_tr(suffix).as_str(), "i" | "u" | "yi" | "yu") => stem,
        _ => target,
    }
}

/// Acilacak sey gercekten bir uygulama adi mi? Emin degilse None: "dosyayı aç", "yeni pencere aç", "open it".
fn plain_app_name(name: &str, turkish: bool) -> Option<String> {
    let toks = tokenize(name);
    let words = norm_slice(&toks);
    let joined = words.join(" ");

    // Belirtme hali -> uygulama adi
    let base = match joined.as_str() {
        "not defterini" => Some("Not Defteri"),
        "hesap makinesini" => Some("Hesap Makinesi"),
        "dosya gezginini" => Some("Dosya Gezgini"),
        "gorev yoneticisini" => Some("Görev Yöneticisi"),
        "denetim masasini" => Some("Denetim Masası"),
        "komut istemini" => Some("Komut İstemi"),
        "ekran alintisi aracini" => Some("Ekran Alıntısı Aracı"),
        "tarayiciyi" => Some("Tarayıcı"),
        "ayarlari" => Some("Ayarlar"),
        "takvimi" => Some("Takvim"),
        "kamerayi" => Some("Kamera"),
        "magazayi" => Some("Mağaza"),
        "fotograflari" => Some("Fotoğraflar"),
        "terminali" => Some("Terminal"),
        "hava durumunu" => Some("Hava Durumu"),
        _ => None,
    };
    if let (true, Some(base)) = (turkish, base) {
        return Some(base.to_string());
    }
    if matches!(
        joined.as_str(),
        "not defteri"
            | "hesap makinesi"
            | "dosya gezgini"
            | "gorev yoneticisi"
            | "denetim masasi"
            | "komut istemi"
            | "ekran alintisi araci"
            | "ekran alintisi"
            | "tarayici"
            | "hava durumu"
            | "file explorer"
            | "gemini"
            | "kodi"
            | "ubuntu"
    ) {
        return Some(name.to_string());
    }

    const ANYWHERE: &[&str] = &[
        // Turkce
        "yeni", "tekrar", "yeniden", "geri", "hemen", "simdi", "burada", "orada", "once", "ile", "icin", "bana",
        "ilk", "ikinci", "kapat", "kaydir", "yaz", "tikla", "ac", "sekmede", "pencerede",
        // Ingilizce
        "it", "this", "that", "them", "a", "an", "my", "new", "in", "with", "for", "to", "from", "and", "now",
        "again", "up", "first", "second", "last", "next", "close", "click", "type", "scroll",
    ];
    const AS_LAST: &[&str] = &[
        "sekme", "pencere", "dosya", "klasor", "belge", "sayfa", "link", "baglanti", "ses", "isik", "video",
        "muzik", "sarki", "film", "oyun", "delik", "ekran", "mod", "bluetooth", "mikrofon", "resim", "file", "files", "folder",
        "window", "tab", "page", "menu", "document", "email", "message", "door", "image", "picture", "everything",
    ];
    // "sesi biraz aç", "yarın sabah chrome'u aç": nesne, olcu ya da zaman; yalniz baslarina ad olabilirler.
    const IN_PHRASE: &[&str] = &[
        "sesi", "muzigi", "sarkiyi", "videoyu", "ekrani", "isigi", "parlakligi", "dosyayi", "sayfayi", "biraz", "daha", "kadar", "iyice",
        "tamamen", "yarin", "bugun", "aksam", "aksama", "sabah", "gece", "oglen", "ogle", "haftaya", "her", "artik", "acilen", "degil", "yerine", "evet", "hayir", "tamam", "peki", "olur", "otuzda", "bucukta", "kirkta", "ellide", "yirmide",
    ];
    let last = words.last()?;
    // "youtube tarkan aç" bir aramadir.
    if turkish && matches!(words[..], ["youtube" | "yutub" | "spotify", ikinci, ..] if !matches!(ikinci, "music" | "muzik" | "kids" | "tv" | "studio")) {
        return None;
    }
    if turkish && (words[0] == "de" || words[0] == "da") {
        // "bir de youtube'u aç"
        return None;
    }
    if turkish && matches!(joined.as_str(), "evet" | "hayir" | "tamam" | "peki" | "olur") {
        return None;
    }
    if turkish && words.len() > 1 && words.iter().any(|w| IN_PHRASE.contains(w)) {
        return None;
    }
    if words.iter().any(|w| ANYWHERE.contains(w)) || AS_LAST.contains(last) {
        return None;
    }
    // Sonda i/ı/u/ü: buyuk olasilikla belirtme hali ("müziği", "sesi"), uygulama adi degil.
    if turkish && last.ends_with(['i', 'u']) {
        return None;
    }
    Some(name.to_string())
}

enum UrlClass {
    HttpUrl(String),
    ForbiddenScheme,
    NotUrl,
}

fn classify_url_target(target: &str) -> UrlClass {
    if target.contains(char::is_whitespace) {
        return UrlClass::NotUrl;
    }

    // Explicit http:// or https://
    if let Some(rest) = strip_ascii_prefix_ignore_case(target, "https://") {
        return if is_valid_url_rest(rest) {
            UrlClass::HttpUrl(format!("https://{rest}"))
        } else {
            UrlClass::ForbiddenScheme
        };
    }
    if let Some(rest) = strip_ascii_prefix_ignore_case(target, "http://") {
        return if is_valid_url_rest(rest) {
            UrlClass::HttpUrl(format!("http://{rest}"))
        } else {
            UrlClass::ForbiddenScheme
        };
    }

    // Any other `scheme://...` is strictly rejected.
    if target.contains("://") {
        return UrlClass::ForbiddenScheme;
    }

    // Reject single-colon schemes like `javascript:...`, `data:...`, `mailto:...`, `about:...`, `file:...`
    if let Some(colon_idx) = target.find(':') {
        let before = &target[..colon_idx];
        let after = &target[colon_idx + 1..];
        let after_port_end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let port_part = &after[..after_port_end];
        let is_host_port = !port_part.is_empty()
            && port_part.len() <= 5
            && port_part.bytes().all(|b| b.is_ascii_digit())
            && port_part.parse::<u16>().is_ok()
            && is_domain_host(before);

        if is_host_port {
            return UrlClass::HttpUrl(format!("https://{target}"));
        }

        let looks_like_scheme = !before.is_empty()
            && before.as_bytes()[0].is_ascii_alphabetic()
            && before
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        if looks_like_scheme {
            return UrlClass::ForbiddenScheme;
        }
    }

    // Bare domain with optional path/query/fragment (e.g., "example.com", "github.com/rust-lang")
    let host_end = target.find(['/', '?', '#']).unwrap_or(target.len());
    let host = &target[..host_end];
    if is_domain_host(host) && (host != target || !looks_like_file(host)) {
        return UrlClass::HttpUrl(format!("https://{target}"));
    }

    UrlClass::NotUrl
}

/// "resim.jpg", "notlar.md": uzantisi alan adi uzantisina benzese de dosyadir.
fn looks_like_file(host: &str) -> bool {
    let low = host.to_ascii_lowercase();
    !low.starts_with("www.")
        && low.rsplit('.').next().is_some_and(|ext| {
            matches!(
                ext,
                "zip" | "rar" | "gz" | "mov" | "avi" | "mkv" | "wav" | "jpg" | "jpeg" | "png" | "gif" | "svg"
                    | "bmp" | "webp" | "doc" | "xls" | "ppt" | "rtf" | "odt" | "md" | "log" | "htm" | "html"
                    | "css" | "js" | "ts" | "py" | "rs" | "sh" | "java" | "xml" | "sql" | "bak" | "psd" | "iso"
            )
        })
}

fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() < prefix.len() || !s.is_char_boundary(prefix.len()) {
        return None;
    }
    if s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn is_valid_url_rest(rest: &str) -> bool {
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return false;
    }
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..auth_end];
    if auth.is_empty() {
        return false;
    }
    let host = match auth.rfind(':') {
        Some(idx) => {
            let port = &auth[idx + 1..];
            if port.is_empty()
                || port.len() > 5
                || !port.bytes().all(|b| b.is_ascii_digit())
                || port.parse::<u16>().is_err()
            {
                return false;
            }
            &auth[..idx]
        }
        None => auth,
    };
    host.eq_ignore_ascii_case("localhost") || is_domain_host(host) || is_ipv4(host)
}

fn is_ipv4(host: &str) -> bool {
    let mut count = 0;
    for part in host.split('.') {
        if part.is_empty() || part.parse::<u8>().is_err() {
            return false;
        }
        count += 1;
    }
    count == 4
}

fn is_domain_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || !host.contains('.') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        let bytes = label.as_bytes();
        if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
            return false;
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        {
            return false;
        }
    }
    let tld = labels[labels.len() - 1];
    if tld.len() < 2 || !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    // Avoid mistaking executable/document filenames like "notepad.exe" for bare web domains.
    let tld_lower = tld.to_ascii_lowercase();
    let is_common_file_ext = matches!(
        tld_lower.as_str(),
        "exe"
            | "bat"
            | "cmd"
            | "msi"
            | "dll"
            | "lnk"
            | "txt"
            | "pdf"
            | "docx"
            | "xlsx"
            | "pptx"
            | "csv"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "ini"
            | "cfg"
            | "sldprt"
            | "sldasm"
            | "slddrw"
            | "stl"
            | "step"
            | "dwg"
            | "dxf"
            | "webm"
            | "flac"
            | "epub"
            | "cpp"
            | "tar"
            | "apk"
            | "vbs"
            | "db"
    );
    !is_common_file_ext || labels[0].eq_ignore_ascii_case("www")
}

fn parse_click_named(cleaned: &str, tokens: &[Token]) -> Option<String> {
    let n = tokens.len();
    if n < 2 {
        return None;
    }

    // English: "click [on] [the] <NAME> [button|btn|link|tab|icon|item|option]"
    if tokens[0].norm == "click" {
        let mut start = 1;
        if start < n && tokens[start].norm == "on" {
            start += 1;
        }
        if start < n && tokens[start].norm == "the" {
            start += 1;
        }
        let mut end = n;
        if end > start
            && matches!(
                tokens[end - 1].norm.as_str(),
                "button" | "btn" | "link" | "tab" | "icon" | "item" | "option"
            )
        {
            end -= 1;
        }
        if start >= end {
            return None;
        }
        // "click the first link", "click Save and press enter", "click right": ad degil.
        let words = norm_slice(&tokens[start..end]);
        let quoted = unwrap_single_quoted(&cleaned[tokens[start].start..tokens[end - 1].end]).is_some();
        let ordinal = end < n && matches!(words[0], "first" | "second" | "third" | "last" | "other" | "same");
        let compound = words.len() > 1
            && words.iter().any(|w| matches!(*w, "press" | "type" | "scroll" | "click" | "wait" | "twice" | "again"));
        let vague = words.len() == 1
            && matches!(
                words[0],
                "left" | "right" | "middle" | "double" | "twice" | "again" | "once" | "anywhere" | "outside" | "now"
            );
        if !quoted && (ordinal || compound || vague) {
            return None;
        }
        let raw_name = &cleaned[tokens[start].start..tokens[end - 1].end];
        return validate_click_name(raw_name, &tokens[start..end]);
    }

    // Turkish: "<NAME> (düğmesine|düğmeye|butonuna|butona|linkine|bağlantısına|seçeneğine|öğesine|sekmesine|tuşuna) (tıkla|bas)"
    if matches!(tokens[n - 1].norm.as_str(), "tikla" | "bas") {
        if n >= 3
            && matches!(
                tokens[n - 2].norm.as_str(),
                "dugmesine"
                    | "dugmeye"
                    | "butonuna"
                    | "butona"
                    | "linkine"
                    | "baglantisina"
                    | "secenegine"
                    | "ogesine"
                    | "sekmesine"
                    | "tusuna"
            )
        {
            // "tusuna bas" is a keyboard key press, not a named UI button click.
            if tokens[n - 2].norm == "tusuna" && tokens[n - 1].norm == "bas" {
                return None;
            }
            let raw_name = &cleaned[tokens[0].start..tokens[n - 3].end];
            // "bu düğmeye", "ilk butona", "sağdaki Kaydet düğmesine": isaret ya da konum, ad degil.
            let pointing = tokens[..n - 2].iter().any(|t| {
                matches!(
                    t.norm.as_str(),
                    "bu" | "su" | "o" | "sagdaki" | "soldaki" | "ustteki" | "alttaki" | "ortadaki" | "yukaridaki"
                        | "asagidaki" | "gidip" | "acip" | "yazip" | "basip" | "secip" | "inip" | "cikip" | "kaydirip"
                )
            }) || (matches!(tokens[n - 2].norm.as_str(), "dugmeye" | "butona")
                && matches!(
                    tokens[n - 3].norm.as_str(),
                    "ilk" | "ikinci" | "ucuncu" | "dorduncu" | "son" | "diger" | "mavi" | "kirmizi" | "yesil"
                        | "buyuk" | "kucuk"
                ));
            if pointing && unwrap_single_quoted(raw_name).is_none() {
                return None;
            }
            return validate_click_name(raw_name, &tokens[..n - 2]);
        }

        // Turkish quoted or apostrophe-dative target: `"Kaydet" tıkla` / `Kaydet'e tıkla`
        if tokens[n - 1].norm == "tikla" {
            let raw_head = &cleaned[tokens[0].start..tokens[n - 2].end];
            if let Some(inner) = unwrap_single_quoted(raw_head) {
                let inner = inner.trim();
                if !inner.is_empty() && inner.chars().count() <= 60 {
                    return Some(inner.to_string());
                }
                return None;
            }
            if let Some((stem, suffix)) = split_apostrophe(raw_head) {
                let suffix_norm = normalize_tr(suffix);
                if matches!(suffix_norm.as_str(), "e" | "a" | "ye" | "ya") {
                    let stem_clean = unwrap_single_quoted(stem).unwrap_or(stem).trim();
                    let stem_toks = tokenize(stem_clean);
                    // "on iki'ye tıkla": adi degil numarasi soylenmis.
                    if stem_toks.iter().all(|t| {
                        parse_cardinal_word(&t.norm).is_some()
                            || matches!(
                                t.norm.as_str(),
                                "yirmi" | "otuz" | "kirk" | "elli" | "altmis" | "yetmis" | "seksen" | "doksan" | "yuz"
                            )
                    }) {
                        return None;
                    }
                    return validate_click_name(stem_clean, &stem_toks);
                }
            }
        }
    }

    None
}

fn validate_click_name(raw: &str, toks: &[Token]) -> Option<String> {
    let name = is_valid_phrase_name(raw, 5, 60)?;
    if toks.len() == 1
        && matches!(
            toks[0].norm.as_str(),
            "here"
                | "there"
                | "it"
                | "this"
                | "that"
                | "buraya"
                | "oraya"
                | "suraya"
                | "buna"
                | "ona"
                | "suna"
                | "sag"
                | "sol"
                | "cift"
                | "orta"
                | "tekrar"
                | "bir"
                | "iki"
        )
    {
        return None;
    }
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "komut_test_{label}_{}_{nanos}_{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scrolling_turkish_and_english() {
        let mut p = Parser::new();
        assert_eq!(
            p.parse("aşağı kaydır", 100),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("yukarı çık", 200),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: -5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("aşağı in", 300),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("scroll down once", 350),
            Parsed::Actions(vec![Action::Scroll { dx: 0, dy: 5, at: None }])
        );
        for m in ["önce çık", "önce aşağı", "2 çık", "5 in", "a bit in", "right-click on", "doubleclick on", "parca.sldprt aç", "cizim.dwg aç"] {
            assert_eq!(p.parse(m, 360), Parsed::NotInstant, "{m}");
        }
        assert_eq!(
            p.parse("sağa kaydır", 400),
            Parsed::Actions(vec![Action::Scroll {
                dx: 5,
                dy: 0,
                at: None
            }])
        );
        assert_eq!(
            p.parse("sola kaydır", 500),
            Parsed::Actions(vec![Action::Scroll {
                dx: -5,
                dy: 0,
                at: None
            }])
        );
        assert_eq!(
            p.parse("biraz aşağı", 600),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 2,
                at: None
            }])
        );
        assert_eq!(
            p.parse("çok aşağı", 700),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 15,
                at: None
            }])
        );
        assert_eq!(
            p.parse("5 kez aşağı kaydır", 800),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 25,
                at: None
            }])
        );
        assert_eq!(
            p.parse("üç kez yukarı çık", 900),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: -15,
                at: None
            }])
        );
        assert_eq!(
            p.parse("on kez sağa kaydır", 1000),
            Parsed::Actions(vec![Action::Scroll {
                dx: 50,
                dy: 0,
                at: None
            }])
        );
        assert_eq!(
            p.parse("scroll down", 1100),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("scroll up a little", 1200),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: -2,
                at: None
            }])
        );
        assert_eq!(
            p.parse("scroll left a lot", 1300),
            Parsed::Actions(vec![Action::Scroll {
                dx: -15,
                dy: 0,
                at: None
            }])
        );
        assert_eq!(
            p.parse("scroll down five times", 1400),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 25,
                at: None
            }])
        );
        assert_eq!(
            p.parse("scroll right twice", 1500),
            Parsed::Actions(vec![Action::Scroll {
                dx: 10,
                dy: 0,
                at: None
            }])
        );
    }

    #[test]
    fn navigation_tabs_zoom_editing_and_windows() {
        let mut p = Parser::new();
        let cases = [
            ("en üste git", "ctrl+home"),
            ("en alta git", "ctrl+end"),
            ("go to top", "ctrl+home"),
            ("scroll to bottom", "ctrl+end"),
            ("sayfa aşağı", "pagedown"),
            ("sayfa yukarı", "pageup"),
            ("page down", "pagedown"),
            ("page up", "pageup"),
            ("sonraki sekme", "ctrl+tab"),
            ("önceki sekme", "ctrl+shift+tab"),
            ("next tab", "ctrl+tab"),
            ("previous tab", "ctrl+shift+tab"),
            ("yeni sekme", "ctrl+t"),
            ("new tab", "ctrl+t"),
            ("sekmeyi kapat", "ctrl+w"),
            ("close tab", "ctrl+w"),
            ("kapatılan sekmeyi aç", "ctrl+shift+t"),
            ("reopen closed tab", "ctrl+shift+t"),
            ("geri git", "alt+left"),
            ("ileri git", "alt+right"),
            ("go back", "alt+left"),
            ("go forward", "alt+right"),
            ("yenile", "f5"),
            ("refresh", "f5"),
            ("yakınlaştır", "ctrl+plus"),
            ("uzaklaştır", "ctrl+minus"),
            ("normal boyut", "ctrl+0"),
            ("zoom in", "ctrl+plus"),
            ("zoom out", "ctrl+minus"),
            ("reset zoom", "ctrl+0"),
            ("kaydet", "ctrl+s"),
            ("kopyala", "ctrl+c"),
            ("yapıştır", "ctrl+v"),
            ("kes", "ctrl+x"),
            ("geri al", "ctrl+z"),
            ("yinele", "ctrl+y"),
            ("tümünü seç", "ctrl+a"),
            ("bul", "ctrl+f"),
            ("save", "ctrl+s"),
            ("copy", "ctrl+c"),
            ("paste", "ctrl+v"),
            ("cut", "ctrl+x"),
            ("undo", "ctrl+z"),
            ("redo", "ctrl+y"),
            ("select all", "ctrl+a"),
            ("find", "ctrl+f"),
            ("pencereyi küçült", "win+down"),
            ("pencereyi büyüt", "win+up"),
            ("minimise window", "win+down"),
            ("maximise window", "win+up"),
            ("masaüstünü göster", "win+d"),
            ("show desktop", "win+d"),
            ("pencere değiştir", "alt+tab"),
            ("switch window", "alt+tab"),
        ];

        for (i, (input, expected_combo)) in cases.iter().enumerate() {
            assert_eq!(
                p.parse(input, (i as u64) * 100),
                Parsed::Actions(vec![Action::Key {
                    combo: (*expected_combo).to_string()
                }]),
                "failed for input: {input}"
            );
        }
    }

    #[test]
    fn turkish_dotted_and_dotless_i_case_handling() {
        let mut p = Parser::new();
        assert_eq!(p.parse("İPTAL", 100), Parsed::Stop);
        assert_eq!(p.parse("IPTAL", 200), Parsed::Stop);
        assert_eq!(p.parse("ıptal", 300), Parsed::Stop);
        assert_eq!(
            p.parse("İLERİ GİT", 400),
            Parsed::Actions(vec![Action::Key {
                combo: "alt+right".to_string()
            }])
        );
        assert_eq!(
            p.parse("AŞAĞI KAYDIR", 500),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("YAPIŞTIR", 600),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+v".to_string()
            }])
        );
        assert_eq!(
            p.parse("TÜMÜNÜ SEÇ", 700),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+a".to_string()
            }])
        );
        assert_eq!(p.parse("NUMARALARI GÖSTER", 800), Parsed::ShowNumbers);
        assert_eq!(p.parse("NUMARALARI GİZLE", 900), Parsed::HideNumbers);
        assert_eq!(
            p.parse("I\u{0307}leri git", 1000),
            Parsed::Actions(vec![Action::Key {
                combo: "alt+right".to_string()
            }])
        );
        // Preserves original Turkish İ/ı casing in payloads
        assert_eq!(
            p.parse("yaz: İstanbul'da Işık", 1100),
            Parsed::Actions(vec![Action::Type {
                text: "İstanbul'da Işık".to_string()
            }])
        );
        assert_eq!(
            p.parse("İptal Et düğmesine tıkla", 1200),
            Parsed::ClickNamed("İptal Et".to_string())
        );
    }

    #[test]
    fn explicit_keys_and_clicks_with_apostrophes() {
        let mut p = Parser::new();
        assert_eq!(
            p.parse("enter'a bas", 100),
            Parsed::Actions(vec![Action::Key {
                combo: "enter".to_string()
            }])
        );
        assert_eq!(
            p.parse("esc", 200),
            Parsed::Actions(vec![Action::Key {
                combo: "esc".to_string()
            }])
        );
        assert_eq!(
            p.parse("ctrl+s bas", 300),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+s".to_string()
            }])
        );
        assert_eq!(
            p.parse("press ctrl s", 400),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+s".to_string()
            }])
        );
        assert_eq!(
            p.parse("press ctrl shift t", 500),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+shift+t".to_string()
            }])
        );

        // Turkish suffix apostrophes on numbers
        assert_eq!(
            p.parse("2'ye tıkla", 600),
            Parsed::Actions(vec![Action::ClickElement {
                no: 2,
                button: Button::Left,
                count: 1
            }])
        );
        assert_eq!(
            p.parse("2\u{2019}ye bas", 700),
            Parsed::Actions(vec![Action::ClickElement {
                no: 2,
                button: Button::Left,
                count: 1
            }])
        );
        assert_eq!(
            p.parse("3'e tıkla", 800),
            Parsed::Actions(vec![Action::ClickElement {
                no: 3,
                button: Button::Left,
                count: 1
            }])
        );
        assert_eq!(
            p.parse("10'a tıkla", 900),
            Parsed::Actions(vec![Action::ClickElement {
                no: 10,
                button: Button::Left,
                count: 1
            }])
        );
        assert_eq!(
            p.parse("click 2", 1000),
            Parsed::Actions(vec![Action::ClickElement {
                no: 2,
                button: Button::Left,
                count: 1
            }])
        );
        assert_eq!(
            p.parse("sağ tıkla 3", 1100),
            Parsed::Actions(vec![Action::ClickElement {
                no: 3,
                button: Button::Right,
                count: 1
            }])
        );
        assert_eq!(
            p.parse("çift tıkla 4", 1200),
            Parsed::Actions(vec![Action::ClickElement {
                no: 4,
                button: Button::Left,
                count: 2
            }])
        );
        assert_eq!(
            p.parse("double click 4", 1300),
            Parsed::Actions(vec![Action::ClickElement {
                no: 4,
                button: Button::Left,
                count: 2
            }])
        );

        // Named clicks
        assert_eq!(
            p.parse("Kaydet düğmesine tıkla", 1400),
            Parsed::ClickNamed("Kaydet".to_string())
        );
        assert_eq!(
            p.parse("click Save", 1500),
            Parsed::ClickNamed("Save".to_string())
        );
        assert_eq!(
            p.parse("click the Save button", 1600),
            Parsed::ClickNamed("Save".to_string())
        );
    }

    #[test]
    fn type_as_a_noun_goes_to_model() {
        for s in [
            "type c kablo ne işe yarar",
            "Type C",
            "type c'nin farkı ne?",
            "type-c",
            "Type-C kablo ne işe yarar?",
            "type-c şarj aleti öner",
            "type hatası nedir?",
            "type script ne demek",
            "type 2 diyabet NEDİR",
        ] {
            assert_eq!(Parser::new().parse(s, 0), Parsed::NotInstant, "{s}");
        }
        for (s, t) in [
            ("type hello", "hello"),
            ("type cat", "cat"),
            ("type ç", "ç"),
            ("type c++ code", "c++ code"),
            ("type C:\\Users", "C:\\Users"),
            ("type nedir", "nedir"),
            ("type how are you?", "how are you?"),
            ("type nasılsın", "nasılsın"),
            ("type: c kablo nedir", "c kablo nedir"),
        ] {
            assert_eq!(Parser::new().parse(s, 0), Parsed::Actions(vec![Action::Type { text: t.into() }]), "{s}");
        }
    }

    #[test]
    fn type_open_fillers_and_stop() {
        let mut p = Parser::new();
        assert_eq!(
            p.parse("yaz: Merhaba, Dünya!", 100),
            Parsed::Actions(vec![Action::Type {
                text: "Merhaba, Dünya!".to_string()
            }])
        );
        assert_eq!(
            p.parse("\"Merhaba Dünya\" yaz", 200),
            Parsed::Actions(vec![Action::Type {
                text: "Merhaba Dünya".to_string()
            }])
        );
        assert_eq!(
            p.parse("type Hello, World! please.", 300),
            Parsed::Actions(vec![Action::Type {
                text: "Hello, World! please.".to_string()
            }])
        );
        assert_eq!(
            p.parse("Chrome aç", 400),
            Parsed::Actions(vec![Action::OpenApp {
                name: "Chrome".to_string()
            }])
        );
        assert_eq!(
            p.parse("open VS Code", 500),
            Parsed::Actions(vec![Action::OpenApp {
                name: "VS Code".to_string()
            }])
        );
        assert_eq!(
            p.parse("example.com aç", 600),
            Parsed::Actions(vec![Action::OpenUrl {
                url: "https://example.com".to_string()
            }])
        );
        assert_eq!(
            p.parse("open https://Example.com/Path?Q=1", 700),
            Parsed::Actions(vec![Action::OpenUrl {
                url: "https://Example.com/Path?Q=1".to_string()
            }])
        );
        assert_eq!(
            p.parse("open http://example.org/test", 800),
            Parsed::Actions(vec![Action::OpenUrl {
                url: "http://example.org/test".to_string()
            }])
        );
        assert_eq!(
            p.parse("sayaç aç", 900),
            Parsed::Actions(vec![Action::OpenApp {
                name: "sayaç".to_string()
            }])
        );

        // Polite fillers and trailing punctuation
        assert_eq!(
            p.parse("lütfen, aşağı kaydır!", 1000),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("scroll down, please.", 1100),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("hadi bi yenile lütfen...", 1200),
            Parsed::Actions(vec![Action::Key {
                combo: "f5".to_string()
            }])
        );
        assert_eq!(
            p.parse("bi Chrome aç!", 1300),
            Parsed::Actions(vec![Action::OpenApp {
                name: "Chrome".to_string()
            }])
        );

        // Repeated stop
        assert_eq!(p.parse("dur dur dur", 1400), Parsed::Stop);
        assert_eq!(p.parse("stop, stop!", 1500), Parsed::Stop);
        assert_eq!(p.parse("show numbers", 1600), Parsed::ShowNumbers);
        assert_eq!(p.parse("hide numbers", 1700), Parsed::HideNumbers);
    }

    #[test]
    fn negatives_and_length_limits() {
        let mut p = Parser::new();
        let negatives = [
            "",
            "   ",
            "lütfen",
            "kapat",
            "2",
            "aç",
            "open",
            "ağaç",
            "ilaç",
            "sayaç",
            "amaç",
            "Merhaba yaz",
            "\"a\" ve \"b\" yaz",
            "aşağı kaydır ve sonra Ahmet'e yaz",
            "scroll down and then click Save",
            "open ftp://example.com",
            "open file:///etc/passwd",
            "open javascript:alert(1)",
            "javascript:alert(1) aç",
            "open data:text/html,hi",
            "open mailto:test@example.com",
            "open chrome://settings",
            "tıkla",
            "click",
            "sağ tıkla",
            "click here",
            "click the button",
            "0'a tıkla",
            "0 kez aşağı kaydır",
            "yukarı in",
            "in",
            "çık",
            "save workflow",
            "akışını kaydet",
        ];

        for (i, input) in negatives.iter().enumerate() {
            assert_eq!(
                p.parse(input, (i as u64) * 100),
                Parsed::NotInstant,
                "expected NotInstant for: {input}"
            );
        }

        // Utterances over 300 chars are NotInstant unless explicit type (up to 2000 chars)
        let long_non_type = format!("open {}", "a".repeat(300));
        assert_eq!(p.parse(&long_non_type, 5000), Parsed::NotInstant);

        let long_type_ok = format!("yaz: {}", "x".repeat(1500));
        assert_eq!(
            p.parse(&long_type_ok, 5100),
            Parsed::Actions(vec![Action::Type {
                text: "x".repeat(1500)
            }])
        );

        let long_type_too_big = format!("yaz: {}", "x".repeat(2000));
        assert_eq!(p.parse(&long_type_too_big, 5200), Parsed::NotInstant);
    }

    #[test]
    fn repeat_timing_and_non_repeatable_actions() {
        let mut p = Parser::new();
        // Nothing to repeat initially
        assert_eq!(p.parse("tekrar", 1000), Parsed::NotInstant);
        assert_eq!(p.parse("biraz daha", 1000), Parsed::NotInstant);

        // Scroll repeats within 15000 ms
        assert_eq!(
            p.parse("aşağı kaydır", 1000),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("tekrar", 16_000),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        // Half-step repeat: 5 -> 2 -> 1 -> 1
        assert_eq!(
            p.parse("biraz daha", 20_000),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 2,
                at: None
            }])
        );
        assert_eq!(
            p.parse("a little more", 25_000),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 1,
                at: None
            }])
        );
        assert_eq!(
            p.parse("biraz daha", 26_000),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 1,
                at: None
            }])
        );
        // Expired after 15000 ms
        assert_eq!(p.parse("again", 41_001), Parsed::NotInstant);

        // Zoom and keys repeat with tekrar/bir daha, but NOT with biraz daha
        assert_eq!(
            p.parse("yakınlaştır", 50_000),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+plus".to_string()
            }])
        );
        assert_eq!(
            p.parse("bir daha", 55_000),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+plus".to_string()
            }])
        );
        assert_eq!(p.parse("biraz daha", 56_000), Parsed::NotInstant);

        // Never repeat clicks, typing, opening or closing (and they clear previous repeatable)
        assert_eq!(
            p.parse("aşağı kaydır", 60_000),
            Parsed::Actions(vec![Action::Scroll {
                dx: 0,
                dy: 5,
                at: None
            }])
        );
        assert_eq!(
            p.parse("2'ye tıkla", 61_000),
            Parsed::Actions(vec![Action::ClickElement {
                no: 2,
                button: Button::Left,
                count: 1
            }])
        );
        assert_eq!(p.parse("tekrar", 62_000), Parsed::NotInstant);

        assert_eq!(
            p.parse("type hi", 63_000),
            Parsed::Actions(vec![Action::Type {
                text: "hi".to_string()
            }])
        );
        assert_eq!(p.parse("again", 64_000), Parsed::NotInstant);

        assert_eq!(
            p.parse("Chrome aç", 65_000),
            Parsed::Actions(vec![Action::OpenApp {
                name: "Chrome".to_string()
            }])
        );
        assert_eq!(p.parse("tekrar", 66_000), Parsed::NotInstant);

        assert_eq!(
            p.parse("sekmeyi kapat", 67_000),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+w".to_string()
            }])
        );
        assert_eq!(p.parse("tekrar", 68_000), Parsed::NotInstant);

        assert_eq!(
            p.parse("yeni sekme", 69_000),
            Parsed::Actions(vec![Action::Key {
                combo: "ctrl+t".to_string()
            }])
        );
        assert_eq!(p.parse("again", 70_000), Parsed::NotInstant);
    }

    #[test]
    fn workflow_commands_and_file_roundtrip_and_corruption() {
        let mut p = Parser::new();
        assert_eq!(
            p.parse("Sabah Rutini akışını kaydet", 100),
            Parsed::SaveWorkflow("Sabah Rutini".to_string())
        );
        assert_eq!(
            p.parse("save workflow Morning Setup", 200),
            Parsed::SaveWorkflow("Morning Setup".to_string())
        );
        assert_eq!(
            p.parse("Sabah Rutini akışını çalıştır", 300),
            Parsed::RunWorkflow("Sabah Rutini".to_string())
        );
        assert_eq!(
            p.parse("run workflow Morning Setup", 400),
            Parsed::RunWorkflow("Morning Setup".to_string())
        );
        assert_eq!(p.parse("akışları listele", 500), Parsed::ListWorkflows);
        assert_eq!(p.parse("list workflows", 600), Parsed::ListWorkflows);

        let dir = unique_temp_dir("workflows");
        let file_path = dir.join("workflows.json");

        // Missing file loads empty
        let mut wf = Workflows::load(&file_path).unwrap();
        assert!(wf.names().is_empty());
        assert!(wf.get("Sabah").is_none());

        let actions = vec![
            Action::OpenUrl {
                url: "https://example.com".to_string(),
            },
            Action::Scroll {
                dx: 0,
                dy: 5,
                at: None,
            },
        ];
        wf.save("Sabah", actions.clone()).unwrap();

        // Validation limits: max 60 chars, max 50 actions
        let name_60 = "ş".repeat(60);
        assert!(wf.save(&name_60, vec![]).is_ok());
        let name_61 = "ş".repeat(61);
        assert!(wf.save(&name_61, vec![]).is_err());
        let too_many_actions = vec![
            Action::Key {
                combo: "f5".to_string()
            };
            51
        ];
        assert!(wf.save("TooMany", too_many_actions).is_err());

        // Reload round trip
        let reloaded = Workflows::load(&file_path).unwrap();
        assert_eq!(reloaded.get("Sabah"), Some(actions.as_slice()));
        assert_eq!(reloaded.names(), vec!["Sabah".to_string(), name_60]);

        // Corrupt file returns Err and is never overwritten
        let corrupt_path = dir.join("corrupt.json");
        let corrupt_contents = "{not valid json!!!";
        fs::write(&corrupt_path, corrupt_contents).unwrap();
        let err = Workflows::load(&corrupt_path);
        assert!(err.is_err());
        assert_eq!(fs::read_to_string(&corrupt_path).unwrap(), corrupt_contents);

        let _ = fs::remove_dir_all(&dir);
    }

    fn bir(s: &str) -> Parsed {
        Parser::new().parse(s, 1)
    }
    fn uygulama(ad: &str) -> Parsed {
        Parsed::Actions(vec![Action::OpenApp { name: ad.into() }])
    }

    #[test]
    fn numara_sanilan_sozcukler() {
        for s in ["ona tıkla", "tıkla ona", "click on", "right click on", "double click on", "on iki'ye tıkla"] {
            assert_eq!(bir(s), Parsed::NotInstant, "{s}");
        }
    }

    #[test]
    fn olcu_zaman_ve_nesne_uygulama_adi_degildir() {
        for s in [
            "sesi biraz aç", "sesi sonuna kadar aç", "sesi biraz daha aç", "yarın sabah chrome'u aç", "akşam youtube'u aç", "chrome değil opera aç", "chrome yerine opera aç",
            "evet aç", "tamam aç", "ders programını aç", "ortasına 8 mm delik aç", "youtube tarkan aç", "oyun aç", "on sekiz otuzda chrome'u aç", "acilen youtube'u aç",
        ] {
            assert_eq!(bir(s), Parsed::NotInstant, "{s}");
        }
        for (s, ad) in [("sabah aç", "sabah"), ("youtube music aç", "youtube music"), ("opera programını aç", "opera"), ("minecraft aç", "minecraft"), ("tetris'i aç", "tetris")] {
            assert_eq!(bir(s), uygulama(ad), "{s}");
        }
    }

    #[test]
    fn belirsiz_acma_modele_gider() {
        for s in [
            "dosyayı aç",
            "videoyu aç",
            "müziği aç",
            "sesi aç",
            "bunu aç",
            "yeni pencere aç",
            "tekrar aç",
            "Chrome'da yeni sekme aç",
            "Chrome kapat Spotify aç",
            "bluetooth aç",
            "open it",
            "open the first email",
            "open new window",
            "open Chrome and search cats",
            "open Paint and draw a cat",
            "rapor.pdf aç",
            "resim.jpg aç",
            "notlar.md aç",
            "open arsiv.zip",
            "192.168.1.1 aç",
        ] {
            assert_eq!(bir(s), Parsed::NotInstant, "{s}");
        }
    }

    #[test]
    fn belirtme_haliyle_uygulama_acma() {
        for (s, ad) in [
            ("Chrome'u aç", "Chrome"),
            ("WhatsApp’ı aç", "WhatsApp"),
            ("Spotify'ı aç", "Spotify"),
            ("hesap makinesini aç", "Hesap Makinesi"),
            ("not defterini aç", "Not Defteri"),
            ("Not Defteri aç", "Not Defteri"),
            ("ayarları aç", "Ayarlar"),
            ("tarayıcıyı aç", "Tarayıcı"),
            ("Chrome uygulamasını aç", "Chrome"),
            ("open the calculator", "calculator"),
            ("open File Explorer", "File Explorer"),
            ("notepad.exe aç", "notepad.exe"),
        ] {
            assert_eq!(bir(s), uygulama(ad), "{s}");
        }
        let url = |u: &str| Parsed::Actions(vec![Action::OpenUrl { url: u.into() }]);
        assert_eq!(bir("example.com'u aç"), url("https://example.com"));
        assert_eq!(bir("docs.rs/serde aç"), url("https://docs.rs/serde"));
        assert_eq!(bir("open https://docs.rs"), url("https://docs.rs"));
    }

    #[test]
    fn araya_giren_cumle_tekrari_siler() {
        let mut p = Parser::new();
        p.parse("aşağı kaydır", 1);
        assert_eq!(p.parse("Ahmet'e yazdığım mesajı özetle", 2), Parsed::NotInstant);
        assert_eq!(p.parse("tekrar", 3), Parsed::NotInstant);
    }

    #[test]
    fn buyuk_kaydirma_bolunur() {
        let Parsed::Actions(v) = bir("50 kez çok aşağı kaydır") else { panic!() };
        let adim: Vec<i32> = v
            .iter()
            .map(|a| match a {
                Action::Scroll { dy, .. } => *dy,
                a => panic!("{a:?}"),
            })
            .collect();
        assert_eq!(adim.iter().sum::<i32>(), 750);
        assert!(adim.iter().all(|d| (1..=MAX_SCROLL_STEP).contains(d)));
    }

    #[test]
    fn isaret_ve_bilesik_tiklamalar_ad_degildir() {
        for s in [
            "bu düğmeye tıkla",
            "ilk butona tıkla",
            "sağdaki Kaydet düğmesine tıkla",
            "menüye gidip Kaydet düğmesine tıkla",
            "click the first link",
            "click OK and press enter",
            "click right",
            "click again",
            "click anywhere",
            "return",
            "silme tuşuna bas",
        ] {
            assert_eq!(bir(s), Parsed::NotInstant, "{s}");
        }
        assert_eq!(bir("click Save and Close"), Parsed::ClickNamed("Save and Close".into()));
        assert_eq!(bir("click the Next button"), Parsed::ClickNamed("Next".into()));
        assert_eq!(bir("Ahmet'e tıkla"), Parsed::ClickNamed("Ahmet".into()));
        assert_eq!(bir("\"bu\" düğmesine tıkla"), Parsed::ClickNamed("bu".into()));
    }

    #[test]
    fn adsiz_akis_ve_durdurma() {
        for s in ["bu akışı kaydet", "iş akışını çalıştır", "run workflow again", "save workflow as"] {
            assert_eq!(bir(s), Parsed::NotInstant, "{s}");
        }
        for s in ["hemen dur", "dur artık", "stop it", "stop now", "durun"] {
            assert_eq!(bir(s), Parsed::Stop, "{s}");
        }
        assert_eq!(bir("hemen"), Parsed::NotInstant);
    }

    #[test]
    fn benzer_adli_akista_tahmin_yok() {
        let adim = |ms| vec![Action::Wait { ms }];
        let w = |adlar: &[(&str, u32)]| Workflows {
            path: PathBuf::new(),
            items: adlar.iter().map(|(a, ms)| (a.to_string(), adim(*ms))).collect(),
        };
        assert_eq!(w(&[("Sabah", 1)]).get("SABAH"), Some(adim(1).as_slice()));
        let iki = w(&[("Sabah", 1), ("sabah", 2)]);
        assert_eq!(iki.get("SABAH"), None);
        assert_eq!(iki.get("sabah"), Some(adim(2).as_slice()));
    }

    /// Butce 1 ms; olcum: cargo test --release -p komut -- --ignored --nocapture
    #[test]
    #[ignore = "sure olcumu: yalniz --release ile"]
    fn sure_500_karakter() {
        let doldur = |p: &str| p.chars().cycle().take(500).collect::<String>();
        let mut en_kotu = 0u128;
        for s in [
            doldur("aşağı kaydır ve sonra "),
            doldur("bir "),
            doldur("lütfen, "),
            doldur(", ; "),
            doldur("a'e "),
            format!("yaz: {}", doldur("ğ")),
            format!("{} aç", doldur("ü")),
            doldur("Chrome'u aç ").chars().take(299).collect(),
            doldur("bir ").chars().take(299).collect(),
            doldur("dur ").chars().take(299).collect(),
        ] {
            let mut sureler: Vec<u128> = (0..2000)
                .map(|_| {
                    let t = std::time::Instant::now();
                    std::hint::black_box(Parser::new().parse(std::hint::black_box(&s), 1));
                    t.elapsed().as_nanos()
                })
                .collect();
            sureler.sort_unstable();
            println!("{:>7} ns ortanca, {:>7} ns p99: {:.20}", sureler[1000], sureler[1980], s);
            en_kotu = en_kotu.max(sureler[1980]);
        }
        assert!(en_kotu <= 1_000_000, "{en_kotu} ns");
    }

    /// Rastgele Turkce/Unicode metinde hicbir denetim cokmemeli.
    #[test]
    fn rastgele_metin_cokmez() {
        let abc: Vec<char> = "ğĞıİşŞçöü aTR0123456789-'\u{200b}\u{301}😀\n:/.+"
            .chars()
            .collect();
        let mut s: u64 = 7;
        for _ in 0..20_000 {
            let mut t = String::new();
            for _ in 0..(s % 40) {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                t.push(abc[(s % abc.len() as u64) as usize]);
            }
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let mut p = Parser::new();
            for bicim in [
                t.clone(),
                format!("{t} aç"),
                format!("open {t}"),
                format!("{t}'ye tıkla"),
                format!("yaz: {t}"),
                format!("{t} akışını kaydet"),
            ] {
                let _ = p.parse(&bicim, 1);
            }
        }
    }
}
