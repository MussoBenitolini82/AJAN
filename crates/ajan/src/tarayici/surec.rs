//! Tarayici sureci: TCP kapisi acilmaz, DevTools yalniz bizim elimizdeki iki borudan konusur.
//! Is nesnesi sayesinde Ajan cokse bile tarayici acik kalmaz.
use std::path::{Path, PathBuf};

/// Once Chrome, yoksa Edge; yalniz bilinen kurulum yerleri.
#[cfg(windows)]
pub fn bul() -> Option<PathBuf> {
    let kok = |d: &str| std::env::var_os(d).map(PathBuf::from);
    let kokler = [kok("ProgramFiles"), kok("ProgramFiles(x86)"), kok("LOCALAPPDATA")];
    [r"Google\Chrome\Application\chrome.exe", r"Microsoft\Edge\Application\msedge.exe"]
        .iter()
        .flat_map(|y| kokler.iter().flatten().map(move |k| k.join(y)))
        .find(|p| p.is_file())
}

#[cfg(not(windows))]
pub fn bul() -> Option<PathBuf> {
    None
}

/// Kendi profili disinda hicbir sey degistirmeyen acilis secenekleri.
pub fn secenekler(profil: &Path, gorunmez: bool) -> Vec<String> {
    let mut v = vec![
        format!("--user-data-dir={}", profil.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-mode".into(),
        "--hide-crash-restore-bubble".into(),
        // Edge yeni profilde Windows hesabiyla kendiliginden oturum acip kisisel verileri esitliyor.
        "--disable-sync".into(),
        // Ustu ortulen pencere de cevap vermeyi surdursun.
        "--disable-backgrounding-occluded-windows".into(),
        "--disable-features=msImplicitSignin,CalculateNativeWinOcclusion".into(),
        "--remote-debugging-pipe".into(),
    ];
    if gorunmez {
        // Yalniz testte: tarayicinin kendisi de internete cikmasin.
        v.extend(["--headless=new", "--disable-component-update", "--disable-background-networking"].map(String::from));
        v.push("--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1".into());
    }
    v
}

#[cfg(windows)]
mod win {
    use std::fs::File;
    use std::io;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::time::Duration;
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows::Win32::System::Pipes::CreatePipe;
    use windows::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED, EXTENDED_STARTUPINFO_PRESENT,
        LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTUPINFOEXW, CREATE_UNICODE_ENVIRONMENT,
    };

    pub struct Surec {
        surec: OwnedHandle,
        /// Son tanitici kapaninca icindeki her surec kapanir.
        _is: OwnedHandle,
        pub pid: u32,
    }
    impl Surec {
        pub fn bekle(&self, sure: Duration) -> bool {
            unsafe { WaitForSingleObject(HANDLE(self.surec.as_raw_handle()), sure.as_millis() as u32) == WAIT_OBJECT_0 }
        }
    }

    fn boru() -> io::Result<(OwnedHandle, OwnedHandle)> {
        let (mut r, mut w) = (HANDLE::default(), HANDLE::default());
        unsafe {
            CreatePipe(&mut r, &mut w, None, 1 << 20)?;
            Ok((OwnedHandle::from_raw_handle(r.0), OwnedHandle::from_raw_handle(w.0)))
        }
    }

    fn h(o: &OwnedHandle) -> HANDLE {
        HANDLE(o.as_raw_handle())
    }

    /// (surec, tarayicidan okunan uc, tarayiciya yazilan uc)
    pub fn baslat(exe: &Path, secenekler: &[String]) -> io::Result<(Surec, File, File)> {
        let (onun_oku, bizim_yaz) = boru()?;
        let (bizim_oku, onun_yaz) = boru()?;
        let no = |o: &OwnedHandle| o.as_raw_handle() as usize as u32;
        let mut satir = format!("\"{}\"", exe.display());
        for s in secenekler {
            satir.push_str(&format!(" \"{s}\""));
        }
        satir.push_str(&format!(" --remote-debugging-io-pipes={},{}", no(&onun_oku), no(&onun_yaz)));
        let mut satir: Vec<u16> = satir.encode_utf16().chain([0]).collect();
        // Uyumluluk katmani (kurulumdan ya da baska programdan miras) varken Edge kendini yeniden baslatip
        // ilk sureci kapatiyor; borular da onunla gidiyor.
        let mut ortam: Vec<u16> = vec![];
        for (k, v) in std::env::vars_os().filter(|(k, _)| !k.eq_ignore_ascii_case("__COMPAT_LAYER")) {
            ortam.extend(k.encode_wide().chain([u16::from(b'=')]).chain(v.encode_wide()).chain([0]));
        }
        ortam.push(0);

        unsafe {
            let is = OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0);
            let mut b = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            b.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let boy = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            SetInformationJobObject(h(&is), JobObjectExtendedLimitInformation, (&raw const b).cast(), boy)?;

            // Yalniz bu iki uc devredilir; Ajan'in obur taniticilari tarayiciya gecmez.
            let mut devir = [h(&onun_oku), h(&onun_yaz)];
            let mut gerek = 0usize;
            let _ = InitializeProcThreadAttributeList(LPPROC_THREAD_ATTRIBUTE_LIST::default(), 1, 0, &mut gerek);
            let mut yer = vec![0u64; gerek.div_ceil(8)];
            let liste = LPPROC_THREAD_ATTRIBUTE_LIST(yer.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(liste, 1, 0, &mut gerek)?;
            let mut si = STARTUPINFOEXW::default();
            si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            si.lpAttributeList = liste;
            let mut pi = PROCESS_INFORMATION::default();
            let r = UpdateProcThreadAttribute(
                liste,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(devir.as_mut_ptr().cast()),
                size_of::<[HANDLE; 2]>(),
                None,
                None,
            )
            .and_then(|_| SetHandleInformation(devir[0], HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT))
            .and_then(|_| SetHandleInformation(devir[1], HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT))
            .and_then(|_| {
                CreateProcessW(
                    &HSTRING::from(exe.as_os_str()),
                    PWSTR(satir.as_mut_ptr()),
                    None,
                    None,
                    true,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                    Some(ortam.as_ptr().cast()),
                    PCWSTR::null(),
                    (&raw const si).cast(),
                    &mut pi,
                )
            });
            DeleteProcThreadAttributeList(liste);
            r?;
            let surec = OwnedHandle::from_raw_handle(pi.hProcess.0);
            let ip = OwnedHandle::from_raw_handle(pi.hThread.0);
            if let Err(e) = AssignProcessToJobObject(h(&is), h(&surec)) {
                let _ = TerminateProcess(h(&surec), 1);
                return Err(e.into());
            }
            ResumeThread(h(&ip));
            Ok((Surec { surec, _is: is, pid: pi.dwProcessId }, File::from(bizim_oku), File::from(bizim_yaz)))
        }
    }
}
#[cfg(windows)]
pub use win::{baslat, Surec};

#[cfg(not(windows))]
mod yok {
    use std::fs::File;
    use std::io;
    pub struct Surec {
        pub pid: u32,
    }
    impl Surec {
        pub fn bekle(&self, _: std::time::Duration) -> bool {
            true
        }
    }
    pub fn baslat(_: &std::path::Path, _: &[String]) -> io::Result<(Surec, File, File)> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "Ajan tarayıcısı yalnız Windows'ta var"))
    }
}
#[cfg(not(windows))]
pub use yok::{baslat, Surec};
