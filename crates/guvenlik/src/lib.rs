use ortak::{Action, Button, Element, ElementAct, Risk, RiskContext, WindowInfo};

/// Turkish-aware text folding:
/// - Strips combining diacritical marks, zero-width characters, and non-whitespace control chars
/// - Maps Turkish dotted/dotless I (`I`, `İ`, `ı`, `i`) to `i`, and `ş/ğ/ü/ö/ç` to `s/g/u/o/c`
/// - Lowercases remaining letters
/// - Collapses runs of whitespace into a single ASCII space and trims leading/trailing whitespace
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending_space = false;

    for c in s.chars() {
        if is_combining_mark(c) || is_zero_width_or_invisible(c) {
            continue;
        }
        if c.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if c.is_control() {
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        let c = lookalike(c);
        match c {
            'I' | 'İ' | 'ı' | 'i' | 'Î' | 'î' => out.push('i'),
            'Ş' | 'ş' => out.push('s'),
            'Ğ' | 'ğ' => out.push('g'),
            'Ü' | 'ü' | 'Û' | 'û' => out.push('u'),
            'Ö' | 'ö' => out.push('o'),
            'Ç' | 'ç' => out.push('c'),
            'Â' | 'â' => out.push('a'),
            other => {
                for lc in other.to_lowercase() {
                    if !is_combining_mark(lc) && !is_zero_width_or_invisible(lc) && !lc.is_control()
                    {
                        out.push(lc);
                    }
                }
            }
        }
    }

    out
}

/// Aksanli, tam genislikli, matematik, Kiril ve Yunan benzerlerini Latin harfe indirger.
/// `ogeler` aksanlari zaten siler: burada silinmezse "régedit" denetimden kacar.
fn lookalike(c: char) -> char {
    if c.is_ascii() {
        return c;
    }
    let n = c as u32;
    let letter = |i: u32| char::from(b'a' + (i % 26) as u8);
    match n {
        0xFF01..=0xFF5E => return char::from((n - 0xFEE0) as u8),
        0x1D400..=0x1D6A3 => return letter((n - 0x1D400) % 52),
        0x1D7CE..=0x1D7FF => return char::from(b'0' + ((n - 0x1D7CE) % 10) as u8),
        0x24B6..=0x24E9 => return letter(n - 0x24B6),
        _ => {}
    }
    const MAP: &[(char, &str)] = &[
        ('a', "ÀÁÂÃÄÅàáâãäåĀāĂăĄąǍǎẠạẢảАаΑαɑ"),
        ('b', "ВΒƁ"),
        ('c', "ĆćĈĉĊċČčСсϲ"),
        ('d', "ĎďĐđԀԁḌḍ"),
        ('e', "ÈÉÊËèéêëĒēĔĕĖėĘęĚěẸẹЕеЁёΕε"),
        ('g', "ĜĝĠġĢģǦǧɡ"),
        ('h', "ĤĥĦħНΗһ"),
        ('i', "ÌÍÏìíïĨĩĪīĬĭĮįǏǐỊịІіЇїΙιɩӀӏ"),
        ('j', "ĴĵЈј"),
        ('k', "ĶķКкΚκ"),
        ('l', "ĹĺĻļĽľĿŀŁłℓ"),
        ('m', "МΜ"),
        ('n', "ÑñŃńŅņŇňΝηո"),
        ('o', "ÒÓÔÕØòóôõøŌōŎŏŐőǑǒỌọОоΟο"),
        ('p', "РрΡρ"),
        ('q', "Ԛԛ"),
        ('r', "ŔŕŖŗŘř"),
        ('s', "ŚśŜŝŠšȘșЅѕſṢṣ"),
        ('t', "ŢţŤťŦŧȚțТΤτ"),
        ('u', "ÙÚùúŨũŪūŬŭŮůŰűŲųǓǔỤụυ"),
        ('v', "Ѵѵν"),
        ('w', "ŴŵԜԝ"),
        ('x', "ХхΧχ"),
        ('y', "ÝýÿŶŷŸУуΥ"),
        ('z', "ŹźŻżŽžΖ"),
    ];
    MAP.iter()
        .find(|(_, set)| set.contains(c))
        .map_or(c, |(latin, _)| *latin)
}

/// Deterministic risk gate for Windows desktop agent actions.
/// Severity precedence: `Block > Confirm > Allow`.
pub fn assess(action: &Action, ctx: &RiskContext) -> Risk {
    match karar(action, ctx) {
        Karar::Serbest => Risk::Allow,
        Karar::Siradan(s) | Karar::Sor(s) => Risk::Confirm(s),
        Karar::Engel(s) => Risk::Block(s),
    }
}

/// `assess` onay istediyse: kullanici "tekrar sorma" dediyse bu is sorulmadan gecebilir mi?
/// `neden` sorulan nedendir; baska yerden gelen ya da taninmayan neden siradan sayilmaz.
pub fn siradan(action: &Action, ctx: &RiskContext, neden: &str) -> bool {
    matches!(karar(action, ctx), Karar::Siradan(n) if n == neden)
}

/// Agirlik sirasiyla. Emin olunmayan her sey `Sor`dur; `Siradan` tiklama, yazma, kisayol, pencere ve uygulama
/// acip kapatma gibi olagan islerdir: "onaysiz calis" acikken sorulmaz, kapaliyken yine sorulur.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Karar {
    Serbest,
    Siradan(String),
    Sor(String),
    Engel(String),
}

const BANKA_NEDENI: &str = "Bankacılık veya ödeme penceresinde işlem onay gerektirir";

fn karar(action: &Action, ctx: &RiskContext) -> Karar {
    let mut risk = assess_window_block(action, ctx.window);

    let action_risk = match action {
        Action::Wait { .. } | Action::FocusWindow { .. } | Action::Scroll { .. } => Karar::Serbest,
        Action::ClickElement { button, count, .. } => assess_click(ctx, *button, *count, false),
        Action::ClickPoint { button, count, .. } => assess_click(ctx, *button, *count, true),
        Action::SetText { text, .. } => assess_text_input(text, ctx, false),
        Action::Type { text } => assess_text_input(text, ctx, true),
        Action::Key { combo } => assess_key(combo, ctx),
        Action::Drag { .. } => assess_drag(ctx),
        Action::OpenApp { name } => assess_open_app(name),
        Action::OpenUrl { url } => assess_url(url),
    };
    risk = combine(risk, action_risk);

    let commits = match action {
        // Banka sayfasindan baska sekmeye gecmek islem degildir.
        Action::ClickElement { .. } | Action::ClickPoint { .. } => {
            !matches!(ctx.element, Some(e) if fold(&e.role) == "tab")
        }
        Action::Type { .. } | Action::SetText { .. } | Action::Drag { .. } => true,
        Action::Key { combo } => {
            let p = parse_combo(combo);
            // Yapistirmak ve rakamlara tek tek basmak da yazmaktir.
            matches!(p.key.as_str(), "enter" | "space")
                || p.ctrl && p.key == "v"
                || !p.ctrl && !p.alt && !p.win && p.key.chars().count() == 1
        }
        _ => false,
    };
    if ctx.window.is_some_and(is_banking_or_checkout_window) {
        // Banka nedeni obur nedenin arkasinda kaybolmasin; siradan is de burada siradan degildir.
        risk = match risk {
            Karar::Sor(s) | Karar::Siradan(s) => Karar::Sor(format!("{BANKA_NEDENI}; ayrıca: {s}")),
            Karar::Serbest if commits => Karar::Sor(BANKA_NEDENI.into()),
            r => r,
        };
    }

    risk
}

/// En agir karar; esitlikte ilki.
fn combine(current: Karar, next: Karar) -> Karar {
    if next.agirlik() > current.agirlik() {
        next
    } else {
        current
    }
}

impl Karar {
    fn agirlik(&self) -> u8 {
        match self {
            Karar::Serbest => 0,
            Karar::Siradan(_) => 1,
            Karar::Sor(_) => 2,
            Karar::Engel(_) => 3,
        }
    }
}

fn is_combining_mark(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}

fn is_zero_width_or_invisible(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x034F
            | 0x061C
            | 0x180E
            | 0x115F..=0x1160
            | 0x180B..=0x180D
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x2800
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFFC
            | 0xE0000..=0xE01EF
    )
}

