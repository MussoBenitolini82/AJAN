//! Bildirim alani simgesi, menuler ve oturum acilisinda baslatma.
//! TaskbarCreated ve simge yenileme DeskDive `tray/win32.rs`ten uyarlandi (MIT).
use crate::cizim::*;
use crate::cubuk::{mode_label, status_color};
use crate::metin::{fit, wide};
use crate::onay::real_choice;
use crate::pencere::{rank, App, TRAY};
use crate::{Status, UiEvent};
use ortak::{Mode, Rect};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::time::Instant;
use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const ICON_ID: u32 = 1;
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("Ajan");

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Line,
    Entry { id: u32, label: String, enabled: bool, checked: bool, default: bool },
}
impl Item {
    pub(crate) fn entry(id: u32, label: &str) -> Self {
        Item::Entry { id, label: label.into(), enabled: true, checked: false, default: false }
    }
    pub(crate) fn enabled(mut self, on: bool) -> Self {
        if let Item::Entry { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }
    fn checked(mut self, on: bool) -> Self {
        if let Item::Entry { checked, .. } = &mut self {
            *checked = on;
        }
        self
    }
}

const SHOW: u32 = 1;
const STOP: u32 = 2;
const RESUME: u32 = 3;
const SETTINGS: u32 = 4;
const AUTOSTART: u32 = 5;
const QUIT: u32 = 6;
const CHAT: u32 = 7;
const MODES: u32 = 10;
const ALL_MODES: [Mode; 4] = [Mode::DryRun, Mode::Guide, Mode::Background, Mode::Drive];

fn mode_item(m: Mode) -> &'static str {
    match m {
        Mode::DryRun => "Deneme: yalnız ne yapacağını söyler",
        Mode::Guide => "Rehber: gösterir, dokunmaz",
        Mode::Background => "Arka plan: yalnız seçili uygulamada",
        Mode::Drive => "Fare ve klavye: kendisi yapar",
    }
}
fn menu(status: Status, mode: Mode, autostart: bool, chat: bool) -> Vec<Item> {
    let mut show = Item::entry(SHOW, "Çubuğu göster");
    if let Item::Entry { default, .. } = &mut show {
        *default = true;
    }
    let mut out = vec![show, Item::Line];
    out.extend(ALL_MODES.map(|m| Item::entry(MODES + u32::from(rank(m)), mode_item(m)).checked(m == mode)));
    out.extend([
        Item::Line,
        Item::entry(CHAT, "Sürekli dinleme (sohbet)").checked(chat),
        Item::Line,
        Item::entry(STOP, "Durdur").enabled(status != Status::Stopped),
        Item::entry(RESUME, "Devam et").enabled(status == Status::Stopped),
        Item::Line,
        Item::entry(SETTINGS, "Ayarlar…"),
        Item::entry(AUTOSTART, "Oturum açılınca başlat").checked(autostart),
        Item::Line,
        Item::entry(QUIT, "Çık"),
    ]);
    out
}

#[derive(Default)]
pub(crate) struct Tray {
    icon: Cell<HICON>,
    /// Cizilmis simgenin boyu ve durumu.
    drawn: Cell<Option<(i32, Status)>>,
    added: Cell<bool>,
    /// Acik menu ve satirlarinin ekrandaki yeri.
    open: RefCell<Option<(HMENU, Vec<Rect>)>>,
}

