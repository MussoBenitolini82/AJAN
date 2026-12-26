//! macOS / Unix pencere yonetimi (`WinDesktop`) ve Erisilebilirlik ogeleri (`UiaElements`).
use ortak::{Desktop, Element, ElementAct, Elements, Error, Rect, Result, StopToken, WindowInfo};
use std::time::Duration;

#[derive(Default, Clone)]
pub struct WinDesktop;

impl WinDesktop {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(target_os = "macos")]
fn osascript(betik: &str) -> Result<String> {
    let out = std::process::Command::new("osascript")
        .arg("-e")
        .arg(betik)
        .output()
        .map_err(|e| Error::Os(format!("osascript: {e}")))?;
    if !out.status.success() {
        return Err(Error::Os(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(target_os = "macos")]
fn safe_app_name(ad: &str) -> Result<String> {
    let temiz = ad.trim();
    if temiz.is_empty()
        || temiz.len() > 128
        || temiz.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | '"' | '\'' | '`'))
    {
        return Err(Error::Blocked("gecersiz uygulama adi".into()));
    }
    Ok(temiz.to_string())
}

fn safe_url(url: &str) -> Result<String> {
    let t = url.trim();
    let low = t.to_ascii_lowercase();
    if !(low.starts_with("https://") || low.starts_with("http://"))
        || t.contains(char::is_whitespace)
        || t.chars().any(char::is_control)
    {
        return Err(Error::Blocked("yalniz http/https adresleri acilir".into()));
    }
    Ok(t.to_string())
}

#[cfg(target_os = "macos")]
fn macos_windows() -> Result<Vec<WindowInfo>> {
    let script = r#"
tell application "System Events"
    set out to ""
    set fg to ""
    try
        set fg to name of first application process whose frontmost is true
    end try
    repeat with p in (every application process whose background only is false)
        try
            set pname to name of p
            set pidv to unix id of p
            set isfg to (pname is equal to fg)
            repeat with w in (windows of p)
                try
                    set wt to name of w
                    set {px, py} to position of w
                    set {pw, ph} to size of w
                    set out to out & pidv & "\t" & pname & "\t" & wt & "\t" & px & "," & py & "," & pw & "," & ph & "\t" & isfg & "\n"
                end try
            end repeat
        end try
    end repeat
    return out
end tell"#;
    let ham = osascript(script)?;
    let mut liste = Vec::new();
    for (idx, satir) in ham.lines().enumerate() {
        let p: Vec<&str> = satir.split('\t').collect();
        if p.len() < 5 {
            continue;
        }
        let pid: u32 = p[0].parse().unwrap_or(0);
        let exe = p[1].to_lowercase();
        let title = p[2].to_string();
        let coords: Vec<i32> = p[3].split(',').filter_map(|n| n.trim().parse().ok()).collect();
        let rect = if coords.len() == 4 {
            Rect { x: coords[0], y: coords[1], w: coords[2], h: coords[3] }
        } else {
            Rect::default()
        };
        let foreground = p[4].trim().eq_ignore_ascii_case("true");
        liste.push(WindowInfo {
            hwnd: (pid as isize) * 100 + idx as isize,
            pid,
            start_time: 0,
            exe,
            title,
            rect,
            foreground,
            elevated: false,
        });
    }
    Ok(liste)
}

impl Desktop for WinDesktop {
    fn windows(&self) -> Result<Vec<WindowInfo>> {
        #[cfg(target_os = "macos")]
        {
            macos_windows()
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(Vec::new())
        }
    }

    fn foreground(&self) -> Result<Option<WindowInfo>> {
        Ok(self.windows()?.into_iter().find(|w| w.foreground))
    }

    fn refresh(&self, w: &WindowInfo) -> Result<WindowInfo> {
        self.windows()?
            .into_iter()
            .find(|x| x.pid == w.pid && x.exe == w.exe)
            .ok_or_else(|| Error::Stale("pencere kapandi".into()))
    }

    fn focus(&self, w: &WindowInfo) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            let app = safe_app_name(&w.exe)?;
            osascript(&format!("tell application \"{app}\" to activate"))?;
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = w;
            Err(Error::Unsupported("bu platformda pencere odaklama etkin degil".into()))
        }
    }

    fn open_app(&self, name: &str) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            let app = safe_app_name(name)?;
            let st = std::process::Command::new("open")
                .args(["-a", &app])
                .status()
                .map_err(|e| Error::Os(format!("open -a: {e}")))?;
            if !st.success() {
                return Err(Error::NotFound(format!("'{app}' uygulamasi bulunamadi")));
            }
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = name;
            Err(Error::Unsupported("bu platformda uygulama acma etkin degil".into()))
        }
    }

    fn open_url(&self, url: &str) -> Result<()> {
        let u = safe_url(url)?;
        #[cfg(target_os = "macos")]
        {
            let st = std::process::Command::new("open")
                .arg(&u)
                .status()
                .map_err(|e| Error::Os(format!("open: {e}")))?;
            if !st.success() {
                return Err(Error::Os("URL acilamadi".into()));
            }
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = u;
            Err(Error::Unsupported("bu platformda URL acma etkin degil".into()))
        }
    }
}