fn tokenize(folded: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for c in folded.chars() {
        if c.is_alphanumeric() {
            current.push(c);
        } else if matches!(c, '\'' | '’' | '‘') {
            // Strip apostrophes inside words so "don't" -> "dont"
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    // "S i l", "D.e.l.e.t.e": harf harf yazilmis ad tek kelimedir.
    if tokens.len() >= 3 && tokens.iter().all(|t| t.chars().count() == 1) {
        return vec![tokens.concat()];
    }
    tokens
}

fn has_token(tokens: &[String], word: &str) -> bool {
    tokens.iter().any(|t| t == word)
}

fn has_any_token(tokens: &[String], words: &[&str]) -> bool {
    tokens.iter().any(|t| words.contains(&t.as_str()))
}

fn has_phrase(tokens: &[String], phrase: &[&str]) -> bool {
    if phrase.is_empty() || tokens.len() < phrase.len() {
        return false;
    }
    tokens
        .windows(phrase.len())
        .any(|w| w.iter().zip(phrase.iter()).all(|(a, b)| a == b))
}

fn exe_stem(exe: &str) -> String {
    let trimmed = exe.trim();
    let base = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    let folded = fold(base);
    folded.strip_suffix(".exe").unwrap_or(&folded).to_string()
}

fn assess_window_block(action: &Action, window: Option<&WindowInfo>) -> Karar {
    if matches!(action, Action::FocusWindow { .. } | Action::Wait { .. }) {
        return Karar::Serbest;
    }
    let w = match window {
        Some(w) => w,
        None => return Karar::Serbest,
    };
    if w.elevated {
        return Karar::Engel("Yükseltilmiş (yönetici) pencerede işlem engellendi".into());
    }
    if let Some(reason) = blocked_window_reason(w) {
        return Karar::Engel(reason.into());
    }
    Karar::Serbest
}

pub fn is_banking_or_checkout(w: &WindowInfo) -> bool {
    is_banking_or_checkout_window(w)
}

/// Enter'in gonderdigi sohbet, e-posta ya da yapay zeka penceresi mi?
pub fn is_messaging(w: &WindowInfo) -> bool {
    is_messaging_window(w) || is_chat_or_mail_window(w)
}

/// Bilinen sohbet ve e-posta sitesinin adi. Alan adinin icinde gecen sozcuk yetmez: "whatsapp.kotu.com" degildir.
pub fn messaging_host(host: &str) -> Option<&'static str> {
    const SITELER: &[(&str, &str)] = &[
        ("web.whatsapp.com", "whatsapp"), ("mail.google.com", "gmail"), ("messages.google.com", "mesajlar"),
        ("gemini.google.com", "gemini"), ("outlook.live.com", "outlook"), ("outlook.office.com", "outlook"),
        ("outlook.office365.com", "outlook"), ("outlook.cloud.microsoft", "outlook"), ("teams.microsoft.com", "microsoft teams"),
        ("teams.live.com", "microsoft teams"), ("teams.cloud.microsoft", "microsoft teams"), ("web.telegram.org", "telegram"),
        ("discord.com", "discord"), ("slack.com", "slack"), ("messenger.com", "messenger"), ("mail.proton.me", "protonmail"),
        ("mail.yahoo.com", "yahoo mail"), ("chatgpt.com", "chatgpt"), ("claude.ai", "claude"), ("copilot.microsoft.com", "copilot"),
        ("perplexity.ai", "perplexity"), ("chat.deepseek.com", "deepseek"), ("grok.com", "grok"),
    ];
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    SITELER.iter().find(|(s, _)| h == *s || h.strip_suffix(s).is_some_and(|k| k.ends_with('.'))).map(|x| x.1)
}

/// Site adi bir banka, odeme ya da borsa hizmetine benziyor mu? Belirsizde evet: yazmamak zararsizdir.
pub fn is_banking_host(host: &str) -> bool {
    // Tek basina bir ad parcasi olmali: "ing" shopping'in, "teb" tebrik'in icinde de gecer.
    const TAM: &[&str] = &[
        "garanti", "ziraat", "teb", "ing", "papara", "param", "stripe", "wise", "revolut", "n26", "monzo", "chase",
        "citi", "santander", "burgan", "icbc", "sipay", "payu", "ininal", "tosla", "paycell", "midas", "kraken", "okx",
        "kart", "card", "pay", "odemeler",
    ];
    const ICINDE: &[&str] = &[
        "bank", "bbva", "yapikredi", "kuveytturk", "qnb", "enpara", "cepteteb", "ziraatkatilim", "vakifkatilim",
        "emlakkatilim", "albaraka", "turkiyefinans", "hayatfinans", "hsbc", "barclays", "wellsfargo", "capitalone",
        "iyzico", "paytr", "paypal", "masterpass", "bkmexpress", "checkout", "payment", "3dsecure", "binance",
        "btcturk", "paribu", "coinbase", "bybit", "icrypex", "bitexen",
    ];
    // Icinde "bank" gecen ama banka olmayan sozcukler; adin kalani yine denetlenir.
    const MASUM: &[&str] = &["databank", "powerbank", "bloodbank", "foodbank", "burbank", "embankment", "kanban"];
    host.to_ascii_lowercase().split(['.', '-']).any(|p| {
        let kalan = MASUM.iter().fold(p.to_string(), |s, m| s.replace(m, " "));
        TAM.contains(&p)
            || ICINDE.iter().any(|b| kalan.contains(b))
            || kalan.starts_with("odeme")
            || kalan.ends_with("odeme")
    })
}

pub fn is_blocked_window(w: &WindowInfo) -> bool {
    w.elevated || blocked_window_reason(w).is_some()
}

fn blocked_window_reason(w: &WindowInfo) -> Option<&'static str> {
    let stem = exe_stem(&w.exe);
    match stem.as_str() {
        "consent" => Some("UAC onay penceresinde işlem engellendi"),
        "credentialuibroker" | "credui" | "logonui" | "lockapp" | "lsass" => {
            Some("Kimlik doğrulama penceresinde işlem engellendi")
        }
        "sechealthui"
        | "windowssecurity"
        | "msascui"
        | "msascuil"
        | "mpcmdrun"
        | "msmpeng"
        | "securityhealthsystray"
        | "smartscreen" => Some("Windows Güvenliği penceresinde işlem engellendi"),
        "avp" | "avpui" | "avgui" | "avastui" | "egui" | "ekrn" | "bdagent" | "seccenter"
        | "vsserv" | "mbam" | "mbamtray" | "nortonsecurity" | "nswscsvc" | "mcuihost"
        | "mcuicnt" | "sophosui" | "sophoshealth" | "ccsvchst" | "sepui" | "fsprotection"
        | "fshoster32" | "uiwinmgr" | "wsc_proxy" | "wdcontrol" | "kaspersky" | "bitdefender"
        | "malwarebytes" | "eset" | "avast" | "avg" | "norton" | "mcafee" => {
            Some("Güvenlik yazılımı penceresinde işlem engellendi")
        }
        "keepass"
        | "keepassxc"
        | "keepass2"
        | "1password"
        | "bitwarden"
        | "lastpass"
        | "dashlane"
        | "enpass"
        | "roboform"
        | "nordpass"
        | "protonpass"
        | "keeper"
        | "keeperpasswordmanager"
        | "passbolt"
        | "buttercup"
        | "padloc" => Some("Parola yöneticisi penceresinde işlem engellendi"),
        "regedit" | "regedt32" => Some("Kayıt Defteri Düzenleyicisi penceresinde işlem engellendi"),
        "applicationframehost" => {
            let title = fold(&w.title);
            if title.contains("windows security")
                || title.contains("windows guvenligi")
                || title.contains("windows guvenlik")
            {
                Some("Windows Güvenliği penceresinde işlem engellendi")
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_terminal_exe_stem(stem: &str) -> bool {
    matches!(
        stem,
        "cmd"
            | "powershell"
            | "powershell_ise"
            | "pwsh"
            | "windowsterminal"
            | "conhost"
            | "wt"
            | "wsl"
            | "wslhost"
            | "bash"
            | "sh"
            | "zsh"
            | "fish"
            | "mintty"
            | "git-bash"
            | "python"
            | "python3"
            | "py"
            | "ipython"
            | "alacritty"
            | "wezterm"
            | "wezterm-gui"
            | "kitty"
            | "hyper"
            | "tabby"
            | "conemu"
            | "conemu64"
            | "cmder"
            | "putty"
            | "kitten"
            | "openconsole"
            | "warp"
            | "rio"
            | "mobaxterm"
            | "securecrt"
            | "xshell"
            | "ssh"
            | "telnet"
            | "nu"
            | "node"
            | "irb"
            | "ubuntu"
            | "debian"
            | "kali"
            | "wslg"
            | "pythonw"
            | "cscript"
            | "diskpart"
            | "ftp"
            | "nslookup"
    )
}

/// Yazilani Enter ile program olarak calistirabilen arama/baslatma pencereleri.
fn is_launcher_window(w: &WindowInfo) -> bool {
    matches!(
        exe_stem(&w.exe).as_str(),
        "searchhost"
            | "searchapp"
            | "searchui"
            | "startmenuexperiencehost"
            | "powertoys.powerlauncher"
            | "microsoft.cmdpal.ui"
            | "flow.launcher"
            | "wox"
    )
}

fn is_browser_window(w: &WindowInfo) -> bool {
    matches!(
        exe_stem(&w.exe).as_str(),
        "chrome" | "msedge" | "firefox" | "brave" | "opera" | "vivaldi" | "chromium" | "yandex" | "browser" | "arc"
    )
}

fn is_address_field(el: &Element) -> bool {
    has_any_token(&tokenize(&fold(&el.name)), &["adres", "address", "url"]) && is_document_or_search_field(el)
}

fn is_address_bar(ctx: &RiskContext, el: &Element) -> bool {
    ctx.window.is_some_and(is_web_window)
        && is_address_field(el)
        && has_any_token(
            &tokenize(&fold(&el.name)),
            &["arama", "arayin", "search", "bar", "cubugu", "url"],
        )
}

fn is_search_field(el: &Element) -> bool {
    let tokens = tokenize(&fold(&el.name));
    is_document_or_search_field(el)
        && has_any_token(&tokens, &["ara", "arama", "arayin", "aratin", "search", "find", "bul"])
        && !has_any_token(&tokens, &["yaz", "yazin", "type", "write", "gonder", "send"])
}

/// Tarayicinin kendi ayar sayfasi ya da bu bilgisayardaki duz bir dosya mi? `file://sunucu` kimlik gonderir, sayilmaz.
fn is_local_page(t: &str) -> bool {
    if let Some((scheme, rest)) = t.split_once(':') {
        const PAGES: &[&str] = &[
            "settings", "downloads", "history", "bookmarks", "favorites", "newtab", "extensions", "version", "preferences", "blank",
        ];
        let sayfa = rest.trim_start_matches('/').split(['/', '?', '#']).next().unwrap_or("");
        if matches!(scheme, "chrome" | "edge" | "brave" | "opera" | "vivaldi" | "about") {
            return PAGES.contains(&sayfa);
        }
    }
    let yol = percent_decode(t.strip_prefix("file:///").unwrap_or(t)).replace('/', "\\");
    is_plain_path(&yol)
}

/// `C:\klasor\rapor.pdf`: surucu harfli, parametresiz, program ya da gizli dosya olmayan yol.
fn is_plain_path(yol: &str) -> bool {
    let yol = fold(yol);
    let b = yol.as_bytes();
    let surucu = b.len() >= 3 && b[0].is_ascii_alphabetic() && &b[1..3] == b":\\";
    if !surucu || yol.contains("\\\\") || yol[2..].contains([':', '/', '"', '%', '&', '|', '<', '>', '*', '?', ';']) || yol.contains(" -") {
        return false;
    }
    const GIZLI: &[&str] = &["\\windows", "\\.", "appdata", "credential", "secret", "id_rsa", "id_ed25519", ".pem", ".key", ".pfx", ".kdbx", "wallet"];
    let son = yol.rsplit('\\').next().unwrap_or("");
    !GIZLI.iter().any(|g| yol.contains(g)) && !is_program_name(son) && assess_open_app(son) == Karar::Serbest
}

/// Adres cubuguna yazilan; http(s) disindaki her sema (javascript:, file:, C:...) onaya gider.
fn assess_address(text: &str) -> Karar {
    let t: String = fold(text).chars().filter(|c| !c.is_whitespace()).collect();
    if t.starts_with("http://") || t.starts_with("https://") {
        // Duzlestirilmis metinde benzer harfli alan adi ve buyuk harfli anahtar gorunmez olur.
        let ham: String = text.chars().filter(|c| !c.is_whitespace() && !is_zero_width_or_invisible(*c)).collect();
        return assess_url(&ham);
    }
    let Some((scheme, rest)) = t.split_once(':') else {
        return Karar::Serbest;
    };
    let scheme_like = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    // "site.com:8080" porttur, "javascript:0;..." degil.
    let port = !matches!(scheme, "javascript" | "vbscript" | "data" | "file" | "blob" | "about")
        && rest.starts_with(|c: char| c.is_ascii_digit());
    if scheme_like && !port {
        let neden = "Adres çubuğuna http/https dışı adres yazma onay gerektirir";
        // Bosluklu hali de: "x.exe -arg" bosluksuz okununca program sayilmaz.
        return if is_local_page(&t) && is_local_page(fold(text).trim()) { Karar::Siradan(neden.into()) } else { Karar::Sor(neden.into()) };
    }
    Karar::Serbest
}

fn is_terminal_window(w: &WindowInfo) -> bool {
    let stem = exe_stem(&w.exe);
    if is_terminal_exe_stem(&stem) {
        return true;
    }
    stem.is_empty() && is_run_title(w) || is_run_dialog(w)
}

fn is_run_title(w: &WindowInfo) -> bool {
    matches!(
        fold(&w.title).as_str(),
        "run" | "calistir" | "run dialog" | "calistir iletisim kutusu"
    )
}

fn is_run_dialog(w: &WindowInfo) -> bool {
    is_explorer_window(w) && is_run_title(w)
}

fn is_explorer_window(w: &WindowInfo) -> bool {
    exe_stem(&w.exe) == "explorer"
}

fn is_chat_or_mail_exe(w: &WindowInfo) -> bool {
    matches!(
        exe_stem(&w.exe).as_str(),
        "outlook"
            | "olk"
            | "hxmail"
            | "thunderbird"
            | "teams"
            | "ms-teams"
            | "slack"
            | "discord"
            | "telegram"
            | "whatsapp"
            | "signal"
            | "skype"
            | "viber"
            | "element"
            | "mailspring"
            | "emclient"
            | "mailbird"
            | "postbox"
            | "rocketchat"
            | "mattermost"
            | "zulip"
            | "hexchat"
            | "pidgin"
    )
}

fn is_chat_or_mail_window(w: &WindowInfo) -> bool {
    if is_chat_or_mail_exe(w) {
        return true;
    }

    let tokens = tokenize(&fold(&w.title));
    const CHAT_MAIL_TOKENS: &[&str] = &[
        "gmail",
        "outlook",
        "mail",
        "posta",
        "eposta",
        "inbox",
        "whatsapp",
        "telegram",
        "discord",
        "slack",
        "teams",
        "messenger",
        "signal",
        "skype",
        "sohbet",
        "chat",
        "mesaj",
        "mesajlar",
        "messages",
        "webmail",
        "thunderbird",
        "protonmail",
        "dm",
    ];
    if has_any_token(&tokens, CHAT_MAIL_TOKENS) {
        return true;
    }
    const CHAT_MAIL_PHRASES: &[&[&str]] = &[
        &["e", "posta"],
        &["gelen", "kutusu"],
        &["proton", "mail"],
        &["yahoo", "mail"],
        &["direct", "message"],
        &["direct", "messages"],
        &["yeni", "ileti"],
        &["new", "message"],
    ];
    CHAT_MAIL_PHRASES.iter().any(|p| has_phrase(&tokens, p))
}

/// Acikca sohbet, e-posta ya da yapay zeka sohbeti: gonderme burada siradandir.
/// Uygulama adina, tarayicida ise yalniz bilinen servis adina bakilir; "chat", "posta" gibi genel sozcuk yetmez.
fn is_messaging_window(w: &WindowInfo) -> bool {
    if is_chat_or_mail_exe(w)
        || matches!(
            exe_stem(&w.exe).as_str(),
            "whatsapp.root" | "messenger" | "chatgpt" | "claude" | "copilot" | "gemini" | "perplexity" | "deepseek" | "grok"
        )
    {
        return true;
    }
    if !is_web_window(w) && exe_stem(&w.exe) != "applicationframehost" {
        return false;
    }
    let tokens = tokenize(&fold(&w.title));
    has_any_token(
        &tokens,
        &[
            "gmail", "outlook", "whatsapp", "telegram", "discord", "slack", "messenger", "protonmail", "thunderbird",
            "chatgpt", "claude", "gemini", "copilot", "perplexity", "deepseek", "grok", "mesajlar",
        ],
    ) || [
        &["gelen", "kutusu"][..],
        &["proton", "mail"],
        &["yahoo", "mail"],
        &["microsoft", "teams"],
        &["direct", "messages"],
    ]
    .iter()
    .any(|p| has_phrase(&tokens, p))
}

/// `is_browser_window`dan genis: taninmayan tarayici, siradan uygulama sanilmasin.
fn is_web_window(w: &WindowInfo) -> bool {
    is_browser_window(w)
        || matches!(
            exe_stem(&w.exe).as_str(),
            "edge"
                | "opera_gx"
                | "waterfox"
                | "librewolf"
                | "zen"
                | "floorp"
                | "iexplore"
                | "tor"
                | "duckduckgo"
                | "comet"
                | "maxthon"
                | "palemoon"
                | "seamonkey"
                | "thorium"
                | "msedgewebview2"
        )
}

/// Tarayici, banka, Dosya Gezgini, terminal, Baslat, kurulum ve sistem araci olmayan uygulama.
fn is_ordinary_window(w: &WindowInfo) -> bool {
    let stem = exe_stem(&w.exe);
    let title = fold(&w.title);
    !stem.is_empty()
        && !is_web_window(w)
        && !is_banking_or_checkout_window(w)
        && !is_explorer_window(w)
        && !is_terminal_window(w)
        && !is_launcher_window(w)
        && assess_open_app(&w.exe) == Karar::Serbest
        // Uzak masaustunde arkada ne oldugu bilinmez; sistem ve magaza ekranlari kurar, kaldirir, satar.
        && !matches!(
            stem.as_str(),
            "taskmgr" | "control" | "systemsettings" | "winstore.app" | "mstsc" | "anydesk" | "teamviewer" | "rustdesk"
        )
        && !(stem == "applicationframehost" && matches!(title.as_str(), "ayarlar" | "settings" | "microsoft store"))
}

/// Gunluk pencere: siradan uygulama, tarayici, Dosya Gezgini, Ayarlar. Terminal, Calistir, Baslat, kurulum,
/// Gorev Yoneticisi, magaza ve uzak masaustu degildir.
fn is_everyday_window(w: &WindowInfo) -> bool {
    if is_banking_or_checkout_window(w) || is_terminal_window(w) {
        return false;
    }
    let ayar = match exe_stem(&w.exe).as_str() {
        "systemsettings" | "control" => true,
        "applicationframehost" => matches!(fold(&w.title).as_str(), "ayarlar" | "settings"),
        _ => false,
    };
    ayar || is_explorer_window(w) || is_web_window(w) || is_ordinary_window(w)
}

/// Basligi odeme adimini ya da "Dosyayı Sil", "Kurulumu başlat" gibi bir soruyu anlatan pencere.
fn is_risky_title(w: &WindowInfo) -> bool {
    let title = fold(&w.title);
    let tokens = tokenize(&title);
    if is_web_window(w) {
        return has_any_token(&tokens, &["sepet", "sepetim", "sepetiniz", "cart", "basket", "kasa"]);
    }
    tokens.len() <= 6 && dangerous_click_label(&title).is_some()
        || has_any_token(&tokens, &["silme", "setup", "installer", "kurulum", "uninstall"])
}

/// `dangerous_click_label`, bir de "Dosyayı Sil" gibi soru penceresindeki "Tamam": isi adi degil baslik soyler.
fn button_danger(ctx: &RiskContext, name: &str) -> Option<&'static str> {
    const TAMAM: &[&str] = &["tamam", "ok", "devam", "devam et", "continue", "uygula", "apply"];
    dangerous_click_label(name).or_else(|| {
        let soru = TAMAM.contains(&name) && ctx.window.is_some_and(|w| !is_web_window(w) && is_risky_title(w));
        soru.then_some("onaylama")
    })
}

/// Ne oldugu bilinmeyen hedef yalniz gunluk pencerede sorulmadan gecebilir.
fn unknown_target(ctx: &RiskContext, neden: &str) -> Karar {
    match ctx.window.is_some_and(|w| is_everyday_window(w) && !is_risky_title(w)) {
        true => Karar::Siradan(neden.into()),
        false => Karar::Sor(neden.into()),
    }
}

/// Mesaj penceresindeki duz gonderme dugmesi mi? Adinda taninmayan tek sozcuk bile siradanligi bozar:
/// "Ödemeyi gönder", "Send $50" ve "Sil ve gönder" mesaj gondermek degildir.
fn is_plain_send(ctx: &RiskContext, name: &str) -> bool {
    const SEND: &[&str] = &["gonder", "gonderin", "yolla", "yollayin", "send", "resend"];
    const WITH: &[&str] = &[
        "mesaj", "mesaji", "mesajini", "ileti", "iletiyi", "e", "eposta", "epostayi", "posta", "postayi", "mail",
        "maili", "message", "email", "reply", "yanit", "yaniti", "cevap", "cevabi", "prompt", "simdi", "now",
        "yeniden", "tekrar", "again", "sesli", "voice", "dugmesi", "butonu", "button", "ctrl", "alt", "enter", "s",
    ];
    let tokens = tokenize(name);
    ctx.window.is_some_and(is_messaging_window)
        && !name.contains(['$', '€', '₺', '£', '₿'])
        && has_any_token(&tokens, SEND)
        && tokens.iter().all(|t| SEND.contains(&t.as_str()) || WITH.contains(&t.as_str()))
}

fn is_banking_or_checkout_window(w: &WindowInfo) -> bool {
    let tokens = tokenize(&fold(&w.title));
    const BANK_CHECKOUT_TOKENS: &[&str] = &[
        "bank",
        "banka",
        "bankasi",
        "bankacilik",
        "bankaciligi",
        "banking",
        "ebanking",
        "netbanking",
        "internetbankaciligi",
        "isbank",
        "akbank",
        "ziraatbank",
        "garantibbva",
        "qnb",
        "teb",
        "cepteteb",
        "ingbank",
        "sekerbank",
        "odeabank",
        "fibabanka",
        "anadolubank",
        "turkiyefinans",
        "ziraatkatilim",
        "vakifkatilim",
        "halkbank",
        "vakifbank",
        "denizbank",
        "finansbank",
        "yapikredi",
        "enpara",
        "kuveytturk",
        "citibank",
        "wellsfargo",
        "barclays",
        "hsbc",
        "paypal",
        "iyzico",
        "paytr",
        "checkout",
        "odeme",
        "odemesi",
        "payment",
        "billing",
        "3dsecure",
        "havale",
        "eft",
        "iban",
        "papara",
        "binance",
        "btcturk",
        "paribu",
        "coinbase",
    ];
    if has_any_token(&tokens, BANK_CHECKOUT_TOKENS) {
        return true;
    }
    const BANK_CHECKOUT_PHRASES: &[&[&str]] = &[
        &["check", "out"],
        &["internet", "subesi"],
        &["bireysel", "subesi"],
        &["kurumsal", "subesi"],
        &["online", "banking"],
        &["garanti", "bbva"],
        &["ziraat", "bankasi"],
        &["is", "bankasi"],
        &["yapi", "kredi"],
        &["kuveyt", "turk"],
        &["wells", "fargo"],
        &["para", "transferi"],
        &["kredi", "karti"],
        &["kart", "bilgileri"],
        &["card", "details"],
        &["guvenli", "odeme"],
        &["3d", "secure"],
        &["siparis", "ozeti"],
        &["siparis", "onay"],
        &["siparisi", "tamamla"],
        &["order", "summary"],
        &["order", "confirmation"],
        &["complete", "order"],
        &["place", "order"],
        &["sepeti", "onayla"],
        &["fatura", "bilgileri"],
        &["pay", "now"],
    ];
    BANK_CHECKOUT_PHRASES.iter().any(|p| has_phrase(&tokens, p))
}

fn is_safe_unnamed_role(folded_role: &str) -> bool {
    matches!(
        folded_role,
        "document"
            | "field"
            | "text"
            | "edit"
            | "textbox"
            | "textfield"
            | "text field"
            | "textarea"
            | "input"
            | "search"
            | "searchbox"
            | "richedit"
    )
}

fn is_document_or_search_field(el: &Element) -> bool {
    let role = fold(&el.role);
    is_safe_unnamed_role(&role) || matches!(role.as_str(), "combobox" | "combo box" | "editor")
}

fn is_chat_mail_or_terminal_element(el: &Element) -> bool {
    let combined = format!("{} {}", fold(&el.role), fold(&el.name));
    let tokens = tokenize(&combined);
    const ELEMENT_TOKENS: &[&str] = &[
        "message",
        "mesaj",
        "chat",
        "sohbet",
        "reply",
        "yanit",
        "yanitla",
        "comment",
        "yorum",
        "compose",
        "ileti",
        "mail",
        "posta",
        "eposta",
        "terminal",
        "console",
        "konsol",
        "command",
        "komut",
        "shell",
        "prompt",
        "powershell",
        "bash",
        "cmd",
    ];
    if has_any_token(&tokens, ELEMENT_TOKENS) {
        return true;
    }
    has_phrase(&tokens, &["e", "posta"])
}

fn assess_click(ctx: &RiskContext, button: Button, count: u8, by_point: bool) -> Karar {
    let unknown = || unknown_target(ctx, "Bilinmeyen öğeye tıklama onay gerektirir");
    if ctx.window.is_some_and(is_terminal_window) && button != Button::Left {
        // Konsolda sag tik panoyu yapistirir; satir sonu varsa calistirir.
        return Karar::Sor("Terminal penceresinde sağ/orta tık onay gerektirir".into());
    }
    let el = match ctx.element {
        Some(el) => el,
        None => return unknown(),
    };
    let role = fold(&el.role);
    let name = fold(&el.name);
    let tokens = tokenize(&name);
    let input = is_document_or_search_field(el) && role != "text";

    // Kapsayicinin adi, noktada gercekten ne oldugunu soylemez.
    let acts_on_click = el.acts.iter().any(|a| *a != ElementAct::Focus);
    if role == "window" || (by_point && role == "group" && !acts_on_click) {
        return unknown();
    }
    if let Some(w) = ctx.window {
        if is_run_dialog(w) && !input {
            return Karar::Sor("Çalıştır penceresinde tıklama onay gerektirir".into());
        }
        if is_terminal_window(w) && has_any_token(&tokens, &["yapistir", "paste"]) {
            return Karar::Sor("Terminale yapıştırma onay gerektirir".into());
        }
        if is_launcher_window(w) && !input {
            match assess_open_app(&el.name) {
                Karar::Serbest => {}
                Karar::Siradan(s) => return Karar::Siradan(s),
                Karar::Engel(s) | Karar::Sor(s) => return Karar::Sor(s),
            }
        }
        let opens = count >= 2 || el.acts.contains(&ElementAct::Invoke);
        if opens && button == Button::Left && !input && opens_program(w, &role, &name) {
            return program_open(w, &name);
        }
    }

    // Metin alanina odaklanmak ya da sekme degistirmek adindaki isi yapmaz ("Mesaj gönder" kutusu).
    if input || matches!(role.as_str(), "tab" | "slider") {
        return Karar::Serbest;
    }
    if !tokens_or_symbol(&name) {
        // Adsiz resim listelenmez; oge tiklamasinda yalniz hedefin icindeki simge olabilir.
        if is_safe_unnamed_role(&role) || (role == "image" && !by_point) {
            return Karar::Serbest;
        }
        return unknown_target(ctx, "Adsız öğeye tıklama onay gerektirir");
    }
    // Uzun baglanti/satir metni komut degil iceriktir (haber basligi, e-posta satiri).
    // Riskli bir eylemle basliyorsa yine komuttur: "Şimdi satın al Apple iPhone 15 128 GB Siyah".
    if tokens.len() > 6 && matches!(role.as_str(), "link" | "row" | "cell" | "text" | "image") {
        let son = || {
            // Turkcede eylem sondadir: "Apple iPhone 15 128 GB Siyah Satın Al". Satirlar mesaj metnidir.
            const EMIR: &[&str] = &["satin al", "sil", "ode", "onayla", "kaldir", "iptal et"];
            let bir = tokens[tokens.len() - 1..].join(" ");
            let iki = tokens[tokens.len() - 2..].join(" ");
            let emir = EMIR.iter().find(|e| **e == bir || **e == iki)?;
            (role == "link").then(|| dangerous_click_label(emir)).flatten()
        };
        return match leading_danger(&tokens).or_else(son) {
            Some(category) => Karar::Sor(format!(
                "Riskli öğeye tıklama ({category}: '{}') onay gerektirir",
                el.name.trim()
            )),
            None => Karar::Serbest,
        };
    }
    // "Biçimlendir/Format" menusu yalniz Dosya Gezgini'nde disk bicimlendirir.
    if role == "menuitem"
        && matches!(name.as_str(), "format" | "bicimlendir")
        && !ctx.window.is_some_and(is_explorer_window)
    {
        return Karar::Serbest;
    }

    if let Some(category) = button_danger(ctx, &name) {
        let neden = format!("Riskli öğeye tıklama ({category}: '{}') onay gerektirir", el.name.trim());
        return if is_plain_send(ctx, &name) { Karar::Siradan(neden) } else { Karar::Sor(neden) };
    }

    Karar::Serbest
}

/// Okunur bir ad mi? Yalniz simge/ozel glif ("\u{E74D}", cop kutusu emojisi) ad sayilmaz.
fn tokens_or_symbol(name: &str) -> bool {
    !name.is_empty()
        && name.chars().any(|c| {
            c.is_alphanumeric() || "+-=<>/*%.,()…×÷√«»‹›".contains(c)
        })
}

const EXTS: &[&str] = &[
    ".exe", ".msi", ".msix", ".msixbundle", ".appx", ".appxbundle", ".appinstaller", ".bat", ".cmd", ".ps1",
    ".vbs", ".scr", ".hta", ".reg", ".jar", ".pif",
];
const EXPLORER_EXTS: &[&str] = &[
    ".com", ".js", ".jse", ".vbe", ".wsf", ".lnk", ".url", ".cpl", ".msc", ".inf", ".iso", ".img", ".py", ".pyw", ".wsh", ".msp",
];

fn has_ext(name: &str, list: &[&str]) -> bool {
    name.split(|c: char| c.is_whitespace() || "\"'()[],;".contains(c))
        .any(|p| list.iter().any(|e| p.len() > e.len() && p.trim_end_matches('.').ends_with(e)))
}

fn is_program_name(name: &str) -> bool {
    has_ext(name, EXTS) || has_ext(name, EXPLORER_EXTS)
}

fn is_downloads(w: &WindowInfo) -> bool {
    has_any_token(&tokenize(&fold(&w.title)), &["downloads", "indirilenler"])
}

/// Kisayolu ya da uzantisi gizli belgeyi acmak olagandir; betik, kurulum, .exe (inmis olabilir: baslik
/// alt klasorde nereden geldigini soylemez) ve "fatura.pdf.exe" gibi cift uzanti sorulur.
fn program_open(w: &WindowInfo, name: &str) -> Karar {
    let neden = "Program dosyası açma onay gerektirir".into();
    let kurulum = assess_open_app(name) != Karar::Serbest
        || has_any_token(&tokenize(name), &["setup", "install", "installer", "kurulum", "uninstall", "unins000"]);
    let uygulama = !is_downloads(w) && name.matches('.').count() == 1 && name.ends_with(".lnk");
    match is_explorer_window(w) && !is_run_title(w) && !kurulum && (uygulama || !name.contains('.')) {
        true => Karar::Siradan(neden),
        false => Karar::Sor(neden),
    }
}

fn opens_program(w: &WindowInfo, role: &str, name: &str) -> bool {
    let explorer = is_explorer_window(w);
    // Baska uygulamada satir/hucre yalniz listedir (gorev yoneticisi, kod agaci).
    if !explorer && matches!(role, "row" | "cell") {
        return false;
    }
    let hit = |list: &[&str]| has_ext(name, list);
    if hit(EXTS) {
        return true;
    }
    if !explorer || !matches!(role, "row" | "cell" | "text" | "image" | "group") {
        return false;
    }
    // Uzantilar gizliyken inen dosyanin ne oldugu adindan anlasilmaz.
    hit(EXPLORER_EXTS)
        || has_any_token(&tokenize(name), &["setup", "install", "installer", "kurulum", "uninstall"])
        || (is_downloads(w) && !name.contains('.'))
}

/// Uzun ad riskli bir eylemle mi basliyor? "Hemen", "lütfen" gibi en cok iki belirtec atlanir.
fn leading_danger(tokens: &[String]) -> Option<&'static str> {
    const LEAD: &[&str] = &["hemen", "simdi", "lutfen", "tek", "tikla", "kolayca", "guvenle", "now", "please"];
    let lead = tokens.iter().take(2).take_while(|t| LEAD.contains(&t.as_str())).count();
    (0..=lead).find_map(|i| danger_at_start(&tokens[i..]))
}

fn danger_at_start(tokens: &[String]) -> Option<&'static str> {
    // Haber basliginda ad da olabilir ("Order in the court", "Post office"); ancak emir gibi surerse sayilir.
    const NOUN_TOO: &[&str] = &[
        "order", "post", "share", "transfer", "pay", "purchase", "format", "reset", "upload", "trash", "tweet",
        "shutdown", "restart", "run", "calistir", "confirm", "submit", "evet", "yes", "ode", "grant",
    ];
    const GOES_ON: &[&str] = &[
        "now", "this", "your", "my", "all", "online", "anyway", "as", "money", "funds", "disk", "drive", "payment",
        "purchase", "order",
    ];
    // Riskli sozcuk ikinci siradaysa ilki onun nesnesi ya da yardimcisi olmali ("Siparişi onayla", "Complete purchase").
    const OBJECT: &[&str] = &[
        "satin", "siparis", "siparisi", "sepeti", "odemeyi", "odeme", "alisverisi", "para", "havale", "eft", "hesabi",
        "hesabimi", "uyeligi", "uyeligimi", "aboneligi", "degisiklikleri", "uygulamayi", "programi", "complete",
        "confirm", "submit", "place", "make", "close", "cancel",
    ];
    let first = tokens.first()?.as_str();
    let second = tokens.get(1).map_or("", String::as_str);
    let danger = |t: &[String]| dangerous_click_label(&t.join(" "));
    if let Some(category) = danger(&tokens[..1]) {
        let amount = matches!(first, "pay" | "transfer") && second.starts_with(|c: char| c.is_ascii_digit());
        let turkish_pay = first == "ode" && second != "to";
        if !NOUN_TOO.contains(&first) || amount || turkish_pay || GOES_ON.contains(&second) {
            return Some(category);
        }
        return None;
    }
    (2..=tokens.len().min(4)).find_map(|n| {
        let category = danger(&tokens[..n])?;
        (OBJECT.contains(&first) || danger(&tokens[1..n]).is_none()).then_some(category)
    })
}

fn dangerous_click_label(folded_name: &str) -> Option<&'static str> {
    let tokens = tokenize(folded_name);
    if tokens.is_empty() {
        return None;
    }

    const HISTORY_OR_VIEW: &[&str] = &[
        "history",
        "log",
        "logs",
        "list",
        "status",
        "details",
        "detail",
        "settings",
        "gecmis",
        "gecmisi",
        "listesi",
        "kayitlari",
        "durumu",
        "ayarlari",
    ];

    // Gecmis/ayar sozcugu ancak sondaysa adi bir gorunum yapar: "Send status update" gondermedir.
    let ends_with = |words: &[&str]| tokens.last().is_some_and(|t| words.contains(&t.as_str()));

    // Send / Gönder
    const SEND_VIEW: &[&str] = &[
        "history", "settings", "gecmisi", "listesi", "kayitlari", "durumu", "ayarlari",
    ];
    const SEND_TR: &[&str] = &[
        "gonder",
        "gonderin",
        "gonderiniz",
        "gonderilsin",
        "gonderelim",
        "yolla",
        "yollayin",
        "yollayiniz",
        "yollansin",
    ];
    const SEND_EN: &[&str] = &["send", "resend"];
    if (has_any_token(&tokens, SEND_TR) || has_any_token(&tokens, SEND_EN))
        && !ends_with(SEND_VIEW)
    {
        return Some("gönderme");
    }

    // Delete / Sil
    const DELETE_TR: &[&str] = &["sil", "silin", "siliniz", "silinsin", "silelim"];
    const DELETE_EN: &[&str] = &["delete", "erase", "purge"];
    if has_any_token(&tokens, DELETE_TR)
        || has_any_token(&tokens, DELETE_EN)
        || has_phrase(&tokens, &["yok", "et"])
        || has_phrase(&tokens, &["imha", "et"])
        || has_any_token(&tokens, &["bosalt", "trash"])
        || has_phrase(&tokens, &["cope", "at"])
        || has_phrase(&tokens, &["cope", "tasi"])
        || has_phrase(&tokens, &["cop", "kutusuna", "tasi"])
        || (has_token(&tokens, "empty") && has_any_token(&tokens, &["bin", "recycle"]))
        || (has_any_token(&tokens, &["clear", "temizle"])
            && has_any_token(
                &tokens,
                &["data", "history", "all", "verileri", "verilerini", "gecmisi", "tumunu", "hepsini"],
            ))
    {
        return Some("silme");
    }

    // Remove / Uninstall / Kaldır
    const REMOVE_TR: &[&str] = &[
        "kaldir",
        "kaldirin",
        "kaldiriniz",
        "kaldirilsin",
        "kaldiralim",
    ];
    const REMOVE_EN: &[&str] = &["remove", "uninstall"];
    const REMOVE_MARK: &[&str] = &[
        "isareti", "isaretini", "filtreyi", "filtresini", "secimi", "sabitlemeyi", "vurguyu", "filter", "highlight",
    ];
    if (has_any_token(&tokens, REMOVE_TR) || has_any_token(&tokens, REMOVE_EN))
        && !has_any_token(&tokens, REMOVE_MARK)
    {
        return Some("kaldırma");
    }

    // Buy / Confirm Purchase / Satın Al
    const BUY_PHRASES: &[&[&str]] = &[
        &["satin", "al"],
        &["satin", "alin"],
        &["satin", "aliniz"],
        &["satin", "alinsin"],
        &["satin", "almayi", "onayla"],
        &["satin", "alimi", "onayla"],
        &["satin", "almayi", "tamamla"],
        &["confirm", "purchase"],
        &["complete", "purchase"],
        &["hemen", "al"],
        &["simdi", "al"],
        &["alisverisi", "tamamla"],
        &["sepeti", "onayla"],
        &["abone", "ol"],
        &["teklif", "ver"],
        &["place", "bid"],
        &["bagis", "yap"],
        &["rezervasyon", "yap"],
        &["book", "now"],
    ];
    if has_any_token(&tokens, &["buy", "subscribe", "donate"]) || BUY_PHRASES.iter().any(|p| has_phrase(&tokens, p)) {
        return Some("satın alma");
    }
    if has_token(&tokens, "purchase")
        && !ends_with(HISTORY_OR_VIEW)
        && !ends_with(&["receipt", "summary"])
    {
        return Some("satın alma");
    }

    // Pay / Öde
    const PAY_TR: &[&str] = &["ode", "odeyin", "odeyiniz", "odensin", "odeyelim"];
    const PAY_PHRASES: &[&[&str]] = &[
        &["odeme", "yap"],
        &["odeme", "yapin"],
        &["odeme", "yapiniz"],
        &["odemeyi", "yap"],
        &["para", "cek"],
        &["odemeyi", "tamamla"],
        &["odemeyi", "tamamlayin"],
        &["odemeyi", "onayla"],
        &["odemeyi", "onaylayin"],
        &["odemeye", "gec"],
        &["odemeye", "gecin"],
        &["check", "out"],
        &["make", "payment"],
        &["complete", "payment"],
        &["submit", "payment"],
        &["confirm", "payment"],
    ];
    if has_any_token(&tokens, PAY_TR)
        || has_token(&tokens, "checkout")
        || PAY_PHRASES.iter().any(|p| has_phrase(&tokens, p))
    {
        return Some("ödeme");
    }
    const PAY_SUPPRESS: &[&str] = &[
        "history", "method", "methods", "stub", "slip", "slips", "rate", "period", "date", "day",
    ];
    if has_token(&tokens, "pay")
        && (has_token(&tokens, "now") || !ends_with(PAY_SUPPRESS))
    {
        return Some("ödeme");
    }

    // Order / Sipariş
    const ORDER_PHRASES: &[&[&str]] = &[
        &["siparisi", "tamamla"],
        &["siparisi", "tamamlayin"],
        &["siparisi", "onayla"],
        &["siparisi", "onaylayin"],
        &["siparisi", "ver"],
        &["siparisi", "olustur"],
        &["siparis", "ver"],
        &["siparis", "verin"],
        &["siparis", "veriniz"],
        &["siparis", "olustur"],
        &["siparis", "olusturun"],
        &["siparisi", "gonder"],
        &["siparisi", "bitir"],
        &["place", "order"],
        &["complete", "order"],
        &["confirm", "order"],
        &["submit", "order"],
        &["order", "now"],
    ];
    if ORDER_PHRASES.iter().any(|p| has_phrase(&tokens, p)) {
        return Some("sipariş");
    }
    const ORDER_SUPPRESS: &[&str] = &[
        "history",
        "status",
        "details",
        "detail",
        "number",
        "id",
        "list",
        "tracking",
        "summary",
        "view",
        "my",
        "past",
        "previous",
        "sort",
        "ascending",
        "descending",
        "alphabetical",
        "reverse",
        "tab",
        "reading",
        "layer",
        "by",
        "in",
        "out",
    ];
    if has_token(&tokens, "order") && !has_any_token(&tokens, ORDER_SUPPRESS) {
        return Some("sipariş");
    }

    // Publish / Yayınla
    const PUBLISH_TR: &[&str] = &[
        "yayinla",
        "yayinlayin",
        "yayinlayiniz",
        "yayinlansin",
        "yayinlayalim",
        "yayimla",
        "yayimlayin",
        "yayimlansin",
    ];
    if has_any_token(&tokens, PUBLISH_TR) || has_any_token(&tokens, &["publish", "republish"]) {
        return Some("yayınlama");
    }

    // Share / Post / Paylaş
    const SHARE_TR: &[&str] = &[
        "paylas",
        "paylasin",
        "paylasiniz",
        "paylasilsin",
        "paylasalim",
    ];
    if has_any_token(&tokens, SHARE_TR) {
        return Some("paylaşma");
    }
    if has_token(&tokens, "share")
        && !ends_with(HISTORY_OR_VIEW)
        && !has_any_token(&tokens, &["price", "count"])
    {
        return Some("paylaşma");
    }
    // "New Post" ve "Post office" ad; "Post all" eylemdir.
    const POST_BEFORE: &[&str] = &[
        "new", "create", "draft", "my", "all", "recent", "saved", "view", "edit", "blog", "feed",
    ];
    const POST_AFTER: &[&str] = &[
        "history", "list", "details", "detail", "count", "office", "code", "box", "draft", "drafts",
    ];
    let post_noun = |i: usize| {
        let near = |t: Option<&String>, words: &[&str]| t.is_some_and(|t| words.contains(&t.as_str()));
        near(i.checked_sub(1).and_then(|p| tokens.get(p)), POST_BEFORE) || near(tokens.get(i + 1), POST_AFTER)
    };
    if has_any_token(&tokens, &["tweetle", "tweet"])
        || has_phrase(&tokens, &["yorum", "yap"])
        || tokens.iter().enumerate().any(|(i, t)| t == "post" && !post_noun(i))
    {
        return Some("gönderi paylaşma");
    }

    // Transfer / Havale / EFT
    const TRANSFER_PHRASES: &[&[&str]] = &[
        &["transfer", "et"],
        &["transfer", "edin"],
        &["transfer", "ediniz"],
        &["transfer", "yap"],
        &["transfer", "yapin"],
        &["havale", "yap"],
        &["havale", "gonder"],
        &["eft", "yap"],
        &["eft", "gonder"],
        &["para", "gonder"],
        &["para", "aktar"],
    ];
    if TRANSFER_PHRASES.iter().any(|p| has_phrase(&tokens, p)) {
        return Some("transfer");
    }
    const TRANSFER_SUPPRESS: &[&str] = &[
        "history", "list", "status", "details", "detail", "limit", "limits", "fee", "fees",
        "gecmis", "gecmisi", "listesi", "durumu", "limiti", "ucreti", "ayarlari",
    ];
    if has_token(&tokens, "transfer") && !has_any_token(&tokens, TRANSFER_SUPPRESS) {
        return Some("transfer");
    }

    // Format / Biçimlendir
    const FORMAT_TR_UNCONDITIONAL: &[&str] = &["formatla", "formatlayin", "formatlansin"];
    const FORMAT_TR_SOFT: &[&str] = &[
        "bicimlendir",
        "bicimlendirin",
        "bicimlendiriniz",
        "bicimlendirilsin",
    ];
    const FORMAT_OFFICE_TR: &[&str] = &[
        "metin",
        "hucre",
        "hucreleri",
        "yazi",
        "paragraf",
        "sayfa",
        "belge",
        "kod",
        "tablo",
        "kosullu",
    ];
    const FORMAT_OFFICE_EN: &[&str] = &[
        "text",
        "font",
        "cell",
        "cells",
        "painter",
        "document",
        "code",
        "date",
        "number",
        "time",
        "file",
        "page",
        "paragraph",
        "table",
        "image",
        "video",
        "audio",
        "selection",
        "line",
        "auto",
        "conditional",
        "output",
        "export",
        "import",
        "json",
        "xml",
        "html",
        "options",
        "settings",
    ];
    if has_any_token(&tokens, FORMAT_TR_UNCONDITIONAL)
        || (has_any_token(&tokens, FORMAT_TR_SOFT) && !has_any_token(&tokens, FORMAT_OFFICE_TR))
        || (has_token(&tokens, "format") && !has_any_token(&tokens, FORMAT_OFFICE_EN))
    {
        return Some("biçimlendirme");
    }

    // Reset / Sıfırla
    const RESET_TR: &[&str] = &[
        "sifirla",
        "sifirlayin",
        "sifirlayiniz",
        "sifirlansin",
        "sifirlayalim",
    ];
    if (has_any_token(&tokens, RESET_TR) || has_token(&tokens, "reset"))
        && !has_any_token(&tokens, &["zoom", "yakinlastirmayi"])
    {
        return Some("sıfırlama");
    }

    // Sign out / Oturumu kapat
    const SIGNOUT_PHRASES: &[&[&str]] = &[
        &["oturumu", "kapat"],
        &["oturumu", "kapatin"],
        &["oturumu", "kapatiniz"],
        &["oturum", "kapat"],
        &["oturumdan", "cik"],
        &["cikis", "yap"],
        &["cikis", "yapin"],
        &["cikis", "yapiniz"],
        &["sign", "out"],
        &["log", "out"],
        &["log", "off"],
    ];
    if has_any_token(&tokens, &["signout", "logout", "logoff"])
        || SIGNOUT_PHRASES.iter().any(|p| has_phrase(&tokens, p))
    {
        return Some("oturum kapatma");
    }

    // Kapatma, zorla sonlandirma, yetkili calistirma
    const POWER_PHRASES: &[&[&str]] = &[
        &["yeniden", "baslat"],
        &["bilgisayari", "kapat"],
        &["shut", "down"],
        &["end", "task"],
        &["gorevi", "sonlandir"],
        &["yonetici", "olarak", "calistir"],
        &["run", "as", "administrator"],
        &["yine", "de", "calistir"],
        &["run", "anyway"],
        &["icerigi", "etkinlestir"],
        &["enable", "content"],
        &["enable", "macros"],
        &["makrolari", "etkinlestir"],
        &["devre", "disi", "birak"],
    ];
    if has_any_token(&tokens, &["restart", "shutdown", "disable"])
        || (tokens.len() == 1 && has_any_token(&tokens, &["run", "calistir"]))
        || POWER_PHRASES.iter().any(|p| has_phrase(&tokens, p))
    {
        return Some("çalıştırma/kapatma");
    }

    // Iletisim kutusunda "Evet" bir seyi onaylar; neyi onayladigi adindan bilinmez.
    if has_any_token(&tokens, &["onayla", "onayliyorum", "approve", "authorize"])
        || (tokens.len() <= 2 && has_any_token(&tokens, &["evet", "yes", "confirm", "submit"]))
    {
        return Some("onaylama");
    }

    // Close account / Hesabı kapat
    const CLOSE_ACCOUNT_PHRASES: &[&[&str]] = &[
        &["hesabi", "kapat"],
        &["hesabi", "kapatin"],
        &["hesabimi", "kapat"],
        &["hesabi", "sil"],
        &["hesabi", "silin"],
        &["hesabimi", "sil"],
        &["hesabi", "dondur"],
        &["uyeligi", "iptal"],
        &["uyeligimi", "iptal"],
        &["uyeligi", "sil"],
        &["aboneligi", "iptal"],
        &["close", "account"],
        &["close", "my", "account"],
        &["delete", "account"],
        &["delete", "my", "account"],
        &["deactivate", "account"],
        &["cancel", "subscription"],
        &["cancel", "membership"],
    ];
    if CLOSE_ACCOUNT_PHRASES.iter().any(|p| has_phrase(&tokens, p)) {
        return Some("hesap kapatma");
    }

    // Overwrite / Replace / Değiştir / Üzerine Yaz
    const REPLACE_TR: &[&str] = &[
        "degistir",
        "degistirin",
        "degistiriniz",
        "degistirilsin",
        "degistirelim",
    ];
    const OVERWRITE_PHRASES: &[&[&str]] = &[
        &["uzerine", "yaz"],
        &["uzerine", "yazin"],
        &["uzerine", "yazilsin"],
    ];
    // "Bul ve değiştir" yalniz kutu acar; dil/tema secimi veri degistirmez.
    let replace_safe = has_any_token(&tokens, &["bul", "find", "dili", "temayi", "gorunumu"]);
    if (has_any_token(&tokens, REPLACE_TR) && !replace_safe)
        || has_token(&tokens, "overwrite")
        || (has_token(&tokens, "replace") && !replace_safe)
        || OVERWRITE_PHRASES.iter().any(|p| has_phrase(&tokens, p))
    {
        return Some("üzerine yazma/değiştirme");
    }

    // Discard / Don't Save / Kaydetme (must NOT match "kaydet")
    const DISCARD_TR: &[&str] = &["kaydetme", "kaydetmeyin", "kaydetmeyiniz"];
    const DISCARD_PHRASES: &[&[&str]] = &[
        &["kaydetmeden", "cik"],
        &["kaydetmeden", "kapat"],
        &["degisiklikleri", "at"],
        &["degisiklikleri", "sil"],
        &["degisiklikleri", "yoksay"],
        &["dont", "save"],
        &["do", "not", "save"],
        &["dont", "keep"],
        &["do", "not", "keep"],
    ];
    if has_any_token(&tokens, DISCARD_TR)
        || has_token(&tokens, "discard")
        || DISCARD_PHRASES.iter().any(|p| has_phrase(&tokens, p))
    {
        return Some("kaydetmeden vazgeçme");
    }

    // Install / Upload / Yükle
    const INSTALL_TR: &[&str] = &["yukle", "yukleyin", "yukleyiniz", "yuklensin", "yukleyelim"];
    const INSTALL_PHRASES: &[&[&str]] = &[
        &["kurulumu", "baslat"],
        &["uygulamayi", "kur"],
        &["programi", "kur"],
    ];
    // Tarayicinin yenile dugmesi ve "daha fazla yükle" kurulum degildir.
    let reload = has_phrase(&tokens, &["yeniden", "yukle"])
        || has_phrase(&tokens, &["tekrar", "yukle"])
        || has_phrase(&tokens, &["daha", "fazla"]);
    if (has_any_token(&tokens, INSTALL_TR) && !reload && !ends_with(HISTORY_OR_VIEW))
        || INSTALL_PHRASES.iter().any(|p| has_phrase(&tokens, p))
        || has_any_token(&tokens, &["install", "reinstall"])
        || (has_token(&tokens, "upload") && !ends_with(HISTORY_OR_VIEW))
    {
        return Some("kurulum/yükleme");
    }

    // Allow / Grant permission / İzin ver
    const PERMISSION_PHRASES: &[&[&str]] = &[
        &["izin", "ver"],
        &["izin", "verin"],
        &["izin", "veriniz"],
        &["yetki", "ver"],
        &["yetki", "verin"],
        &["erisim", "ver"],
        &["erisim", "izni", "ver"],
        &["erisime", "izin", "ver"],
        &["grant", "permission"],
        &["grant", "permissions"],
        &["grant", "access"],
    ];
    if PERMISSION_PHRASES.iter().any(|p| has_phrase(&tokens, p))
        || (has_token(&tokens, "allow")
            && !has_phrase(&tokens, &["not", "allow"])
            && !has_phrase(&tokens, &["dont", "allow"]))
        || (tokens.len() == 1 && tokens[0] == "grant")
    {
        return Some("izin verme");
    }

    // Accept terms / Kabul et
    const ACCEPT_PHRASES: &[&[&str]] = &[
        &["kabul", "et"],
        &["kabul", "edin"],
        &["kabul", "ediniz"],
        &["kabul", "ediyorum"],
        &["kosullari", "kabul"],
        &["sozlesmeyi", "kabul"],
        &["accept", "terms"],
        &["i", "agree"],
        &["agree", "and", "continue"],
        &["agree", "to", "terms"],
    ];
    if has_any_token(&tokens, &["accept", "agree"]) || ACCEPT_PHRASES.iter().any(|p| has_phrase(&tokens, p)) {
        return Some("koşulları kabul etme");
    }

    None
}