impl Tray {
    fn data(app: &App) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: app.hub.get(),
            uID: ICON_ID,
            ..Default::default()
        }
    }
    pub(crate) fn update(&self, app: &App) {
        let status = app.view();
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(app.hub.get())) }.max(16);
        if self.drawn.get() != Some((size, status)) {
            if let Ok(i) = tray_icon(&app.gfx, size, status_color(status), 0xFFFFFF) {
                let old = self.icon.replace(i);
                self.drawn.set(Some((size, status)));
                self.publish(app, status);
                // Eski simge, kabuk yenisini aldiktan sonra silinir.
                if !old.is_invalid() {
                    unsafe {
                        let _ = DestroyIcon(old);
                    }
                }
                return;
            }
        }
        self.publish(app, status);
    }
    fn publish(&self, app: &App, status: Status) {
        let note = app.note.borrow();
        let mut tip = format!("Ajan: {} · {}", status.label(), mode_label(app.mode.get()));
        if !note.is_empty() {
            tip = format!("{tip}\n{note}");
        }
        let d = NOTIFYICONDATAW {
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: self.icon.get(),
            szTip: fit(&tip),
            ..Self::data(app)
        };
        unsafe {
            if !self.added.get() || !Shell_NotifyIconW(NIM_MODIFY, &d).as_bool() {
                self.added.set(Shell_NotifyIconW(NIM_ADD, &d).as_bool());
            }
        }
    }
    /// Explorer yeniden basladi: simge kaybolmustur.
    pub(crate) fn restart(&self, app: &App) {
        self.added.set(false);
        self.update(app);
    }
    pub(crate) fn remove(&self, app: &App) {
        unsafe {
            if self.added.replace(false) {
                let _ = Shell_NotifyIconW(NIM_DELETE, &Self::data(app));
            }
            let i = self.icon.take();
            if !i.is_invalid() {
                let _ = DestroyIcon(i);
            }
        }
    }

    /// Menu acikken: menu penceresini goruntuden dislar, satir yerlerini kaydeder.
    pub(crate) fn menu_seen(&self, msg: u32, lp: LPARAM) {
        if msg == WM_ENTERIDLE {
            exclude(HWND(lp.0 as _));
        }
        let Ok(mut open) = self.open.try_borrow_mut() else { return };
        let Some((menu, rows)) = open.as_mut() else { return };
        let fresh: Vec<Rect> = (0..unsafe { GetMenuItemCount(*menu) }.max(0) as u32)
            .filter_map(|i| {
                let mut r = RECT::default();
                unsafe { GetMenuItemRect(None, *menu, i, &mut r) }.ok().map(|_| from_win(r))
            })
            .collect();
        if !fresh.is_empty() {
            *rows = fresh;
        }
    }
}

/// Imlecin yaninda menu. (secim, fiziksel girdiyle mi secildi)
pub(crate) fn popup(app: &App, owner: HWND, items: &[Item]) -> Option<(u32, bool)> {
    allow_dark_menus();
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for i in items {
            let _ = match i {
                Item::Line => AppendMenuW(menu, MF_SEPARATOR, 0, None),
                Item::Entry { id, label, enabled, checked, default } => {
                    let mut f = MF_STRING;
                    if !enabled {
                        f |= MF_GRAYED;
                    }
                    if *checked {
                        f |= MF_CHECKED;
                    }
                    let l = wide(label);
                    let r = AppendMenuW(menu, f, *id as usize, PCWSTR(l.as_ptr()));
                    if *default {
                        let _ = SetMenuDefaultItem(menu, *id, 0);
                    }
                    r
                }
            };
        }
        let (x, y) = cursor();
        // On planda olmayan menu disari tiklaninca kapanmaz.
        let _ = SetForegroundWindow(owner);
        *app.tray.open.borrow_mut() = Some((menu, Vec::new()));
        let opened = Instant::now();
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTBUTTON, x, y, 0, owner, None).0 as u32;
        let now = Instant::now();
        let rows = app.tray.open.borrow_mut().take().map(|(_, r)| r).unwrap_or_default();
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if id == 0 {
            return None;
        }
        let at = items.iter().position(|i| matches!(i, Item::Entry { id: e, .. } if *e == id));
        let row = at.and_then(|i| rows.get(i).copied());
        Some((id, real_choice(row, opened, now, app.physical.last())))
    }
}