#[derive(Default, Clone)]
pub struct UiaElements;

impl UiaElements {
    pub fn new() -> Self {
        Self
    }
}

impl Elements for UiaElements {
    fn list(&self, window: &WindowInfo, limit: usize, _budget: Duration) -> Result<Vec<Element>> {
        #[cfg(target_os = "macos")]
        {
            // Ajan kendi onay penceresini goremez ve ona basamaz.
            if window.pid == std::process::id() {
                return Err(Error::Blocked("ajanin kendi penceresi".into()));
            }
            let app = safe_app_name(&window.exe)?;
            let script = format!(
                r#"tell application "System Events" to tell process "{app}"
    if (count of windows) is 0 then return ""
    set out to ""
    set n to 0
    repeat with el in (entire contents of window 1)
        try
            set r to role of el
            if r is in {{"AXButton", "AXTextField", "AXTextArea", "AXCheckBox", "AXRadioButton", "AXLink", "AXPopUpButton", "AXMenuItem"}} then
                set nm to ""
                try
                    set nm to (name of el as text)
                end try
                set sr to ""
                try
                    set sr to (subrole of el as text)
                end try
                set {{px, py}} to position of el
                set {{pw, ph}} to size of el
                set out to out & r & "\t" & nm & "\t" & px & "," & py & "," & pw & "," & ph & "\t" & sr & "\n"
                set n to n + 1
                if n >= {limit} then exit repeat
            end if
        end try
    end repeat
    return out
end tell"#
            );
            let ham = osascript(&script)?;
            let mut out = Vec::new();
            for (i, line) in ham.lines().enumerate() {
                let p: Vec<&str> = line.split('\t').collect();
                if p.len() < 3 {
                    continue;
                }
                let role = match p[0] {
                    "AXButton" => "button",
                    "AXTextField" | "AXTextArea" => "field",
                    "AXCheckBox" => "checkbox",
                    "AXRadioButton" => "radio",
                    "AXLink" => "link",
                    "AXPopUpButton" => "combobox",
                    "AXMenuItem" => "menuitem",
                    _ => "element",
                }
                .to_string();
                let c: Vec<i32> = p[2].split(',').filter_map(|v| v.trim().parse().ok()).collect();
                let rect = if c.len() == 4 {
                    Rect { x: c[0], y: c[1], w: c[2], h: c[3] }
                } else {
                    Rect::default()
                };
                out.push(Element {
                    no: (i + 1) as u32,
                    role,
                    name: p[1].to_string(),
                    value: None,
                    rect,
                    enabled: true,
                    focused: false,
                    password: p.last().is_some_and(|s| s.trim() == "AXSecureTextField"),
                    hwnd: window.hwnd,
                    runtime_id: vec![window.pid as i32, i as i32],
                    acts: vec![ElementAct::Invoke, ElementAct::Focus],
                });
            }
            Ok(out)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, limit);
            Ok(Vec::new())
        }
    }

    fn refind(&self, element: &Element) -> Result<Element> {
        Ok(element.clone())
    }

    fn at_point(&self, _x: i32, _y: i32) -> Result<Option<Element>> {
        Ok(None)
    }

    fn focused(&self) -> Result<Option<Element>> {
        Ok(None)
    }

    fn act(
        &self,
        stop: &StopToken,
        _element: &Element,
        _act: ElementAct,
        _text: Option<&str>,
    ) -> Result<()> {
        stop.check()?;
        Err(Error::Unsupported("macOS'ta semantik oge eylemi icin koordinat tiklamasi kullanin".into()))
    }
}