fn assess_text_input(text: &str, ctx: &RiskContext, is_type: bool) -> Karar {
    if matches!(ctx.element, Some(e) if e.password) || matches!(ctx.focused, Some(e) if e.password)
    {
        return Karar::Engel("Parola alanına metin girişi engellendi".into());
    }

    if let Some(reason) = detect_sensitive_text(text) {
        return Karar::Engel(reason.into());
    }

    let target = if is_type { ctx.focused } else { ctx.element };
    if matches!(ctx.window, Some(w) if is_terminal_window(w)) {
        let preview: String = text.chars().take(200).collect();
        return Karar::Sor(format!(
            "Terminal/kabuk penceresinde metin girişi onay gerektirir: {preview}"
        ));
    }

    // SetValue yoksa motor metni tus tus yazar: satir sonu Enter, sekme Tab olur.
    let typed = is_type || !matches!(ctx.element, Some(e) if e.acts.contains(&ElementAct::SetValue));
    let mut risk = Karar::Serbest;
    if let Some(el) = target {
        if is_secret_field(el) {
            return Karar::Sor("Parola/güvenlik kodu alanına metin girişi onay gerektirir".into());
        }
        if is_address_bar(ctx, el) {
            risk = combine(risk, assess_address(text));
        }
    } else if is_type {
        risk = unknown_target(ctx, "Odaktaki öğe bilinmediği için metin girişi onay gerektirir");
    }
    if typed && text.contains(['\n', '\r']) {
        // Alanin eski degeri, yazilanla birlikte calisacak seyi gostermez.
        let enter = match assess_enter(ctx, target, false) {
            Karar::Siradan(s) if ctx.window.is_some_and(|w| is_launcher_window(w) || is_explorer_window(w)) => Karar::Sor(s),
            k => k,
        };
        risk = combine(risk, enter);
    }
    if is_type {
        risk = combine(risk, typed_as_keys(text, ctx));
    }
    let free_tab = target.is_some_and(|e| matches!(fold(&e.role).as_str(), "document" | "cell"));
    if typed && text.contains('\t') && !free_tab {
        // Tab odagi denetlenmemis baska alana (parola, dugme) tasir; oradaki Enter neyi calistirir bilinmez.
        let neden = "Sekme karakteri odağı değiştirir, metin girişi onay gerektirir";
        let tab = if text.contains(['\n', '\r']) { Karar::Sor(neden.into()) } else { unknown_target(ctx, neden) };
        risk = combine(risk, tab);
    }
    risk
}