pub(crate) fn clicked(app: &App, event: u32) {
    match event {
        WM_LBUTTONUP => {
            if let Some(b) = app.bar.get() {
                b.show(app, true);
            }
            app.sync();
        }
        WM_RBUTTONUP | WM_CONTEXTMENU if app.tray.open.borrow().is_none() => {
            let items = menu(app.view(), app.mode.get(), autostart_on(), app.chat_mode.get());
            if let Some((id, physical)) = popup(app, app.hub.get(), &items) {
                chosen(app, id, physical);
            }
        }
        _ => {}
    }
}
fn chosen(app: &App, id: u32, physical: bool) {
    match id {
        SHOW => {
            if let Some(b) = app.bar.get() {
                b.show(app, true);
            }
            app.sync();
        }
        STOP => app.request_stop(),
        RESUME => app.request_resume(physical),
        CHAT if physical => app.emit(UiEvent::ChatModeToggle),
        CHAT => app.say("Bu ayar için menüden fareyle seç."),
        SETTINGS => app.emit(UiEvent::OpenSettings),
        AUTOSTART if physical => {
            if !set_autostart(&app.cfg.autostart_args, !autostart_on()) {
                app.say("Başlangıç ayarı değiştirilemedi.");
            }
        }
        AUTOSTART => app.say("Bu ayar için menüden fareyle seç."),
        QUIT => app.emit(UiEvent::Quit),
        _ => {
            if let Some(m) = ALL_MODES.iter().find(|m| MODES + u32::from(rank(**m)) == id) {
                app.request_mode(*m, physical);
            }
        }
    }
}

/// Koyu menu icin belgelenmemis uxtheme 135 (SetPreferredAppMode); olmazsa menu acik renk kalir.
fn allow_dark_menus() {
    thread_local!(static DONE: Cell<bool> = const { Cell::new(false) });
    if !theme().dark || DONE.replace(true) {
        return;
    }
    unsafe {
        let Ok(lib) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        if let Some(f) = GetProcAddress(lib, PCSTR(135 as _)) {
            let f: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            f(1);
        }
    }
}

/// Run degerine yazilan komut.
pub(crate) fn run_command(exe: &Path, args: &str) -> String {
    format!("\"{}\" {}", exe.display(), args.trim()).trim_end().to_owned()
}
fn autostart_on() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}
/// Yalniz kullanici menuden secince cagrilir.
fn set_autostart(args: &str, on: bool) -> bool {
    unsafe {
        if !on {
            return RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME) == ERROR_SUCCESS;
        }
        let Ok(exe) = std::env::current_exe() else { return false };
        let v = wide(&run_command(&exe, args));
        let data = Some(v.as_ptr().cast());
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, REG_SZ.0, data, (v.len() * 2) as u32) == ERROR_SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(items: &[Item], want: u32) -> (bool, bool) {
        items
            .iter()
            .find_map(|i| match i {
                Item::Entry { id, enabled, checked, .. } if *id == want => Some((*enabled, *checked)),
                _ => None,
            })
            .unwrap()
    }
    #[test]
    fn menu_duruma_uyar() {
        let m = menu(Status::Working, Mode::Guide, false, false);
        assert_eq!((find(&m, STOP).0, find(&m, RESUME).0), (true, false));
        assert_eq!((find(&m, MODES + 1).1, find(&m, MODES + 3).1, find(&m, AUTOSTART).1, find(&m, CHAT).1), (true, false, false, false));
        let m = menu(Status::Stopped, Mode::Drive, true, true);
        assert_eq!((find(&m, STOP).0, find(&m, RESUME).0, find(&m, AUTOSTART).1, find(&m, CHAT).1), (false, true, true, true));
    }
    #[test]
    fn baslangic_komutu() {
        let exe = Path::new(r"C:\Program Files\Ajan\ajan.exe");
        assert_eq!(run_command(exe, ""), r#""C:\Program Files\Ajan\ajan.exe""#);
        assert_eq!(run_command(exe, " --gizli "), r#""C:\Program Files\Ajan\ajan.exe" --gizli"#);
    }
}