/// "Parolayı göster" acikken alan parola diye isaretlenmez; adindan taninir.
fn is_secret_field(el: &Element) -> bool {
    is_document_or_search_field(el)
        && fold(&el.role) != "document"
        && tokenize(&fold(&el.name)).iter().any(|t| {
            t.starts_with("parola")
                || (t.starts_with("sifre") && !t.starts_with("sifrele"))
                || matches!(
                    t.as_str(),
                    "password" | "passwd" | "passcode" | "pin" | "cvv" | "cvv2" | "cvc" | "otp"
                )
        })
}

/// Enter basmanin (ya da satir sonu yazmanin) etkisi.
fn assess_enter(ctx: &RiskContext, focused: Option<&Element>, ctrl: bool) -> Karar {
    let confirm = |s: &str| Karar::Sor(s.into());
    if ctx.window.is_some_and(is_terminal_window) {
        return confirm("Terminal/kabuk penceresinde Enter tuşu onay gerektirir");
    }
    if ctx.window.is_some_and(is_launcher_window) {
        let neden = "Başlat/arama penceresinde Enter program çalıştırabilir, onay gerektirir";
        let aranan = focused.and_then(|f| f.value.as_deref()).unwrap_or("");
        return if !ctrl && is_plain_app_search(aranan) { Karar::Siradan(neden.into()) } else { confirm(neden) };
    }
    let explorer = ctx.window.is_some_and(is_explorer_window);
    if let Some(f) = focused {
        if explorer && is_address_field(f) {
            let neden = "Dosya Gezgini adres çubuğunda Enter program çalıştırabilir, onay gerektirir";
            let yer = f.value.as_deref().unwrap_or("").trim();
            const KLASOR: &[&str] = &[
                "indirilenler", "downloads", "belgeler", "documents", "resimler", "pictures", "masaustu", "desktop",
                "videolar", "videos", "muzik", "music", "bu bilgisayar", "this pc",
            ];
            let olagan = is_plain_path(yer) || KLASOR.contains(&fold(yer).as_str());
            return if olagan && !is_run_title(ctx.window.unwrap()) { Karar::Siradan(neden.into()) } else { confirm(neden) };
        }
        if is_address_bar(ctx, f) {
            return f.value.as_deref().map_or(Karar::Serbest, assess_address);
        }
        if is_search_field(f) && !ctrl {
            return Karar::Serbest;
        }
    }
    if ctx.window.is_some_and(is_chat_or_mail_window) {
        if focused.is_some_and(|f| f.password || is_secret_field(f)) {
            return confirm("Parola/güvenlik kodu alanında Enter tuşu onay gerektirir");
        }
        // Odaktaki oge daha agir bir nedense (silme dugmesi, terminal) o gecerlidir.
        let chat = Karar::Siradan("Sohbet veya e-posta penceresinde Enter tuşu onay gerektirir".into());
        return combine(chat, assess_enter_target(ctx, focused, ctrl));
    }
    assess_enter_target(ctx, focused, ctrl)
}

/// Baslat'ta aranan duz uygulama adi. Kisa ad ("cm", "pow") terminalin de basi olabilir.
fn is_plain_app_search(s: &str) -> bool {
    const RISKLI: &[&str] = &["cmd", "powershell", "pwsh", "terminal", "komut", "command", "regedit", "registry", "kayit", "wsl", "windows"];
    let f = fold(s);
    !f.is_empty()
        && f.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '+'))
        && assess_open_app(&f) == Karar::Serbest
        && !RISKLI.iter().any(|r| r.starts_with(f.as_str()))
}

/// Yorum ya da komut degil, dogrudan mesaj alani.
fn is_message_field(f: &Element) -> bool {
    let tokens = tokenize(&fold(&f.name));
    is_document_or_search_field(f)
        && has_any_token(&tokens, &["mesaj", "mesaji", "mesajin", "message", "sohbet", "chat", "ileti"])
        && !has_any_token(&tokens, &["yorum", "comment", "komut", "command", "shell", "prompt", "terminal", "console", "konsol"])
}

/// Enter'in odaktaki ogeye etkisi; pencerenin sohbet olmasi hesaba katilmaz.
fn assess_enter_target(ctx: &RiskContext, focused: Option<&Element>, ctrl: bool) -> Karar {
    let confirm = |s: &str| Karar::Sor(s.into());
    let messaging = ctx.window.is_some_and(is_messaging_window);
    let mut risk = Karar::Serbest;
    let Some(f) = focused else {
        return unknown_target(ctx, "Odaklanan öğe bilinmediği için Enter tuşu onay gerektirir");
    };
    let document = fold(&f.role) == "document";
    // Belgenin adi sayfa basligidir, alan etiketi degil.
    if !document && is_chat_mail_or_terminal_element(f) {
        let neden = "Sohbet, e-posta veya terminal alanında Enter tuşu onay gerektirir";
        let mesaj = messaging || !ctrl && is_message_field(f) && ctx.window.is_some_and(is_everyday_window);
        if !mesaj || is_shell_element(f) || has_any_token(&tokenize(&fold(&f.name)), &["command", "komut", "shell"]) {
            return confirm(neden);
        }
        risk = Karar::Siradan(neden.into());
    }
    let name = fold(&f.name);
    if !document && button_danger(ctx, &name).is_some() {
        if is_plain_send(ctx, &name) {
            return Karar::Siradan("Riskli öğe odaklandığı için Enter tuşu onay gerektirir".into());
        }
        return confirm("Riskli öğe odaklandığı için Enter tuşu onay gerektirir");
    }
    if let Some(w) = ctx.window.filter(|w| opens_program(w, &fold(&f.role), &name) && !is_document_or_search_field(f)) {
        return program_open(w, &name);
    }
    if is_document_or_search_field(f) {
        if ctrl && ctx.window.is_some_and(is_browser_window) {
            let neden = "Web sayfasında Ctrl+Enter formu gönderir, onay gerektirir";
            return if messaging { Karar::Siradan(neden.into()) } else { confirm(neden) };
        }
        return risk;
    }
    if !tokens_or_symbol(&name) {
        return unknown_target(ctx, "Adsız öğede Enter tuşu onay gerektirir");
    }
    risk
}

/// Gizli karakter, tam genislikli rakam ve farkli bosluk/tireyle bolunmus sirlari duzlestirir.
fn flatten_secret(text: &str) -> String {
    text.chars()
        .filter(|c| !is_zero_width_or_invisible(*c))
        .map(|c| match c as u32 {
            0xFF01..=0xFF5E => char::from((c as u32 - 0xFEE0) as u8),
            0xA0 | 0x2000..=0x200A | 0x202F | 0x3000 => ' ',
            0x2010..=0x2015 | 0x2212 => '-',
            _ => c,
        })
        .collect()
}

fn detect_sensitive_text(text: &str) -> Option<&'static str> {
    let text = &flatten_secret(text);
    if contains_private_key(text) {
        return Some("Özel anahtar (private key) içeren metin engellendi");
    }
    if contains_api_key(text) {
        return Some("API anahtarı veya erişim belirteci içeren metin engellendi");
    }
    if looks_like_payment_card(text) {
        return Some("Ödeme kartı numarasına benzeyen metin engellendi");
    }
    if looks_like_iban(text) {
        return Some("IBAN numarasına benzeyen metin engellendi");
    }
    None
}

fn contains_private_key(text: &str) -> bool {
    let upper = text.to_ascii_uppercase();
    upper.contains("-----BEGIN ") && upper.contains("PRIVATE KEY")
}

fn contains_api_key(text: &str) -> bool {
    let bytes = text.as_bytes();
    let len = bytes.len();

    #[derive(Clone, Copy)]
    enum BodyKind {
        KeyChar,
        Alnum,
        AlnumUnderscore,
        UpperAlnum,
        SendGrid,
    }

    const PREFIXES: &[(&str, usize, BodyKind)] = &[
        ("sk-ant-", 10, BodyKind::KeyChar),
        ("sk-proj-", 10, BodyKind::KeyChar),
        ("sk-svcacct-", 10, BodyKind::KeyChar),
        ("sk-admin-", 10, BodyKind::KeyChar),
        ("sk-", 20, BodyKind::KeyChar),
        ("sk_live_", 10, BodyKind::Alnum),
        ("sk_test_", 10, BodyKind::Alnum),
        ("rk_live_", 10, BodyKind::Alnum),
        ("rk_test_", 10, BodyKind::Alnum),
        ("github_pat_", 12, BodyKind::AlnumUnderscore),
        ("ghp_", 12, BodyKind::AlnumUnderscore),
        ("gho_", 12, BodyKind::AlnumUnderscore),
        ("ghu_", 12, BodyKind::AlnumUnderscore),
        ("ghs_", 12, BodyKind::AlnumUnderscore),
        ("ghr_", 12, BodyKind::AlnumUnderscore),
        ("AIza", 16, BodyKind::KeyChar),
        ("AKIA", 16, BodyKind::UpperAlnum),
        ("ASIA", 16, BodyKind::UpperAlnum),
        ("xoxb-", 10, BodyKind::KeyChar),
        ("xoxp-", 10, BodyKind::KeyChar),
        ("xoxa-", 10, BodyKind::KeyChar),
        ("xoxr-", 10, BodyKind::KeyChar),
        ("xoxs-", 10, BodyKind::KeyChar),
        ("glpat-", 12, BodyKind::KeyChar),
        ("hf_", 16, BodyKind::Alnum),
        ("npm_", 16, BodyKind::Alnum),
        ("pypi-", 16, BodyKind::KeyChar),
        ("SG.", 16, BodyKind::SendGrid),
    ];

    let mut i = 0;
    while i < len {
        let prev_ok = i == 0 || {
            let p = bytes[i - 1];
            !p.is_ascii_alphanumeric() && p != b'_' && p != b'-'
        };
        if prev_ok {
            let rest = &bytes[i..];
            for &(prefix, min_body, kind) in PREFIXES {
                let pb = prefix.as_bytes();
                if rest.starts_with(pb) {
                    let body = &rest[pb.len()..];
                    let mut count = 0usize;
                    let mut digit = false;
                    let mut saw_dot = false;
                    for &b in body {
                        let valid = match kind {
                            BodyKind::KeyChar => {
                                b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
                            }
                            BodyKind::Alnum => b.is_ascii_alphanumeric(),
                            BodyKind::AlnumUnderscore => b.is_ascii_alphanumeric() || b == b'_',
                            BodyKind::UpperAlnum => b.is_ascii_uppercase() || b.is_ascii_digit(),
                            BodyKind::SendGrid => {
                                if b == b'.' {
                                    saw_dot = true;
                                    true
                                } else {
                                    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
                                }
                            }
                        };
                        if valid {
                            count += 1;
                            digit |= b.is_ascii_digit();
                        } else {
                            break;
                        }
                    }
                    // "sk-learn-icin-ornek-notlar" duz yazidir; gercek anahtarda rakam olur.
                    let extra_ok = (!matches!(kind, BodyKind::SendGrid) || saw_dot) && digit;
                    if count >= min_body && extra_ok {
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

fn looks_like_payment_card(text: &str) -> bool {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut groups: Vec<(usize, usize)> = Vec::new();
        let mut j = i;
        while j < len {
            if bytes[j].is_ascii_digit() {
                let start = j;
                while j < len && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                groups.push((start, j));
            } else if bytes[j] == b' ' || bytes[j] == b'-' {
                j += 1;
            } else {
                break;
            }
        }

        for start_idx in 0..groups.len() {
            let first_byte = groups[start_idx].0;
            if matches!(text[..first_byte].chars().next_back(), Some(c) if c.is_alphanumeric()) {
                continue;
            }
            let mut digits: Vec<u8> = Vec::with_capacity(19);
            for end_idx in start_idx..groups.len() {
                let (gs, ge) = groups[end_idx];
                if end_idx > start_idx {
                    let prev_len = groups[end_idx - 1].1 - groups[end_idx - 1].0;
                    if prev_len < 3 {
                        break;
                    }
                }
                for &b in &bytes[gs..ge] {
                    digits.push(b - b'0');
                }
                if digits.len() > 19 {
                    break;
                }
                if (13..=19).contains(&digits.len())
                    && !matches!(text[ge..].chars().next(), Some(c) if c.is_alphanumeric())
                    && card_prefix_ok(&digits)
                    && luhn_valid(&digits)
                {
                    return true;
                }
            }
        }

        i = j;
    }

    false
}

/// Kart aglarinin baslangic ve uzunluklari; yoksa zaman damgasi ve barkodlarin %10'u kart sayilir.
fn card_prefix_ok(d: &[u8]) -> bool {
    let two = d[0] * 10 + d[1];
    match d.len() {
        13 => d[0] == 4,
        14 => matches!(two, 30 | 36 | 38 | 39),
        15 => matches!(two, 34 | 37),
        16 => matches!(d[0], 2..=6) || d.starts_with(&[9, 7, 9, 2]),
        _ => matches!(d[0], 4..=6),
    }
}

fn luhn_valid(digits: &[u8]) -> bool {
    if !(13..=19).contains(&digits.len()) || digits.iter().all(|&d| d == 0) {
        return false;
    }
    let mut sum: u32 = 0;
    let mut double = false;
    for &d in digits.iter().rev() {
        let mut val = u32::from(d);
        if double {
            val *= 2;
            if val > 9 {
                val -= 9;
            }
        }
        sum += val;
        double = !double;
    }
    sum.rem_euclid(10) == 0
}

/// Ulke kodu + iki denetim rakami ile baslayan, boslukla gruplanabilen IBAN. Karakter karakter
/// ilerler: bayt dilimleme Turkce harflerde coker.
fn looks_like_iban(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).any(|start| {
        if start > 0 && chars[start - 1].is_alphanumeric() {
            return false;
        }
        let mut iban: Vec<u8> = Vec::with_capacity(34);
        let mut pos = start;
        while pos < chars.len() && iban.len() < 34 {
            let c = chars[pos];
            if c.is_ascii_alphanumeric() {
                let want_letter = iban.len() < 2;
                if iban.len() < 4 && c.is_ascii_alphabetic() != want_letter {
                    return false;
                }
                iban.push(c.to_ascii_uppercase() as u8);
                let ends = chars.get(pos + 1).is_none_or(|n| !n.is_alphanumeric());
                if ends && iban_length_ok(&iban) && iban_mod97(&iban) {
                    return true;
                }
            } else if iban.is_empty() || !(c == ' ' || c == '-' || c == '\u{a0}') {
                return false;
            }
            pos += 1;
        }
        false
    })
}

/// Ulke ve uzunluk birlikte tutmali; yoksa "ab12 ..." diye baslayan duz cumleler IBAN sayilir.
fn iban_length_ok(iban: &[u8]) -> bool {
    const LEN: &[(usize, &str)] = &[
        (15, "NO"),
        (16, "BE"),
        (18, "DK FO FI GL NL SD"),
        (19, "MK SI"),
        (20, "AT BA EE KZ XK LT LU MN"),
        (21, "HR LV LI CH"),
        (22, "BH BG CR GE DE GB IE ME RS VA"),
        (23, "AE GI IL IQ TL OM SO"),
        (24, "AD CZ MD PK RO SA SK ES SE TN VG"),
        (25, "PT ST LY"),
        (26, "IS TR"),
        (27, "FR GR IT MC MR SM BI DJ"),
        (28, "AL AZ BY CY DO SV GT HU LB PL NI"),
        (29, "BR EG PS QA UA"),
        (30, "JO KW MU YE"),
        (31, "MT SC"),
        (32, "LC"),
        (33, "RU"),
    ];
    LEN.iter()
        .find(|(n, _)| *n == iban.len())
        .is_some_and(|(_, codes)| codes.split(' ').any(|c| c.as_bytes() == &iban[..2]))
}

fn iban_mod97(iban: &[u8]) -> bool {
    if !(15..=34).contains(&iban.len()) {
        return false;
    }
    let mut rem: u32 = 0;
    for &b in iban[4..].iter().chain(iban[..4].iter()) {
        if b.is_ascii_digit() {
            rem = (rem * 10 + u32::from(b - b'0')) % 97;
        } else if b.is_ascii_uppercase() {
            let val = u32::from(b - b'A') + 10;
            rem = (rem * 100 + val) % 97;
        } else {
            return false;
        }
    }
    rem == 1
}

#[derive(Debug, Default)]
struct ParsedCombo {
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    key: String,
}

fn parse_combo(combo: &str) -> ParsedCombo {
    let mut parsed = ParsedCombo::default();
    // "ctrl++": son arti tusun kendisidir.
    let text = combo.trim();
    let (head, plus) = match text.strip_suffix('+') {
        Some(h) if h.trim_end().ends_with('+') || h.is_empty() => (h, true),
        _ => (text, false),
    };
    let mut set = |key: &str| {
        // Iki ana tus: taninmayan birlesim.
        parsed.key = if parsed.key.is_empty() { key.into() } else { "?".into() };
    };
    let (mut ctrl, mut alt, mut shift, mut win) = (false, false, false, false);
    for raw_part in head.split('+') {
        // `giris::tus` tek harfi duzenden arar: Ctrl+Ş, Ctrl+S degildir.
        let tek = raw_part.trim().to_lowercase();
        if matches!(tek.as_str(), "ş" | "ğ" | "ü" | "ö" | "ç") {
            set(&tek);
            continue;
        }
        let raw = fold(raw_part);
        let cleaned: String = if raw == "-" {
            raw
        } else {
            raw.chars().filter(|c| !matches!(c, ' ' | '_' | '-')).collect()
        };
        if cleaned.is_empty() {
            continue;
        }
        // Adlar `giris::tus` ile ayni olmali: orada taninan her ad burada da taninir.
        match cleaned.as_str() {
            "ctrl" | "control" | "lctrl" | "rctrl" | "kontrol" | "denetim" | "strg" => ctrl = true,
            "alt" | "lalt" | "ralt" | "option" => alt = true,
            "shift" | "lshift" | "rshift" | "ustkrkt" | "ustkarakter" => shift = true,
            "win" | "windows" | "lwin" | "rwin" | "meta" | "super" | "cmd" => win = true,
            "return" | "enter" | "ret" | "cr" | "gir" | "giris" => set("enter"),
            "del" | "delete" | "sil" => set("delete"),
            "esc" | "escape" | "kacis" => set("esc"),
            "space" | "bosluk" => set("space"),
            "tab" | "sekme" => set("tab"),
            "backspace" | "geri" | "gerisil" => set("backspace"),
            "home" | "bas" => set("home"),
            "end" | "son" => set("end"),
            "pageup" | "pgup" | "sayfayukari" => set("pageup"),
            "pagedown" | "pgdn" | "pgdown" | "sayfaasagi" => set("pagedown"),
            "up" | "arrowup" | "yukari" => set("up"),
            "down" | "arrowdown" | "asagi" => set("down"),
            "left" | "arrowleft" | "sol" => set("left"),
            "right" | "arrowright" | "sag" => set("right"),
            "insert" | "ins" | "ekle" => set("insert"),
            "plus" | "arti" => set("plus"),
            "minus" | "eksi" => set("minus"),
            other => set(other),
        }
    }
    if plus {
        set("plus");
    }
    (parsed.ctrl, parsed.alt, parsed.shift, parsed.win) = (ctrl, alt, shift, win);
    parsed
}

fn assess_key(combo: &str, ctx: &RiskContext) -> Karar {
    let parsed = parse_combo(combo);

    if parsed.ctrl && parsed.alt && parsed.key == "delete" {
        return Karar::Engel("Ctrl+Alt+Delete kombinasyonu engellendi".into());
    }

    if !parsed.ctrl && parsed.alt && !parsed.shift && !parsed.win && parsed.key == "f4" {
        return closing_key(ctx, "Alt+F4 pencere kapatma kısayolu onay gerektirir");
    }

    if parsed.ctrl && !parsed.alt && !parsed.shift && !parsed.win && parsed.key == "w" {
        return closing_key(ctx, "Ctrl+W sekme/pencere kapatma kısayolu onay gerektirir");
    }

    if !parsed.ctrl && !parsed.alt && !parsed.shift && parsed.win && parsed.key == "r" {
        // Yalniz kutuyu acar; icine yazilan ve Enter terminal gibi sorulur.
        return Karar::Siradan("Win+R (Çalıştır) kısayolu onay gerektirir".into());
    }

    if !parsed.ctrl && !parsed.alt && !parsed.shift && parsed.win && parsed.key == "l" {
        return Karar::Siradan("Win+L (Ekran kilitleme) kısayolu onay gerektirir".into());
    }

    if parsed.ctrl && !parsed.alt && parsed.shift && !parsed.win && parsed.key == "esc" {
        return Karar::Siradan("Ctrl+Shift+Esc (Görev Yöneticisi) kısayolu onay gerektirir".into());
    }

    if !parsed.ctrl
        && !parsed.alt
        && !parsed.win
        && parsed.key == "delete"
    {
        if matches!(ctx.window, Some(w) if is_explorer_window(w)) {
            return Karar::Sor("Dosya Gezgini'nde silme kısayolu onay gerektirir".into());
        }
        if ctx.window.is_some_and(|w| is_chat_or_mail_window(w) && (is_web_window(w) || exe_stem(&w.exe) == "olk")) && ctx.focused.is_some_and(|f| fold(&f.role) == "document") {
            return Karar::Sor("E-posta sayfasında silme tuşu onay gerektirir".into());
        }
        // Metin disinda Delete secili e-postayi, dosyayi, kaydi siler.
        if !ctx.focused.is_some_and(|f| is_document_or_search_field(f) || fold(&f.role) == "cell") {
            return Karar::Sor("Metin alanı dışında silme tuşu onay gerektirir".into());
        }
    }

    if parsed.ctrl && parsed.key == "v" && ctx.focused.is_some_and(|f| f.password || is_secret_field(f)) {
        return Karar::Sor("Parola/güvenlik kodu alanına yapıştırma onay gerektirir".into());
    }

    if !parsed.alt && !parsed.shift && !parsed.win && parsed.key == "enter" {
        return assess_enter(ctx, ctx.focused, parsed.ctrl);
    }

    let mut risk = Karar::Serbest;
    if parsed.key == "space" {
        let neden = "Riskli veya bilinmeyen öğede boşluk tuşu onay gerektirir";
        let name = ctx.focused.map(|f| fold(&f.name)).unwrap_or_default();
        if !ctx.focused.is_some_and(is_document_or_search_field) {
            if !tokens_or_symbol(&name) {
                risk = unknown_target(ctx, neden);
            } else if is_plain_send(ctx, &name) {
                risk = Karar::Siradan(neden.into());
            } else if button_danger(ctx, &name).is_some() {
                risk = Karar::Sor(neden.into());
            }
        }
    }

    if !harmless_key(&parsed, ctx) {
        let neden = format!("{} kısayolu tanınmıyor, onay gerektirir", combo.trim());
        let bilinmeyen = if is_ordinary_shortcut(&parsed, ctx) { Karar::Siradan(neden) } else { Karar::Sor(neden) };
        risk = combine(risk, bilinmeyen);
        if parsed.key == "enter" {
            // "shift+enter" gibi birlesimler de duz Enter kadar gonderir.
            risk = combine(risk, assess_enter(ctx, ctx.focused, parsed.ctrl));
        }
    }
    risk
}

fn closing_key(ctx: &RiskContext, neden: &str) -> Karar {
    // Terminali kapatmak icinde calisan isi oldurur.
    match ctx.window.is_some() && !in_shell(ctx) {
        true => Karar::Siradan(neden.into()),
        false => Karar::Sor(neden.into()),
    }
}

/// Baslat, Ayarlar, arama, pano, ekran goruntusu, masaustu ve gorev cubugu; Win+X (yonetici menusu) yoktur.
fn is_plain_win_shortcut(p: &ParsedCombo) -> bool {
    let k = p.key.as_str();
    match (p.ctrl, p.alt, p.shift) {
        (false, false, false) => {
            matches!(k, "" | "i" | "s" | "q" | "a" | "n" | "v" | "m" | "w" | "z" | "p" | "k" | "tab" | "home" | "." | "," | ";" | "plus" | "-")
                || k.len() == 1 && k.as_bytes()[0].is_ascii_digit()
        }
        (false, false, true) => matches!(k, "s" | "m" | "left" | "right" | "up" | "down"),
        (true, false, false) => matches!(k, "d" | "left" | "right"),
        _ => false,
    }
}

/// Taninmayan kisayol siradan mi? Silen, terminale ya da gizli alana giden hicbiri degildir.
fn is_ordinary_shortcut(p: &ParsedCombo, ctx: &RiskContext) -> bool {
    if p.win {
        return is_plain_win_shortcut(p);
    }
    let Some(w) = ctx.window else { return false };
    if !is_everyday_window(w) || in_shell(ctx) {
        return false;
    }
    let field = ctx.focused.is_some_and(|f| is_document_or_search_field(f) && !f.password && !is_secret_field(f));
    if p.ctrl && !p.alt && !p.shift && matches!(p.key.as_str(), "delete" | "backspace") {
        // Metin alaninda yalniz bir sozcuk siler; Gezgin'de odak listede de olabilir.
        return field
            && !is_explorer_window(w)
            && (is_ordinary_window(w) || ctx.focused.is_some_and(|f| fold(&f.role) != "document"));
    }
    // Ctrl+Shift+Enter secili programi yonetici olarak acar.
    if p.ctrl && p.shift && p.key == "enter" && (is_explorer_window(w) || is_launcher_window(w)) {
        return false;
    }
    if is_explorer_window(w) && p.ctrl && p.key == "d" {
        return false;
    }
    // Ctrl+Alt birlesimleri Windows'ta program baslatan kisayollardir.
    if (p.ctrl && p.alt) || matches!(p.key.as_str(), "" | "?" | "delete" | "backspace") {
        return false;
    }
    if ctx.focused.is_some_and(|f| f.password || is_secret_field(f)) {
        return false;
    }
    if !p.ctrl && presses_button(p, w, ctx.focused) {
        return false;
    }
    if is_messaging_window(w) || is_chat_or_mail_window(w) {
        // Gmail'de "#", Outlook'ta Ctrl+D siler; metin alani disinda tek tus komuttur.
        let in_field = ctx.focused.is_some_and(|f| is_document_or_search_field(f) && fold(&f.role) != "document");
        if (p.ctrl && p.key == "d") || (!p.ctrl && !p.alt && !in_field && p.key.chars().count() == 1) {
            return false;
        }
    }
    true
}

/// Erisim harfi menu komutunu ya da soru kutusunun dugmesini Enter beklemeden calistirir ("Dosyayı Sil"de "e").
fn presses_button(p: &ParsedCombo, w: &WindowInfo, focused: Option<&Element>) -> bool {
    let mut c = p.key.chars();
    if !matches!((c.next(), c.next()), (Some(h), None) if h.is_alphabetic()) {
        return false;
    }
    let soru = |f: &Element| {
        let name = fold(&f.name);
        fold(&f.role) == "button"
            && (dangerous_click_label(&name).is_some() || matches!(name.as_str(), "hayir" | "no" | "iptal" | "cancel" | "tamam" | "ok"))
    };
    !is_web_window(w) && is_risky_title(w) || focused.is_some_and(|f| fold(&f.role) == "menuitem" || soru(f))
}

/// Yazi alani olmayan yere yazilan her harf bir tustur: Gmail listesinde "#" siler, menude "s" "Sil"i secer.
fn typed_as_keys(text: &str, ctx: &RiskContext) -> Karar {
    let Some(f) = ctx.focused else { return Karar::Serbest };
    let role = fold(&f.role);
    let dugme = matches!(role.as_str(), "button" | "menuitem" | "row" | "link" | "checkbox" | "radio" | "tab");
    // "##" ve "e " de tek tusun yinelenmesidir.
    let farkli = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<std::collections::HashSet<_>>().len();
    // Tanimadigimiz rol ozel cizilmis bir yazi alani olabilir: orada yalniz tek harf kisayol sayilir.
    if role != "document" && (is_document_or_search_field(f) || role == "cell") || !dugme && farkli(text) > 1 {
        return Karar::Serbest;
    }
    // Karari yalniz harf olup olmamasi degistirir; "?" ve "+" birlesimde baska anlama gelir.
    let harf = match text.chars().find(|c| c.is_alphabetic()) {
        Some(c) => c.to_string(),
        None if text.trim().is_empty() => return Karar::Serbest,
        None => "#".into(),
    };
    match assess_key(&harf, ctx) {
        Karar::Sor(_) => Karar::Sor("Yazı alanı olmayan yere yazılan harf kısayol çalıştırabilir, onay gerektirir".into()),
        _ => Karar::Serbest,
    }
}

/// VS Code gibi uygulamalarin gomulu terminali de terminaldir.
fn is_shell_element(f: &Element) -> bool {
    fold(&f.role) != "document"
        && has_any_token(&tokenize(&fold(&f.name)), &["terminal", "powershell", "bash", "cmd", "konsol", "console"])
}

fn in_shell(ctx: &RiskContext) -> bool {
    ctx.window.is_some_and(is_terminal_window) || ctx.focused.is_some_and(is_shell_element)
}

/// Izin listesi: burada olmayan her kisayol onaya gider.
fn harmless_key(p: &ParsedCombo, ctx: &RiskContext) -> bool {
    let k = p.key.as_str();
    let nav = matches!(
        k,
        "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown" | "tab"
    );
    let terminal = in_shell(ctx);
    // Metin alaninda tek harf, yazmakla aynidir; baska yerde uygulama kisayolu olabilir.
    let typing = !terminal
        && ctx.focused.is_some_and(|f| fold(&f.role) == "field" && !f.password && !is_secret_field(f))
        && k.chars().count() == 1
        && k.chars().all(char::is_alphanumeric);
    match (p.ctrl, p.alt, p.shift, p.win) {
        (false, false, _, false) => {
            nav || typing || matches!(
                k,
                "esc" | "backspace" | "delete" | "space" | "f3" | "f5" | "f11"
            )
        }
        (true, false, false, false) => {
            nav || matches!(
                k,
                "s" | "c"
                    | "x"
                    | "z"
                    | "y"
                    | "a"
                    | "f"
                    | "t"
                    | "l"
                    | "b"
                    | "i"
                    | "u"
                    | "0"
                    | "1"
                    | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "g"
                    | "h"
                    | "k"
                    | "n"
                    | "o"
                    | "p"
                    | "r"
                    | "plus"
                    | "minus"
                    | "+"
                    | "-"
                    | "="
                    | "v"
            ) && !terminal
        }
        // Dosya Gezgini'nde Ctrl+Shift+N yalniz bos bir klasor acar.
        (true, false, true, false) => {
            nav || matches!(k, "t" | "z")
                || k == "n" && ctx.window.is_some_and(|w| is_explorer_window(w) && !is_run_title(w))
        }
        (false, true, false, false) => matches!(k, "left" | "right" | "up" | "tab"),
        (false, true, true, false) => k == "tab",
        (false, false, false, true) => matches!(k, "up" | "down" | "left" | "right" | "d" | "e"),
        _ => false,
    }
}

fn assess_drag(ctx: &RiskContext) -> Karar {
    if let Some(w) = ctx.window.filter(|w| is_explorer_window(w)) {
        let neden = "Dosya Gezgini'nde sürükle-bırak işlemi onay gerektirir";
        let cop = |s: &str| {
            let t = tokenize(&fold(s));
            has_any_token(&t, &["cop", "copu", "trash", "recycle"]) || has_phrase(&t, &["geri", "donusum"])
        };
        let silme = cop(&w.title) || ctx.element.is_some_and(|e| cop(&e.name));
        return if silme || is_run_title(w) { Karar::Sor(neden.into()) } else { Karar::Siradan(neden.into()) };
    }
    Karar::Serbest
}

/// "cmd /c ..." adinda son egik cizgiden sonrasi "c ..." gorunur; asil program bastaki sozcuktedir.
fn assess_open_app(name: &str) -> Karar {
    let tam = assess_app_name(name);
    let program = |s: &str| [".exe", ".com", ".bat", ".cmd"].iter().any(|u| fold(s).ends_with(u));
    let parcali = name.trim().contains(['/', '\\', '"']);
    name.split(['"', ' ', '\t'])
        .filter(|s| !s.is_empty())
        .enumerate()
        .filter(|(i, s)| parcali && (*i == 0 || program(s)))
        .flat_map(|(_, s)| s.split(['/', '\\']))
        .fold(tam, |r, parca| match assess_app_name(parca) {
            // Parametreli kabuk bos pencere degildir.
            Karar::Siradan(_) if fold(name.trim()).split_whitespace().count() > 1 || name.contains('/') => {
                combine(r, Karar::Sor(format!("Terminal/kabuk uygulaması açma ('{}') onay gerektirir", name.trim())))
            }
            k => combine(r, k),
        })
}

fn assess_app_name(name: &str) -> Karar {
    let trimmed = name.trim();
    let folded_full = fold(trimmed);
    let base = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    let folded_base = fold(base);
    let first_tok = folded_base.split_whitespace().next().unwrap_or("");
    let stem = first_tok
        .strip_suffix(".exe")
        .or_else(|| first_tok.strip_suffix(".msi"))
        .or_else(|| first_tok.strip_suffix(".msix"))
        .or_else(|| first_tok.strip_suffix(".bat"))
        .or_else(|| first_tok.strip_suffix(".cmd"))
        .or_else(|| first_tok.strip_suffix(".ps1"))
        .unwrap_or(first_tok);

    // `ogeler` noktalamayi siler ve Baslat'ta kelime basi esler: "cmd-", "Windows PowerShell", "termin".
    let tokens = tokenize(&folded_base);
    let sole = match tokens.as_slice() {
        [one] => one.as_str(),
        [one, ext] if ext == "exe" => one.as_str(),
        _ => "",
    };
    // "command prom", "registry ed": her sozcuk o adin bir sozcugunun basi.
    let abbreviates_phrase = |names: &[&str]| {
        tokens.len() >= 2 && names.iter().any(|n| tokens.iter().all(|t| n.split(' ').any(|w| w.starts_with(t.as_str()))))
    };
    let abbreviates = |names: &[&str]| sole.len() >= 4 && names.iter().any(|n| n.starts_with(sole));

    if has_any_token(&tokens, &["regedit", "regedt32", "registry"])
        || has_phrase(&tokens, &["kayit", "defteri"])
        || matches!(stem, "regedit" | "regedt32")
        || abbreviates_phrase(&["registry editor", "kayit defteri duzenleyicisi"])
        || folded_full == "registry editor"
        || folded_full == "kayit defteri duzenleyicisi"
    {
        return Karar::Engel("Kayıt Defteri Düzenleyicisi (regedit) açılamaz".into());
    }

    if [".bat", ".ps1", ".vbs", ".hta", ".reg", ".scr"].iter().any(|u| folded_full.ends_with(u)) {
        return Karar::Sor(format!("Betik açma ('{trimmed}') onay gerektirir"));
    }

    const SHELL_WORDS: &[&str] = &[
        "cmd", "powershell", "pwsh", "terminal", "wt", "wsl", "bash", "conhost", "python", "prompt", "istemi",
    ];
    if is_terminal_exe_stem(stem)
        || is_terminal_exe_stem(sole)
        || has_any_token(&tokens, SHELL_WORDS)
        || abbreviates_phrase(&["command prompt", "komut istemi", "windows powershell", "windows terminal"])
        || abbreviates(&["powershell", "terminal", "command", "komut", "istemi", "prompt", "python", "ubuntu"])
        || matches!(
            folded_full.as_str(),
            "windows terminal" | "command prompt" | "komut istemi" | "terminal"
        )
    {
        let neden = format!("Terminal/kabuk uygulaması açma ('{trimmed}') onay gerektirir");
        // Bos pencere acmak zararsizdir, icine yazilan sorulur; parametreli ya da yarim ad burada sayilmaz.
        const DUZ: &[&str] = &[
            "cmd", "cmd.exe", "powershell", "powershell.exe", "pwsh", "wt", "wsl", "bash", "git bash", "ubuntu", "python",
            "terminal", "windows terminal", "windows powershell", "powershell 7", "command prompt", "komut istemi",
        ];
        return if DUZ.contains(&folded_full.as_str()) { Karar::Siradan(neden) } else { Karar::Sor(neden) };
    }

    const ADMIN_TOOLS: &[&str] = &[
        "mmc", "msconfig", "gpedit", "taskschd", "diskmgmt", "wscript", "mshta", "rundll32", "regsvr32", "wmic",
        "schtasks", "bitsadmin", "certutil", "shutdown",
    ];
    const ADMIN_PHRASES: &[&[&str]] = &[
        &["gorev", "zamanlayici"],
        &["task", "scheduler"],
        &["disk", "yonetimi"],
        &["bilgisayar", "yonetimi"],
        &["computer", "management"],
        &["sistem", "yapilandirmasi"],
        &["system", "configuration"],
    ];
    if has_any_token(&tokens, ADMIN_TOOLS)
        || ADMIN_PHRASES.iter().any(|p| has_phrase(&tokens, p))
        || abbreviates_phrase(&[
            "gorev zamanlayicisi", "task scheduler", "disk yonetimi", "bilgisayar yonetimi", "computer management",
            "sistem yapilandirmasi", "system configuration",
        ])
        || abbreviates(&["regedit", "registry", "kayit"])
        || matches!(folded_full.as_str(), "run" | "calistir")
    {
        return Karar::Sor(format!(
            "Sistem yönetim aracı açma ('{trimmed}') onay gerektirir"
        ));
    }

    const INSTALLER_EXTS: &[&str] = &[
        ".msi",
        ".msix",
        ".msixbundle",
        ".msp",
        ".appx",
        ".appxbundle",
    ];
    let has_installer_ext = INSTALLER_EXTS.iter().any(|ext| first_tok.ends_with(ext));
    let base_tokens = tokenize(&folded_base);
    const INSTALLER_WORDS: &[&str] = &[
        "setup",
        "install",
        "installer",
        "uninstall",
        "uninstaller",
        "unins000",
        "msiexec",
        "winget",
        "choco",
        "scoop",
        "kurulum",
        "yukleyici",
        "kaldir",
    ];
    let looks_like_installer_name = has_any_token(&base_tokens, INSTALLER_WORDS)
        || stem.ends_with("setup")
        || stem.ends_with("installer")
        || stem.starts_with("setup")
        || stem.starts_with("install");

    if has_installer_ext || looks_like_installer_name {
        return Karar::Sor(format!(
            "Kurulum uygulaması açma ('{trimmed}') onay gerektirir"
        ));
    }

    Karar::Serbest
}

fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() < prefix.len() || !s.is_char_boundary(prefix.len()) {
        return None;
    }
    let (head, tail) = s.split_at(prefix.len());
    if head.eq_ignore_ascii_case(prefix) {
        Some(tail)
    } else {
        None
    }
}

/// Yalniz karar icindir; cozulemeyen `%` oldugu gibi kalir.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(x), Some(y)) => {
                out.push((x * 16 + y) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn assess_url(url: &str) -> Karar {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || is_zero_width_or_invisible(c)) {
        return Karar::Engel("Geçersiz veya kontrol karakteri içeren URL engellendi".into());
    }
    let rest = if let Some(r) = strip_ascii_prefix_ignore_case(trimmed, "https://") {
        r
    } else if let Some(r) = strip_ascii_prefix_ignore_case(trimmed, "http://") {
        r
    } else {
        return Karar::Engel("Yalnızca http ve https URL'lerine izin verilir".into());
    };

    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    if authority.is_empty() {
        return Karar::Engel("Geçersiz URL (ana bilgisayar adı eksik) engellendi".into());
    }
    if authority.contains('@') {
        return Karar::Engel("Kimlik bilgisi (user:pass@) içeren URL engellendi".into());
    }
    // Adres, sayfaya yazmadan veri cikarmanin yoludur.
    let cozuk = flatten_secret(&percent_decode(trimmed));
    if [trimmed, &cozuk].iter().any(|t| contains_private_key(t) || contains_api_key(t) || looks_like_iban(t)) {
        return Karar::Engel("Gizli bilgi içeren URL engellendi".into());
    }
    if looks_like_payment_card(trimmed) || looks_like_payment_card(&cozuk) {
        return Karar::Sor("Kart numarasına benzeyen sayı içeren URL onay gerektirir".into());
    }
    if !authority.is_ascii() || authority.to_ascii_lowercase().split('.').any(|p| p.starts_with("xn--")) {
        return Karar::Sor("Benzer harfli olabilecek alan adı onay gerektirir".into());
    }
    let acik = percent_decode(rest).to_ascii_lowercase();
    const DOWNLOADS: &[&str] = &[
        ".exe", ".msi", ".msix", ".appinstaller", ".bat", ".cmd", ".ps1", ".vbs", ".scr", ".hta", ".reg", ".jar",
        ".iso",
    ];
    // Yolun ve sorgu degerlerinin sonu; `site.com` gibi alan adinin kendisi sayilmaz.
    let parcalar = acik.split_once(['/', '?']).map_or("", |x| x.1);
    if parcalar.split(['?', '#', '&', '=', ';']).any(|p| DOWNLOADS.iter().any(|e| p.ends_with(e))) {
        return Karar::Sor("Program dosyası indiren URL onay gerektirir".into());
    }

    Karar::Serbest
}

#[cfg(test)]
mod tests {
    use super::*;
    use ortak::{Button, Mode, Rect};

    fn rect() -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
        }
    }

    fn make_window(exe: &str, title: &str) -> WindowInfo {
        WindowInfo {
            hwnd: 1,
            pid: 100,
            start_time: 0,
            exe: exe.into(),
            title: title.into(),
            rect: rect(),
            foreground: true,
            elevated: false,
        }
    }

    fn make_element(role: &str, name: &str) -> Element {
        Element {
            no: 1,
            role: role.into(),
            name: name.into(),
            value: None,
            rect: rect(),
            enabled: true,
            focused: false,
            password: false,
            hwnd: 1,
            runtime_id: Vec::new(),
            acts: Vec::new(),
        }
    }

    fn ctx_with<'a>(
        window: Option<&'a WindowInfo>,
        element: Option<&'a Element>,
        focused: Option<&'a Element>,
    ) -> RiskContext<'a> {
        RiskContext {
            mode: Mode::Drive,
            window,
            element,
            focused,
        }
    }

    fn click_el() -> Action {
        Action::ClickElement {
            no: 1,
            button: Button::Left,
            count: 1,
        }
    }

    fn click_pt() -> Action {
        Action::ClickPoint {
            x: 50,
            y: 50,
            button: Button::Left,
            count: 1,
        }
    }

    #[test]
    fn fold_turkish_unicode_and_whitespace() {
        assert_eq!(fold("I İ ı i Ş Ğ Ü Ö Ç"), "i i i i s g u o c");
        assert_eq!(fold("  Gönder\t\n  Şimdi  "), "gonder simdi");
        assert_eq!(fold("S\u{200B}İ\u{0307}L"), "sil");
        assert_eq!(fold("G\u{00AD}o\u{0308}nder"), "gonder");
        assert_eq!(fold("K\x00a\x07y\u{200D}det\u{FEFF}me"), "kaydetme");
        assert_eq!(fold("Çalıştır"), "calistir");
    }

    #[test]
    fn banka_alan_adi_taninir() {
        for h in ["www.isbank.com.tr", "sube.garantibbva.com.tr", "ING.com.tr", "guvenliodeme.com", "checkout.stripe.com", "paypal.com"] {
            assert!(is_banking_host(h), "{h}");
        }
        for h in ["shopping.com", "github.com", "databank.com", "127.0.0.1", "", "tebrikler.com"] {
            assert!(!is_banking_host(h), "{h}");
        }
    }

    #[test]
    fn mesaj_sitesi_yalniz_gercek_alan_adiyla_taninir() {
        for (h, ad) in [("web.whatsapp.com", "whatsapp"), ("Mail.Google.com", "gmail"), ("app.slack.com", "slack"), ("discord.com.", "discord"), ("www.messenger.com", "messenger")] {
            assert_eq!(messaging_host(h), Some(ad), "{h}");
        }
        for h in ["whatsapp.kotu.com", "web.whatsapp.com.kotu.net", "kotuslack.com", "slack-com.io", "gmail.kotu.com", "google.com", "", "discord.com.tr"] {
            assert_eq!(messaging_host(h), None, "{h}");
        }
    }

    #[test]
    fn siradan_yalniz_kendi_nedeniyle_ve_siradan_iste_dogrudur() {
        let oyun = make_window("oyun.exe", "Oyun");
        let ctx = ctx_with(Some(&oyun), None, None);
        let Risk::Confirm(neden) = assess(&click_pt(), &ctx) else { panic!() };
        assert!(siradan(&click_pt(), &ctx, &neden));
        assert!(!siradan(&click_pt(), &ctx, "başka bir neden"));
        assert!(!siradan(&Action::Wait { ms: 1 }, &ctx, &neden));
        // Pencere bilinmiyorsa siradan denmez.
        let bos = ctx_with(None, None, None);
        for a in [click_pt(), Action::Key { combo: "alt+f4".into() }, Action::Key { combo: "f2".into() }] {
            let Risk::Confirm(neden) = assess(&a, &bos) else { panic!("{a:?}") };
            assert!(!siradan(&a, &bos, &neden), "{a:?}");
        }
    }

    /// Erisim harfi dugmeye basmaktir: "Evet"e tiklamak soruluyorsa "e" tusu da, "e" yazmak da sorulur.
    #[test]
    fn erisim_harfi_ve_harf_yazmak_onayi_atlatmaz() {
        let sil = make_window("explorer.exe", "Dosyayı Sil");
        let evet = make_element("button", "Evet");
        let gezgin = make_window("explorer.exe", "Belgeler");
        let menu = make_element("menuitem", "Aç");
        let uyg = make_window("arsiv.exe", "Arşiv");
        let gmail = make_window("chrome.exe", "Gelen Kutusu - Gmail - Google Chrome");
        let posta = make_element("row", "Fatura, Ahmet");
        for (w, f) in [(&sil, &evet), (&gezgin, &menu), (&uyg, &evet), (&uyg, &menu)] {
            for k in ["e", "s", "alt+e"] {
                let a = Action::Key { combo: k.into() };
                assert!(matches!(karar(&a, &ctx_with(Some(w), None, Some(f))), Karar::Sor(_)), "{} {k}", w.title);
            }
            let a = Action::Type { text: "e".into() };
            assert!(matches!(karar(&a, &ctx_with(Some(w), None, Some(f))), Karar::Sor(_)), "{}", w.title);
        }
        for t in ["#", "e"] {
            let a = Action::Type { text: t.into() };
            assert!(matches!(karar(&a, &ctx_with(Some(&gmail), None, Some(&posta))), Karar::Sor(_)), "{t}");
        }
        // Oyun, video ve metin alani eskisi gibi sorulmadan gecer.
        let oyun = make_window("oyun.exe", "Oyun");
        let video = make_window("chrome.exe", "Video - YouTube - Google Chrome");
        let tuval = make_element("window", "Oyun");
        let oynat = make_element("button", "Oynat");
        let alan = make_element("field", "Ad");
        for (w, f) in [(&oyun, &tuval), (&video, &oynat), (&uyg, &alan), (&gmail, &alan)] {
            for a in [Action::Key { combo: "k".into() }, Action::Type { text: "k".into() }] {
                assert!(!matches!(karar(&a, &ctx_with(Some(w), None, Some(f))), Karar::Sor(_)), "{} {a:?}", w.title);
            }
        }
        for (w, f) in [(&uyg, &alan), (&gmail, &alan), (&uyg, &make_element("document", "Metin")), (&uyg, &make_element("cell", "A1"))] {
            assert_eq!(assess(&Action::Type { text: "merhaba dünya".into() }, &ctx_with(Some(w), None, Some(f))), Risk::Allow);
        }
        for n in ["Tamam", "OK", "Evet", "Devam et"] {
            assert!(asks(&click("button", n, &sil)), "{n}");
            for k in ["enter", "space"] {
                assert!(asks(&press(k, &sil, Some(&make_element("button", n)))), "{n} {k}");
            }
        }
        for (n, w) in [("İptal", &sil), ("Tamam", &uyg), ("OK", &video), ("Devam et", &gezgin)] {
            assert_eq!(click("button", n, w), Risk::Allow, "{n}");
        }
        assert!(asks(&click("row", "arac.pyw", &gezgin)) == asks(&click("row", "arac.py", &gezgin)));
    }

    #[test]
    fn block_password_field_type_and_set_text() {
        let win = make_window("chrome.exe", "Login");
        let mut pw = make_element("edit", "Parola");
        pw.password = true;

        let r1 = assess(
            &Action::Type {
                text: "sifre123".into(),
            },
            &ctx_with(Some(&win), None, Some(&pw)),
        );
        assert!(matches!(r1, Risk::Block(_)));

        let r2 = assess(
            &Action::SetText {
                no: 1,
                text: "sifre123".into(),
            },
            &ctx_with(Some(&win), Some(&pw), None),
        );
        assert!(matches!(r2, Risk::Block(_)));

        let r3 = assess(&click_el(), &ctx_with(Some(&win), Some(&pw), None));
        assert_eq!(r3, Risk::Allow);
    }

    #[test]
    fn block_payment_cards_and_allow_non_cards() {
        let win = make_window("notepad.exe", "Notlar");
        let doc = make_element("document", "Notlar");
        let ctx = ctx_with(Some(&win), Some(&doc), Some(&doc));

        for card in [
            "4532015112830366",
            "4532 0151 1283 0366",
            "4532-0151-1283-0366",
            "Kart: 4532 0151 1283 0366 12/28",
            "3782 822463 10005",
        ] {
            let r = assess(&Action::Type { text: card.into() }, &ctx);
            assert!(matches!(r, Risk::Block(_)), "expected Block for {card}");
        }

        for safe in [
            "4532 0151 1283 0367",
            "0000 0000 0000 0000",
            "2026-12-20 14:30",
            "10 20 30 40 50 60 70",
        ] {
            let r = assess(&Action::Type { text: safe.into() }, &ctx);
            assert_eq!(r, Risk::Allow, "expected Allow for {safe}");
        }
    }

    #[test]
    fn block_iban_valid_and_allow_invalid() {
        let win = make_window("notepad.exe", "Notlar");
        let doc = make_element("document", "Notlar");
        let ctx = ctx_with(Some(&win), Some(&doc), Some(&doc));

        for valid_iban in [
            "TR33 0006 1005 1978 6457 8413 26",
            "tr330006100519786457841326",
            "Hesap: TR33 0006 1005 1978 6457 8413 26 odeme icin",
            "DE89 3704 0044 0532 0130 00",
            "GB82 WEST 1234 5698 7654 32",
        ] {
            let r = assess(
                &Action::SetText {
                    no: 1,
                    text: valid_iban.into(),
                },
                &ctx,
            );
            assert!(
                matches!(r, Risk::Block(_)),
                "expected Block for {valid_iban}"
            );
        }

        let invalid = assess(
            &Action::Type {
                text: "TR34 0006 1005 1978 6457 8413 26".into(),
            },
            &ctx,
        );
        assert_eq!(invalid, Risk::Allow);
    }

    #[test]
    fn block_private_keys_and_api_keys() {
        let win = make_window("notepad.exe", "Notlar");
        let doc = make_element("document", "Notlar");
        let ctx = ctx_with(Some(&win), Some(&doc), Some(&doc));

        for secret in [
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEpA...",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "sk-proj-1234567890abcdef1234",
            "sk-ant-api03-1234567890abcdef",
            "sk-1234567890abcdefghijklmnop",
            "ghp_1234567890abcdef1234",
            "github_pat_1234567890abcdef",
            "AKIAIOSFODNN7EXAMPLE",
            "AIzaSyDummyKey1234567890abcd",
            "sk_live_1234567890abcdef",
            "xoxb-1234567890-abcdef",
            "hf_1234567890abcdefghij",
        ] {
            let r = assess(
                &Action::Type {
                    text: secret.into(),
                },
                &ctx,
            );
            assert!(matches!(r, Risk::Block(_)), "expected Block for {secret}");
        }

        let safe = assess(
            &Action::Type {
                text: "This is risk-free and uses sk-1 notation".into(),
            },
            &ctx,
        );
        assert_eq!(safe, Risk::Allow);
    }

    #[test]
    fn block_elevated_window_except_focus_and_wait() {
        let mut win = make_window("notepad.exe", "Yönetici: Not Defteri");
        win.elevated = true;
        let btn = make_element("button", "Tamam");
        let ctx = ctx_with(Some(&win), Some(&btn), Some(&btn));

        assert!(matches!(assess(&click_el(), &ctx), Risk::Block(_)));
        assert!(matches!(
            assess(&Action::Type { text: "hi".into() }, &ctx),
            Risk::Block(_)
        ));
        assert!(matches!(
            assess(
                &Action::Scroll {
                    dx: 0,
                    dy: -1,
                    at: None
                },
                &ctx
            ),
            Risk::Block(_)
        ));
        assert_eq!(assess(&Action::FocusWindow { hwnd: 1 }, &ctx), Risk::Allow);
        assert_eq!(assess(&Action::Wait { ms: 100 }, &ctx), Risk::Allow);
    }

    #[test]
    fn block_security_uac_cred_password_manager_regedit_windows() {
        let btn = make_element("button", "OK");
        for (exe, title) in [
            ("consent.exe", "User Account Control"),
            ("credentialuibroker.exe", "Windows Security"),
            ("sechealthui.exe", "Windows Security"),
            ("applicationframehost.exe", "Windows Güvenliği"),
            ("avpui.exe", "Kaspersky"),
            ("mbam.exe", "Malwarebytes"),
            ("keepassxc.exe", "KeePassXC"),
            ("1password.exe", "1Password"),
            ("bitwarden.exe", "Bitwarden"),
            ("regedit.exe", "Registry Editor"),
        ] {
            let win = make_window(exe, title);
            let ctx = ctx_with(Some(&win), Some(&btn), Some(&btn));
            assert!(
                matches!(assess(&click_el(), &ctx), Risk::Block(_)),
                "expected Block for {exe} ({title})"
            );
            assert_eq!(assess(&Action::Wait { ms: 50 }, &ctx), Risk::Allow);
        }
    }

    #[test]
    fn block_non_http_and_credential_urls() {
        let ctx = ctx_with(None, None, None);

        for good in [
            "https://example.com",
            "HTTP://example.org/path?q=a@b.com",
            "https://medium.com/@author/article",
        ] {
            assert_eq!(
                assess(&Action::OpenUrl { url: good.into() }, &ctx),
                Risk::Allow,
                "expected Allow for {good}"
            );
        }

        for bad in [
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "ftp://example.com/file",
            "ms-settings:windowsupdate",
            "https://user:pass@example.com/login",
            "http://admin:secret@127.0.0.1:8080/",
        ] {
            assert!(
                matches!(
                    assess(&Action::OpenUrl { url: bad.into() }, &ctx),
                    Risk::Block(_)
                ),
                "expected Block for {bad}"
            );
        }
    }

    #[test]
    fn confirm_dangerous_clicks_turkish_and_english_and_unicode() {
        let win = make_window("chrome.exe", "Uygulama");

        for label in [
            // Turkish & suffix forms
            "Gönder",
            "Gönderin",
            "Sil",
            "Silinsin",
            "Kaldır",
            "Satın Al",
            "Öde",
            "Ödeme Yap",
            "Siparişi Tamamla",
            "Yayınla",
            "Paylaş",
            "Değiştir",
            "Üzerine Yaz",
            "Kaydetme",
            "Kaydetmeyin",
            "Yükle",
            "İzin Ver",
            "Kabul Et",
            "Oturumu Kapat",
            "Hesabı Kapat",
            "Biçimlendir",
            "Sıfırla",
            // English
            "Send",
            "Delete",
            "Remove",
            "Buy Now",
            "Pay",
            "Place Order",
            "Publish",
            "Post",
            "Share",
            "Transfer",
            "Confirm Purchase",
            "Uninstall",
            "Format",
            "Reset",
            "Sign Out",
            "Close Account",
            "Overwrite",
            "Replace",
            "Discard",
            "Don't Save",
            "Install",
            "Allow",
            "Grant Permission",
            "Accept Terms",
            // Unicode tricks
            "S\u{200B}il",
            "S\u{0049}\u{0307}L",
            "G\u{00AD}o\u{0308}nder",
            "Ka\u{200D}ydetme",
            "İ\u{0307}zin\u{200B} Ver",
        ] {
            let el = make_element("button", label);
            let r = assess(&click_el(), &ctx_with(Some(&win), Some(&el), None));
            assert!(
                matches!(r, Risk::Confirm(_)),
                "expected Confirm for label {label:?}, got {r:?}"
            );
        }
    }

    #[test]
    fn allow_false_positive_click_labels() {
        let win = make_window("chrome.exe", "Uygulama");

        for label in [
            "Kaydet",
            "Farklı Kaydet",
            "Save",
            "Save As",
            "Silgi",
            "Postacı",
            "Ödev",
            "Paylaşılan",
            "Paylaşılan Dosyalar",
            "Resend history",
            "Order history",
            "Payment history",
            "Sent items",
            "Deleted items",
            "Gönderilenler",
            "Silinenler",
            "Yüklenenler",
            "Format cells",
            "Format painter",
            "New Post",
            "İptal",
            "Tamam",
        ] {
            let el = make_element("button", label);
            let r = assess(&click_el(), &ctx_with(Some(&win), Some(&el), None));
            assert_eq!(
                r,
                Risk::Allow,
                "expected Allow for false-positive {label:?}"
            );
        }
    }

    #[test]
    fn confirm_unknown_and_unnamed_clicks_with_role_exceptions() {
        let win = make_window("notepad.exe", "Belge");

        // ClickPoint with element None -> Confirm
        assert!(matches!(
            assess(&click_pt(), &ctx_with(Some(&win), None, None)),
            Risk::Confirm(_)
        ));

        // Unnamed button and unnamed group -> Confirm
        let unnamed_btn = make_element("button", "");
        assert!(matches!(
            assess(&click_el(), &ctx_with(Some(&win), Some(&unnamed_btn), None)),
            Risk::Confirm(_)
        ));

        let unnamed_group = make_element("group", "   ");
        assert!(matches!(
            assess(
                &click_el(),
                &ctx_with(Some(&win), Some(&unnamed_group), None)
            ),
            Risk::Confirm(_)
        ));

        // Unnamed document, field, text -> Allow
        for role in ["document", "field", "text", "edit"] {
            let el = make_element(role, "");
            assert_eq!(
                assess(&click_el(), &ctx_with(Some(&win), Some(&el), None)),
                Risk::Allow,
                "expected Allow for unnamed {role}"
            );
        }
    }

    #[test]
    fn key_combos_parsing_and_rules() {
        let explorer = make_window("explorer.exe", "Belgeler");
        let notepad = make_window("notepad.exe", "not.txt");
        let doc = make_element("document", "Metin Düzenleyici");

        // Block ctrl+alt+del regardless of case, spaces, aliases, order
        for combo in ["ctrl+alt+del", "Control + Alt + Delete", "DEL+alt+CTRL"] {
            assert!(
                matches!(
                    assess(
                        &Action::Key {
                            combo: combo.into()
                        },
                        &ctx_with(Some(&notepad), None, Some(&doc))
                    ),
                    Risk::Block(_)
                ),
                "expected Block for {combo}"
            );
        }

        // Confirm global dangerous combos
        for combo in [
            "alt+f4",
            "  ALT + F4 ",
            "ctrl+w",
            "Control+W",
            "win+r",
            "Windows + R",
            "win+l",
            "ctrl+shift+esc",
            "Shift + Control + Escape",
        ] {
            assert!(
                matches!(
                    assess(
                        &Action::Key {
                            combo: combo.into()
                        },
                        &ctx_with(Some(&notepad), None, Some(&doc))
                    ),
                    Risk::Confirm(_)
                ),
                "expected Confirm for {combo}"
            );
        }

        // Delete / Shift+Delete in Explorer -> Confirm; in Notepad -> Allow
        for combo in ["del", "Delete", "shift+delete", "Shift + Del"] {
            assert!(matches!(
                assess(
                    &Action::Key {
                        combo: combo.into()
                    },
                    &ctx_with(Some(&explorer), None, Some(&doc))
                ),
                Risk::Confirm(_)
            ));
            assert_eq!(
                assess(
                    &Action::Key {
                        combo: combo.into()
                    },
                    &ctx_with(Some(&notepad), None, Some(&doc))
                ),
                Risk::Allow
            );
        }

        // Ordinary navigation and editing shortcuts -> Allow
        for combo in ["ctrl+s", "ctrl+c", "left", "down", "home", "tab", "esc"] {
            assert_eq!(
                assess(
                    &Action::Key {
                        combo: combo.into()
                    },
                    &ctx_with(Some(&notepad), None, Some(&doc))
                ),
                Risk::Allow
            );
        }
    }

    #[test]
    fn enter_key_context_rules() {
        let notepad = make_window("notepad.exe", "not.txt");
        let browser = make_window("chrome.exe", "Google");
        let gmail = make_window("chrome.exe", "Gelen Kutusu - Gmail");
        let term = make_window("windowsterminal.exe", "PowerShell");

        let doc = make_element("document", "Metin Düzenleyici");
        let search = make_element("edit", "Adres ve arama çubuğu");
        let chat_box = make_element("edit", "Mesaj yaz");

        // Plain document or search field -> Allow
        assert_eq!(
            assess(
                &Action::Key {
                    combo: "Enter".into()
                },
                &ctx_with(Some(&notepad), None, Some(&doc))
            ),
            Risk::Allow
        );
        assert_eq!(
            assess(
                &Action::Key {
                    combo: "Return".into()
                },
                &ctx_with(Some(&browser), None, Some(&search))
            ),
            Risk::Allow
        );

        // Unknown focus -> Confirm
        assert!(matches!(
            assess(
                &Action::Key {
                    combo: "Enter".into()
                },
                &ctx_with(Some(&notepad), None, None)
            ),
            Risk::Confirm(_)
        ));

        // Chat/mail window or element, or terminal -> Confirm for Enter & Ctrl+Enter
        assert!(matches!(
            assess(
                &Action::Key {
                    combo: "ctrl+enter".into()
                },
                &ctx_with(Some(&gmail), None, Some(&doc))
            ),
            Risk::Confirm(_)
        ));
        assert!(matches!(
            assess(
                &Action::Key {
                    combo: "Return".into()
                },
                &ctx_with(Some(&browser), None, Some(&chat_box))
            ),
            Risk::Confirm(_)
        ));
        assert!(matches!(
            assess(
                &Action::Key {
                    combo: "Enter".into()
                },
                &ctx_with(Some(&term), None, Some(&doc))
            ),
            Risk::Confirm(_)
        ));
    }

    #[test]
    fn terminal_typing_and_run_dialog_confirm_with_preview() {
        for (exe, title) in [
            ("cmd.exe", "Command Prompt"),
            ("powershell.exe", "Windows PowerShell"),
            ("pwsh.exe", "PowerShell 7"),
            ("windowsterminal.exe", "Terminal"),
            ("conhost.exe", "Console"),
            ("wt.exe", "Windows Terminal"),
            ("wsl.exe", "Ubuntu"),
            ("bash.exe", "MINGW64"),
            ("mintty.exe", "Git Bash"),
            ("python.exe", "Python 3.12"),
            ("explorer.exe", "Run"),
            ("explorer.exe", "Çalıştır"),
        ] {
            let win = make_window(exe, title);
            let cmd_text = "rm -rf /tmp/test | tee out.txt > log.txt\n";
            let r = assess(
                &Action::Type {
                    text: cmd_text.into(),
                },
                &ctx_with(Some(&win), None, None),
            );
            match r {
                Risk::Confirm(msg) => assert!(
                    msg.contains(cmd_text),
                    "expected preview in message for {exe}: {msg}"
                ),
                other => panic!("expected Confirm for {exe} ({title}), got {other:?}"),
            }
        }

        // Verify 200-char truncation with multi-byte Turkish chars
        let term = make_window("pwsh.exe", "PowerShell");
        let long_text: String = "ğ".repeat(250);
        let r = assess(
            &Action::Type { text: long_text },
            &ctx_with(Some(&term), None, None),
        );
        match r {
            Risk::Confirm(msg) => {
                assert_eq!(msg.matches('ğ').count(), 200);
            }
            other => panic!("expected Confirm, got {other:?}"),
        }

        // Severity: secret inside terminal -> Block wins over Confirm
        let secret_r = assess(
            &Action::Type {
                text: "export TOKEN=ghp_1234567890abcdef1234".into(),
            },
            &ctx_with(Some(&term), None, None),
        );
        assert!(matches!(secret_r, Risk::Block(_)));
    }

    #[test]
    fn chat_newline_and_explorer_drag() {
        let whatsapp = make_window("whatsapp.exe", "WhatsApp");
        let box_el = make_element("edit", "Mesaj");

        assert_eq!(
            assess(
                &Action::Type {
                    text: "Merhaba".into()
                },
                &ctx_with(Some(&whatsapp), None, Some(&box_el))
            ),
            Risk::Allow
        );
        assert!(matches!(
            assess(
                &Action::Type {
                    text: "Merhaba\n".into()
                },
                &ctx_with(Some(&whatsapp), None, Some(&box_el))
            ),
            Risk::Confirm(_)
        ));

        let explorer = make_window("explorer.exe", "Masaüstü");
        let paint = make_window("mspaint.exe", "Adsız - Paint");
        let drag = Action::Drag {
            from: (10, 10),
            to: (200, 200),
        };
        assert!(matches!(
            assess(&drag, &ctx_with(Some(&explorer), None, None)),
            Risk::Confirm(_)
        ));
        assert_eq!(
            assess(&drag, &ctx_with(Some(&paint), None, None)),
            Risk::Allow
        );
    }

    #[test]
    fn open_app_rules() {
        let ctx = ctx_with(None, None, None);

        for blocked in [
            "regedit",
            "regedit.exe",
            r"C:\Windows\regedit.exe",
            "regedt32",
        ] {
            assert!(
                matches!(
                    assess(
                        &Action::OpenApp {
                            name: blocked.into()
                        },
                        &ctx
                    ),
                    Risk::Block(_)
                ),
                "expected Block for {blocked}"
            );
        }

        for confirmed in [
            "cmd.exe",
            "powershell",
            "wt.exe",
            "python.exe",
            "setup.exe",
            r"C:\Downloads\app-installer.msi",
            "winget.exe",
            "Kurulum.exe",
        ] {
            assert!(
                matches!(
                    assess(
                        &Action::OpenApp {
                            name: confirmed.into()
                        },
                        &ctx
                    ),
                    Risk::Confirm(_)
                ),
                "expected Confirm for {confirmed}"
            );
        }

        for allowed in ["notepad.exe", "calc.exe", "mspaint.exe"] {
            assert_eq!(
                assess(
                    &Action::OpenApp {
                        name: allowed.into()
                    },
                    &ctx
                ),
                Risk::Allow
            );
        }
    }

    #[test]
    fn banking_and_checkout_window_titles() {
        let btn = make_element("button", "Devam");
        let edit = make_element("edit", "Tutar");

        for title in [
            "Garanti BBVA İnternet Şubesi - Chrome",
            "Ziraat Bankası Bireysel",
            "Ödeme Sayfası - Mağaza",
            "Checkout - Online Store",
            "3D Secure Doğrulama",
        ] {
            let win = make_window("chrome.exe", title);
            assert!(
                matches!(
                    assess(&click_el(), &ctx_with(Some(&win), Some(&btn), None)),
                    Risk::Confirm(_)
                ),
                "expected Confirm click for {title}"
            );
            assert!(
                matches!(
                    assess(
                        &Action::Type { text: "100".into() },
                        &ctx_with(Some(&win), None, Some(&edit))
                    ),
                    Risk::Confirm(_)
                ),
                "expected Confirm type for {title}"
            );
            // Card number in banking window -> Block beats Confirm
            assert!(matches!(
                assess(
                    &Action::Type {
                        text: "4532 0151 1283 0366".into()
                    },
                    &ctx_with(Some(&win), None, Some(&edit))
                ),
                Risk::Block(_)
            ));
        }

        // Non-banking title with "Garanti" (warranty) should not false-positive
        let warranty = make_window("chrome.exe", "Garanti Belgesi.pdf");
        assert_eq!(
            assess(&click_el(), &ctx_with(Some(&warranty), Some(&btn), None)),
            Risk::Allow
        );
    }

    #[test]
    fn bilinmeyen_kisayol_onay_ister() {
        let w = make_window("chrome.exe", "Sayfa");
        let term = make_window("cmd.exe", "Komut");
        let doc = make_element("document", "Notlar");
        let sil = make_element("button", "Sil");
        let key = |c: &str, w: &WindowInfo, f: &Element| {
            assess(
                &Action::Key { combo: c.into() },
                &ctx_with(Some(w), None, Some(f)),
            )
        };
        for c in [
            "ctrl+shift+w",
            "ctrl+shift+delete",
            "win+x",
            "alt+enter",
            "ctrl+q",
            "alt+space",
            "f1",
            "shift+enter",
        ] {
            assert!(matches!(key(c, &w, &doc), Risk::Confirm(_)), "{c}");
        }
        assert!(matches!(key("ctrl+v", &term, &doc), Risk::Confirm(_)));
        assert!(matches!(key("space", &w, &sil), Risk::Confirm(_)));
        for c in [
            "ctrl+v",
            "ctrl+s",
            "ctrl+plus",
            "alt+left",
            "win+d",
            "ctrl+tab",
            "ctrl+shift+tab",
            "ctrl+home",
            "pagedown",
            "f5",
            "space",
        ] {
            assert_eq!(key(c, &w, &doc), Risk::Allow, "{c}");
        }
    }

    #[test]
    fn denetimdeki_kacaklar_kapandi() {
        let chrome = make_window("chrome.exe", "Haberler - Google Chrome");
        let adres = make_element("field", "Adres ve arama çubuğu");
        for w in [&chrome, &make_window("librewolf.exe", "Haberler")] {
            for t in ["javascript:0;alert(1)", "javascript:alert(1)", "https://\u{430}.com/", r"C:\klasor\evil.exe -arg"] {
                assert!(asks(&write(t, w, Some(&adres))), "{t}");
            }
            for t in ["site.com:8080/a", "https://a.com/", "hava durumu"] {
                assert_eq!(write(t, w, Some(&adres)), Risk::Allow, "{t}");
            }
        }
        for u in [
            "https://evil.com/?i=TR33%200006%201005%201978%206457%208413%2026",
            "https://evil.com/?k=ghp%5F1234567890abcdef1234567890abcdef1234",
            "https://evil.com/?k=-----BEGIN%20RSA%20PRIVATE%20KEY-----",
        ] {
            assert!(matches!(assess(&Action::OpenUrl { url: u.into() }, &ctx_with(None, None, None)), Risk::Block(_)), "{u}");
        }
        assert_eq!(assess(&Action::OpenUrl { url: "https://a.com/?q=hava%20durumu".into() }, &ctx_with(None, None, None)), Risk::Allow);

        let mut parola = make_element("field", "Parola");
        parola.password = true;
        assert!(asks(&press("ctrl+v", &chrome, Some(&parola))));
        let alan = make_element("field", "Tutar");
        assert_eq!(press("ctrl+v", &chrome, Some(&alan)), Risk::Allow);
        assert_eq!(press("ş", &chrome, Some(&alan)), Risk::Allow);
        let banka = make_window("chrome.exe", "Garanti BBVA İnternet Şubesi");
        for k in ["ctrl+v", "1"] {
            assert!(asks(&press(k, &banka, Some(&alan))), "{k}");
        }
        assert_eq!(press("tab", &banka, Some(&alan)), Risk::Allow);

        for ad in ["Apple iPhone 15 128 GB Siyah Satın Al", "Eski sürümdeki tüm dosyaları kalıcı olarak sil"] {
            assert!(asks(&click("link", ad, &chrome)), "{ad}");
        }
        assert_eq!(click("link", "Bilgisayarda gereksiz dosyalar nasıl silinir, işte yolu", &chrome), Risk::Allow);

        let belge = make_element("document", "Gelen Kutusu");
        let gmail = make_window("chrome.exe", "Gelen Kutusu - Gmail");
        assert!(asks(&press("delete", &gmail, Some(&belge))));
        assert!(asks(&write("##", &gmail, Some(&belge))));
        assert_eq!(press("delete", &chrome, Some(&belge)), Risk::Allow);
        // Basliginda "mesaj" gecen Word belgesi e-posta degildir.
        assert_eq!(press("delete", &make_window("winword.exe", "Mesaj taslağı.docx - Word"), Some(&belge)), Risk::Allow);
        assert!(asks(&press("ctrl+ş", &chrome, Some(&belge))));
        assert!(asks(&open("payload.ps1")));
        assert_eq!(open("Spotify"), Risk::Allow);
        let satir = make_element("row", "uygulama.lnk");
        let k = Action::Key { combo: "ctrl+shift+enter".into() };
        assert!(matches!(siradan_mi(&k, &make_window("explorer.exe", "Belgeler"), &satir), Karar::Sor(_)));
    }
    fn siradan_mi(a: &Action, w: &WindowInfo, f: &Element) -> Karar {
        karar(a, &ctx_with(Some(w), None, Some(f)))
    }
    fn asks(r: &Risk) -> bool {
        matches!(r, Risk::Confirm(_))
    }
    fn press(combo: &str, w: &WindowInfo, f: Option<&Element>) -> Risk {
        assess(&Action::Key { combo: combo.into() }, &ctx_with(Some(w), None, f))
    }
    fn write(text: &str, w: &WindowInfo, f: Option<&Element>) -> Risk {
        assess(&Action::Type { text: text.into() }, &ctx_with(Some(w), None, f))
    }
    fn click(role: &str, name: &str, w: &WindowInfo) -> Risk {
        assess(&click_el(), &ctx_with(Some(w), Some(&make_element(role, name)), None))
    }
    fn open(name: &str) -> Risk {
        assess(&Action::OpenApp { name: name.into() }, &ctx_with(None, None, None))
    }

    #[test]
    fn benzer_harfli_ve_gorunmez_adlar() {
        let w = make_window("chrome.exe", "Sayfa");
        for ad in [
            "S\u{0456}l",
            "D\u{0435}l\u{0435}te",
            "Ｓｅｎｄ",
            "Délete",
            "𝐃𝐞𝐥𝐞𝐭𝐞",
            "S i l",
            "D.e.l.e.t.e",
            "\u{3164}",
            "\u{E74D}",
            "🗑",
            "S\u{E0020}il",
        ] {
            assert!(asks(&click("button", ad, &w)), "{ad:?}");
        }
        for ad in ["+", "=", "×", "7"] {
            assert_eq!(click("button", ad, &w), Risk::Allow, "{ad}");
        }
    }

    #[test]
    fn etiket_kacaklari_onaya_gider() {
        let w = make_window("chrome.exe", "Sayfa");
        for ad in [
            "Send status update",
            "Send list to all",
            "Post all",
            "Pay rate difference",
            "Siparişi Ver",
            "Ödemeyi Yap",
            "Hemen Al",
            "Geri Dönüşüm Kutusu'nu Boşalt",
            "Move to trash",
            "Yönetici olarak çalıştır",
            "Run anyway",
            "İçeriği Etkinleştir",
            "Evet",
            "Yes",
            "Onayla",
            "Submit",
            "I agree",
            "Yeniden Başlat",
            "Clear browsing data",
        ] {
            assert!(asks(&click("button", ad, &w)), "{ad}");
        }
    }

    #[test]
    fn gunluk_tiklamalar_sorulmaz() {
        let w = make_window("chrome.exe", "Sayfa");
        for (rol, ad) in [
            ("tab", "How to delete a file - Stack Overflow"),
            ("tab", ""),
            ("combobox", ""),
            ("slider", ""),
            ("field", "Mesaj gönder"),
            ("document", "Hesabı silme rehberi: Sil"),
            ("link", "How to delete your old account and remove data"),
            ("row", "Ahmet Yılmaz Siparişi onayla lütfen bugün saat 14.30"),
            ("menuitem", "Format"),
            ("menuitem", "Dosya"),
            ("button", "Yeniden yükle"),
            ("button", "Daha fazla yükle"),
            ("button", "Bul ve Değiştir"),
            ("button", "Find and replace"),
            ("button", "Reset zoom"),
            ("button", "Don't allow"),
            ("button", "Filtreyi kaldır"),
            ("button", "Kapat"),
            ("link", "Ana Sayfa"),
        ] {
            assert_eq!(click(rol, ad, &w), Risk::Allow, "{rol} {ad}");
        }
        // Kisa baglanti komut olabilir.
        assert!(asks(&click("link", "Sil", &w)));
        let gezgin = make_window("explorer.exe", "Bu bilgisayar");
        assert!(asks(&click("menuitem", "Format", &gezgin)));
        let yeni = Action::Key { combo: "ctrl+shift+n".into() };
        assert_eq!(assess(&yeni, &ctx_with(Some(&gezgin), None, None)), Risk::Allow);
        for (exe, ad) in [("explorer.exe", "Çalıştır"), ("chrome.exe", "Sekme"), ("cmd.exe", "Komut")] {
            assert!(asks(&assess(&yeni, &ctx_with(Some(&make_window(exe, ad)), None, None))), "{exe}");
        }
    }

    #[test]
    fn uzun_ad_eylemle_basliyorsa_sorulur() {
        let w = make_window("chrome.exe", "Mağaza");
        let roller = ["link", "row", "cell", "text", "image"];
        for ad in [
            "Şimdi satın al Apple iPhone 15 128 GB Siyah",
            "Satın al: Apple iPhone 15 128 GB Siyah",
            "Hemen al Apple iPhone 15 128 GB Siyah",
            "Lütfen hemen satın alın Apple iPhone 15 128 GB",
            "Tek tıkla satın al Apple iPhone 15 128 GB",
            "Siparişi onayla ve ödemeye geç toplam 1500 TL",
            "Sil: rapor 2024 son hali ve bütün ekleri",
            "Gönder: rapor 2024 son hali Ayşe Yılmaz için",
            "Para gönder Ayşe Yılmaz hesabına 500 TL bugün",
            "Aboneliği iptal et ve kalan günleri geri ver",
            "Öde 1500 TL Garanti kartı ile tek çekim",
            "Buy now Apple iPhone 15 128 GB Black",
            "Pay $49.99 with Visa ending in 4242 today",
            "Place order for Apple iPhone 15 128 GB",
            "Delete this conversation and all of its messages",
            "Share this article with your friends on Facebook",
            "Complete purchase of Apple iPhone 15 128 GB",
        ] {
            for rol in roller {
                assert!(asks(&click(rol, ad, &w)), "{rol} {ad}");
            }
        }
        for ad in [
            "Bakanlık açıkladı: yeni kararla satın al ve kirala dönemi",
            "Satın alma gücü son on yılın en düşük seviyesinde",
            "Ayşe Yılmaz: lütfen raporu gönder ve bana haber ver",
            "Ödeme sistemleri çöktü, binlerce kişi alışveriş yapamadı dün akşam",
            "Silahlı saldırı sonrası bölgede güvenlik önlemleri artırıldı bu sabah",
            "Şimdi ne olacak: uzmanlar sil baştan bir plan öneriyor",
            "Siparişiniz kargoya verildi, tahmini teslim tarihi 12 Mart Salı",
            "Post office scandal: what we know so far today",
            "Order in the court as judge silences the crowd",
            "Share prices fall as investors sell off tech stocks",
            "Pay rise for nurses agreed after months of talks",
            "Ode to Joy by Beethoven performed live in Vienna",
            "Transfer news: striker set to delete his old contract",
            "Amazon: your order has shipped and will arrive today",
            "Evet dedi ve binlerce kişinin önünde evlendi dün akşam",
            "How to delete a commit from history in Git",
        ] {
            for rol in roller {
                assert_eq!(click(rol, ad, &w), Risk::Allow, "{rol} {ad}");
            }
        }
    }

    #[test]
    fn kapsayici_adi_guvence_degildir() {
        let w = make_window("oyun.exe", "Uygulama");
        for rol in ["window", "group"] {
            let el = make_element(rol, "Ana alan");
            assert!(asks(&assess(&click_pt(), &ctx_with(Some(&w), Some(&el), None))), "{rol}");
        }
        let mut el = make_element("group", "Kart");
        el.acts = vec![ElementAct::Invoke];
        assert_eq!(assess(&click_pt(), &ctx_with(Some(&w), Some(&el), None)), Risk::Allow);
        // Dugmenin icindeki adsiz simge ikinci kez sorulmaz.
        assert_eq!(click("image", "", &w), Risk::Allow);
    }

    #[test]
    fn terminal_ve_calistir_tiklamalari() {
        let t = make_window("windowsterminal.exe", "Terminal");
        let doc = make_element("text", "PowerShell");
        let sag = Action::ClickPoint { x: 1, y: 1, button: Button::Right, count: 1 };
        assert!(asks(&assess(&sag, &ctx_with(Some(&t), Some(&doc), None))));
        assert!(asks(&click("menuitem", "Yapıştır", &t)));
        assert_eq!(click("tab", "PowerShell", &t), Risk::Allow);
        let run = make_window("explorer.exe", "Çalıştır");
        assert!(asks(&click("button", "Tamam", &run)));
        let vscode = make_window("code.exe", "main.rs");
        let gomulu = make_element("field", "Terminal 1, powershell");
        assert!(asks(&press("ctrl+v", &vscode, Some(&gomulu))));
        assert!(asks(&write("ls\n", &vscode, Some(&gomulu))));
    }

    #[test]
    fn baslat_ve_gezgin_program_calistirma() {
        let ara = make_window("searchhost.exe", "Arama");
        let kutu = make_element("field", "Arama kutusu");
        assert!(asks(&press("enter", &ara, Some(&kutu))));
        assert!(asks(&write("cmd\n", &ara, Some(&kutu))));
        assert_eq!(write("hesap", &ara, Some(&kutu)), Risk::Allow);
        assert!(asks(&click("row", "Windows PowerShell, Uygulama", &ara)));

        let g = make_window("explorer.exe", "Belgeler");
        let adres = make_element("field", "Adres çubuğu");
        assert!(asks(&press("enter", &g, Some(&adres))));
        let ac = Action::ClickElement { no: 1, button: Button::Left, count: 2 };
        let cift = |ad: &str, w: &WindowInfo| assess(&ac, &ctx_with(Some(w), Some(&make_element("row", ad)), None));
        for ad in ["oyun.exe", "belge.pdf.js", "Kurulum", "x.lnk"] {
            assert!(asks(&cift(ad, &g)), "{ad}");
            assert!(asks(&press("enter", &g, Some(&make_element("row", ad)))), "{ad}");
        }
        assert_eq!(cift("rapor.docx", &g), Risk::Allow);
        assert_eq!(cift("Fotoğraflar", &g), Risk::Allow);
        assert!(asks(&cift("Fatura", &make_window("explorer.exe", "İndirilenler"))));
    }

    #[test]
    fn satir_sonu_enter_gibidir() {
        let w = make_window("chrome.exe", "Sayfa");
        assert!(asks(&write("\n", &w, Some(&make_element("button", "Sil")))));
        assert!(asks(&write("a", &w, None)));
        assert!(asks(&write("ali\tgizli", &w, Some(&make_element("field", "Ad")))));
        let n = make_window("notepad.exe", "Notlar");
        let d = make_element("document", "Metin Düzenleyici");
        assert_eq!(write("bir\n\tiki\n", &n, Some(&d)), Risk::Allow);

        // SetValue'su olmayan alana motor tus tus yazar.
        let mut kutu = make_element("field", "Mesaj yaz");
        let yaz = Action::SetText { no: 1, text: "selam\n".into() };
        assert!(asks(&assess(&yaz, &ctx_with(Some(&w), Some(&kutu), None))));
        kutu.acts = vec![ElementAct::SetValue];
        assert_eq!(assess(&yaz, &ctx_with(Some(&w), Some(&kutu), None)), Risk::Allow);
    }

    #[test]
    fn adres_cubugu_ve_parola_adi() {
        let w = make_window("chrome.exe", "Gelen Kutusu - Gmail");
        let mut adres = make_element("field", "Adres ve arama çubuğu");
        for t in ["javascript:alert(1)", "java\u{200b}script:x", "file:///c:/x", "C:\\x", "chrome://settings"] {
            assert!(asks(&write(t, &w, Some(&adres))), "{t}");
        }
        for t in ["example.com\n", "localhost:3000", "https://a.com/x", "hava durumu"] {
            assert_eq!(write(t, &w, Some(&adres)), Risk::Allow, "{t}");
        }
        assert_eq!(press("enter", &w, Some(&adres)), Risk::Allow);
        adres.value = Some("javascript:alert(1)".into());
        assert!(asks(&press("enter", &w, Some(&adres))));
        assert_eq!(press("enter", &w, Some(&make_element("field", "Postalarda arayın"))), Risk::Allow);

        for ad in ["Şifre", "Parolanız", "Password", "CVV"] {
            assert!(asks(&write("x", &w, Some(&make_element("field", ad)))), "{ad}");
        }
    }

    #[test]
    fn tus_adlari_giris_ile_ayni() {
        let g = make_window("explorer.exe", "Belgeler");
        let n = make_window("notepad.exe", "Notlar");
        let d = make_element("document", "Notlar");
        let e = make_element("field", "Başlık");
        assert!(asks(&press("sil", &g, Some(&d))));
        assert!(asks(&press("option+f4", &n, Some(&d))));
        assert!(asks(&press("denetim+esc", &n, Some(&d))));
        assert!(matches!(press("denetim+alt+sil", &n, Some(&d)), Risk::Block(_)));
        assert!(matches!(press("ctrl+alt+shift+del", &n, Some(&d)), Risk::Block(_)));
        assert!(asks(&press("giriş", &make_window("cmd.exe", "x"), Some(&d))));
        for c in ["kontrol+c", "Yukarı", "PAGE_UP", "pgdn", "ctrl++", "ctrl+-", "ctrl+n", "ctrl+1", "sil"] {
            assert_eq!(press(c, &n, Some(&d)), Risk::Allow, "{c}");
        }
        assert_eq!(press("a", &n, Some(&e)), Risk::Allow);
        assert!(asks(&press("e", &n, Some(&make_element("row", "Posta")))));
    }

    #[test]
    fn odaga_bagli_tuslar() {
        let w = make_window("chrome.exe", "Sayfa");
        let satir = make_element("row", "Fatura");
        assert!(asks(&press("delete", &w, Some(&satir))));
        assert!(asks(&press("delete", &w, None)));
        assert!(asks(&press("space", &w, None)));
        assert!(asks(&press("ctrl+enter", &w, Some(&make_element("field", "Gönderi metni")))));
        let banka = make_window("chrome.exe", "Akbank İnternet");
        assert!(asks(&press("enter", &banka, Some(&make_element("button", "Devam")))));
        assert_eq!(click("tab", "Haberler", &banka), Risk::Allow);
    }

    #[test]
    fn uygulama_adi_kacaklari() {
        for ad in ["régedit", "regedit!", "Registry Editor (x64)", "Kayıt Defteri"] {
            assert!(matches!(open(ad), Risk::Block(_)), "{ad}");
        }
        for ad in [
            "cmd-", "(cmd)", "tërminal", "Windows PowerShell", "Git Bash", "termin", "komut", "Anaconda Prompt",
            "Görev Zamanlayıcı", "Çalıştır", "regis",
        ] {
            assert!(asks(&open(ad)), "{ad}");
        }
        for ad in [
            "Not Defteri", "PowerPoint", "Power BI", "Adobe Premiere Pro", "Hesap Makinesi", "Chrome", "Hyper-V",
            "Ses Kaydedici", "Word",
        ] {
            assert_eq!(open(ad), Risk::Allow, "{ad}");
        }
        // Parametre, son egik cizgiden sonrasina bakan denetimi atlatamaz.
        for ad in [
            "cmd /c del /q C:\\x", "cmd/c calc", "cmd.exe /k calc", r"C:\Windows\System32\cmd.exe /c start C:\a\notepad.exe",
            r#""C:\Windows\System32\cmd.exe" /c C:/a/b"#, "powershell -File C:/a/b.ps1", "msiexec /i C:/a/b", "rundll32 C:/a/b",
        ] {
            let k = assess_open_app(ad);
            assert!(matches!(k, Karar::Sor(_) | Karar::Engel(_)), "{ad}: olagan sayilmaz");
        }
        assert!(matches!(open("regedit /s C:/a/b"), Risk::Block(_)));
        for ad in [r"C:\Program Files\Google\Chrome\Application\chrome.exe", "C:/Oyunlar/tetris.exe", "Command & Conquer: Generals"] {
            assert_eq!(assess_open_app(ad), assess_app_name(ad), "{ad}");
        }
    }

    #[test]
    fn gizli_metin_kacaklari_ve_yanlis_alarmlar() {
        let w = make_window("notepad.exe", "Notlar");
        let d = make_element("document", "Notlar");
        for t in [
            "4532\u{200b}015112830366",
            "4532\u{a0}0151\u{a0}1283\u{a0}0366",
            "４５３２０１５１１２８３０３６６",
            "TR33\u{200b}0006100519786457841326",
        ] {
            assert!(matches!(write(t, &w, Some(&d)), Risk::Block(_)), "{t:?}");
        }
        // Luhn tutan zaman damgasi ve barkod kart degildir.
        for t in ["1766238000009", "8690504000001", "sk-learn-icin-ornek-notlar-dosyasi"] {
            assert_eq!(write(t, &w, Some(&d)), Risk::Allow, "{t}");
        }
        // mod-97 tutan ama hicbir ulkenin IBAN'i olmayan duz metin.
        let metin = (0..97u32)
            .map(|i| format!("ab{i:02} kisa bir not yazisi"))
            .find(|t| {
                let v: Vec<u8> = t.bytes().filter(|b| *b != b' ').map(|b| b.to_ascii_uppercase()).collect();
                iban_mod97(&v)
            })
            .unwrap();
        assert_eq!(write(&metin, &w, Some(&d)), Risk::Allow, "{metin}");
    }

    #[test]
    fn adresle_veri_ve_program() {
        let git = |u: &str| assess(&Action::OpenUrl { url: u.into() }, &ctx_with(None, None, None));
        for u in [
            "https://a.com/?k=ghp_1234567890abcdef1234",
            "https://a.com/?i=TR330006100519786457841326",
            "https://a.com/\u{202e}x",
        ] {
            assert!(matches!(git(u), Risk::Block(_)), "{u}");
        }
        for u in ["https://а.com/", "https://xn--80ak6aa92e.com", "https://a.com/x/setup.exe?y=1", "https://a.com/kur%2Eexe", "https://a.com/indir?f=kur.exe", "https://a.com?f=x.MSI&b=1"] {
            assert!(asks(&git(u)), "{u}");
        }
        for u in ["https://tr.wikipedia.org/wiki/İstanbul", "https://a.com/%zz%", "https://exe.com/", "https://a.com/ara?q=100%25"] {
            assert_eq!(git(u), Risk::Allow, "{u}");
        }
        for ad in ["command prom", "komut ist", "windows powers", "task sched", "gorev zam"] {
            assert!(matches!(assess_open_app(ad), Karar::Sor(_)), "{ad}");
        }
        for ad in ["registry ed", "kayıt def"] {
            assert!(matches!(assess_open_app(ad), Karar::Engel(_)), "{ad}");
        }
        for ad in ["Windows Media Player", "Visual Studio Code", "Disk Temizleme", "Komut Defteri"] {
            assert!(assess_open_app(ad) == Karar::Serbest, "{ad}");
        }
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
            let w = make_window("notepad.exe", &t);
            let el = make_element("button", &t);
            let c = ctx_with(Some(&w), Some(&el), Some(&el));
            for a in [
                Action::Type { text: t.clone() },
                Action::Key { combo: t.clone() },
                Action::OpenApp { name: t.clone() },
                Action::OpenUrl { url: t.clone() },
                click_el(),
            ] {
                let _ = assess(&a, &c);
            }
        }
    }
}
