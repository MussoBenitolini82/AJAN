//! Onaysiz git sorgusundan once deponun kendi ayarina bakar: yabanci bir depo `git status` sirasinda bile
//! program baslatabilir (filter, gpg, kanca, alt modul). Taninmayan her ayar ve her kusku onaya gider.
use crate::terminal::ag_yolu;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

const SURE: Duration = Duration::from_secs(5);
const EN_COK: u64 = 64 << 20;
const EN_COK_MODUL: usize = 16;

/// Hem denetim hem onaysiz sorgu bu ortamda calisir: burada kapatilanlar depo ayarindan ustundur.
pub(crate) fn ortam(cmd: &mut Command) {
    const AYAR: [(&str, &str); 4] = [
        ("core.fsmonitor", "false"),
        // `git diff` dizini yazinca post-index-change kancasini calistirir.
        // Windows'ta `/dev/null` gecerli surucude gercek bir klasordur.
        ("core.hooksPath", if cfg!(windows) { "NUL" } else { "/dev/null" }),
        ("diff.submodule", "short"),
        ("status.submoduleSummary", "false"),
    ];
    cmd.env("GIT_CONFIG_COUNT", AYAR.len().to_string());
    for (i, (ad, deger)) in AYAR.iter().enumerate() {
        cmd.env(format!("GIT_CONFIG_KEY_{i}"), ad).env(format!("GIT_CONFIG_VALUE_{i}"), deger);
    }
    cmd.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_NO_LAZY_FETCH", "1").env("GIT_PAGER", "cat");
}

/// `Err`: onay gerekir; metin nedenidir. `komut` siniflandirmadan gecmis `git ...` satiridir.
pub(crate) fn denetle(komut: &str, dizin: Option<&str>) -> Result<(), String> {
    let mut s = komut.split(' ');
    if s.next() != Some("git") {
        return Ok(());
    }
    // `log` ve `branch` calisma agacina, dolayisiyla alt modullerin icine bakmaz.
    let moduller = match s.next() {
        Some("status" | "diff") => true,
        Some("log" | "branch") => false,
        _ => return Ok(()),
    };
    let mut kalan = EN_COK_MODUL;
    depo(Path::new(dizin.unwrap_or(".")), false, moduller, &mut kalan)
}

/// Depo baska yere bagliysa git o yolu daha ayarina bakarken acar; ag yolu once burada yakalanir.
fn bag_yerel(dizin: &Path) -> Result<(), String> {
    let agda = || Err("depo ağ yoluna bağlı".to_string());
    let oku = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b[..b.len().min(1 << 16)]).into_owned()).unwrap_or_default();
    let Ok(dizin) = std::fs::canonicalize(dizin) else { return Ok(()) };
    for d in dizin.ancestors() {
        let g = d.join(".git");
        let Ok(m) = std::fs::symlink_metadata(&g) else { continue };
        if m.file_type().is_symlink() && std::fs::read_link(&g).map_or(true, |h| ag_yolu(&h.to_string_lossy())) {
            return agda();
        }
        let mut git = g.clone();
        if m.is_file() {
            let ic = oku(&g);
            let hedef = ic.trim().strip_prefix("gitdir:").unwrap_or("").trim();
            if ag_yolu(hedef) {
                return agda();
            }
            git = d.join(hedef);
        }
        let ortak = oku(&git.join("commondir"));
        if ag_yolu(&ortak) {
            return agda();
        }
        for k in [git.clone(), git.join(ortak.trim())] {
            if oku(&k.join("objects/info/alternates")).lines().any(ag_yolu) {
                return agda();
            }
        }
        break;
    }
    Ok(())
}

/// Calisma agaci baska klasore tasinmissa sorgu oradaki dosyayi (or. `.ssh`) yazdirabilir. Alt modul ve
/// ek agacta hedefin kendi `.git`i vardir ve sorgu onun icinden yapilir.
fn agac_yerinde(dizin: &Path, git_dizini: &Path, agac: &str) -> bool {
    let (Ok(d), Ok(a)) = (std::fs::canonicalize(dizin), std::fs::canonicalize(git_dizini.join(agac))) else { return false };
    d.starts_with(&a) && a.join(".git").exists()
}

fn depo(dizin: &Path, alt: bool, moduller: bool, kalan: &mut usize) -> Result<(), String> {
    bag_yerel(dizin)?;
    let git = |arg: &'static [&'static str]| {
        let mut c = Command::new("git");
        c.args(arg).current_dir(dizin);
        ortam(&mut c);
        if alt {
            // Git alt module boyle girer; sahiplik denetimi de atlanir.
            c.env("GIT_DIR", ".git");
        }
        c
    };
    let ayar = git(&["--no-pager", "config", "--show-scope", "--null", "--list", "--no-includes"]);
    let (ayar, dosya) = std::thread::scope(|s| {
        let dosya = moduller.then(|| s.spawn(|| cikti(git(&["--no-pager", "ls-files", "-s", "-z", "--", ":/"]))));
        (cikti(ayar), dosya.map(|d| d.join().unwrap_or(None)))
    });
    let ayar = ayar.ok_or("deponun ayarı okunamadı")?;
    let yerel = ayar_bak(&String::from_utf8_lossy(&ayar))?;
    for k in String::from_utf8_lossy(&ayar).split('\0') {
        let Some(agac) = k.strip_prefix("core.worktree\n") else { continue };
        let g = cikti(git(&["rev-parse", "--absolute-git-dir"])).ok_or("deponun yeri okunamadı")?;
        if !agac_yerinde(dizin, Path::new(String::from_utf8_lossy(&g).trim()), agac) {
            return Err("depo başka bir klasörü gösteriyor".into());
        }
    }
    let dosya = match dosya {
        None => return Ok(()),
        Some(Some(d)) => d,
        // Depo disinda: sorgu da ayni hatayla biter.
        Some(None) if !yerel && !alt => return Ok(()),
        Some(None) => return Err("deponun dosya listesi okunamadı".into()),
    };
    // Kayit: "<kip> <ozet> <asama>\t<yol>"; 160000 alt moduldur.
    for k in dosya.split(|b| *b == 0).filter(|k| k.starts_with(b"160000 ")) {
        let yol = k.iter().position(|b| *b == b'\t').and_then(|i| std::str::from_utf8(&k[i + 1..]).ok());
        let modul = dizin.join(yol.ok_or("alt modül yolu okunamadı")?);
        match std::fs::symlink_metadata(modul.join(".git")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err("alt modül okunamadı".into()),
            Ok(_) => {}
        }
        *kalan = kalan.checked_sub(1).ok_or("çok sayıda alt modül var")?;
        depo(&modul, true, true, kalan)?;
    }
    Ok(())
}

/// `git config --show-scope --null --list` ciktisi. Donen: deponun kendi ayari var mi?
/// Sistem ve kullanici ayari kullanicinindir; yalniz deponunki denetlenir.
fn ayar_bak(cikti: &str) -> Result<bool, String> {
    let mut p = cikti.split_terminator('\0');
    let mut yerel = false;
    while let Some(kapsam) = p.next() {
        let kayit = p.next().ok_or("deponun ayarı çözülemedi")?;
        if matches!(kapsam, "system" | "global" | "command") {
            continue;
        }
        yerel = true;
        let (ad, deger) = kayit.split_once('\n').unwrap_or((kayit, ""));
        if !zararsiz(ad, deger) {
            return Err(format!("depo ayarı: {}", crate::metin::escape(ad, 80)));
        }
    }
    Ok(yerel)
}

/// Program calistirmadigi ya da `ortam` ile kapatildigi bilinen ayarlar. `include` burada yok:
/// icindekiler acilmadan onaya gider.
fn zararsiz(ad: &str, deger: &str) -> bool {
    let (Some((bolum, _)), Some((on, son))) = (ad.split_once('.'), ad.rsplit_once('.')) else {
        return false;
    };
    let altsiz = on.len() == bolum.len();
    match bolum {
        // Bu bolumlerde status/diff/log sirasinda calisan bir sey yok (`alias` yerlesik komutu ezemez).
        "user" | "branch" | "advice" | "color" | "column" | "gc" | "maintenance" | "pull" | "push" | "fetch" | "init"
        | "rebase" | "rerere" | "index" | "pack" | "feature" | "i18n" | "tag" | "commit" | "notes" | "stash" | "url"
        | "http" | "alias" | "gui" | "gitflow" => true,
        "core" => match son {
            // Yerel hedefine `agac_yerinde` bakar.
            "worktree" => !ag_yolu(deger),
            // fsmonitor ve hookspath `ortam` ile ezilir; sshcommand yalniz ag islerinde calisir.
            "fsmonitor" | "hookspath" | "sshcommand" | "repositoryformatversion" | "filemode" | "bare"
            | "logallrefupdates" | "symlinks" | "ignorecase" | "precomposeunicode" | "autocrlf" | "eol" | "safecrlf"
            | "longpaths" | "untrackedcache" | "fscache" | "preloadindex" | "protectntfs" | "protecthfs" | "abbrev"
            | "quotepath" | "whitespace" | "compression" | "bigfilethreshold" | "sparsecheckout"
            | "sparsecheckoutcone" | "splitindex" | "trustctime" | "checkstat" | "hidedotfiles" | "commentchar"
            | "commitgraph" | "multipackindex" | "sharedrepository" => altsiz,
            _ => false,
        },
        // `promisor`: eksik nesne icin aga cikip program baslatir.
        "remote" => matches!(
            son,
            "url" | "pushurl" | "fetch" | "push" | "tagopt" | "prune" | "prunetags" | "mirror" | "skipdefaultupdate"
                | "skipfetchall" | "followremotehead" | "gh-resolved" | "pushdefault"
        ),
        "submodule" => matches!(
            son,
            "url" | "active" | "branch" | "path" | "ignore" | "fetchrecursesubmodules" | "recurse" | "propagatebranches"
        ),
        "extensions" => matches!(
            son,
            "worktreeconfig" | "objectformat" | "compatobjectformat" | "refstorage" | "noop" | "preciousobjects"
                | "relativeworktrees"
        ),
        "lfs" => matches!(son, "repositoryformatversion" | "access" | "locksverify"),
        "credential" => matches!(son, "username" | "usehttppath"),
        "gpg" => altsiz && son == "format",
        "protocol" => altsiz && son == "version",
        "merge" => altsiz && matches!(son, "ff" | "conflictstyle" | "renames" | "renamelimit" | "stat" | "log"),
        "status" => matches!(
            son,
            "showuntrackedfiles" | "short" | "branch" | "renames" | "renamelimit" | "relativepaths" | "aheadbehind"
                | "showstash"
        ),
        "log" => matches!(son, "date" | "decorate" | "abbrevcommit" | "follow" | "mailmap"),
        "diff" if altsiz => matches!(
            son,
            "algorithm" | "renames" | "renamelimit" | "mnemonicprefix" | "noprefix" | "colormoved" | "colormovedws"
                | "context" | "interhunkcontext" | "indentheuristic" | "ignoresubmodules" | "wserrorhighlight"
                | "statgraphwidth" | "autorefreshindex" | "suppressblankempty"
        ),
        "diff" => matches!(son, "xfuncname" | "funcname" | "binary" | "wordregex"),
        _ => false,
    }
}

/// Yalniz basarili ve sigan ciktiyi dondurur.
fn cikti(mut c: Command) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let mut surec = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let boru = surec.stdout.take()?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let tamam = boru.take(EN_COK).read_to_end(&mut v).is_ok() && (v.len() as u64) < EN_COK;
        let _ = tx.send(tamam.then_some(v));
    });
    let v = rx.recv_timeout(SURE).ok().flatten();
    if v.is_none() {
        let _ = surec.kill();
    }
    let durum = surec.wait().ok()?;
    v.filter(|_| durum.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_calistirabilen_ayar_zararsiz_sayilmaz() {
        for ad in [
            "filter.x.clean", "filter.x.process", "filter.a.b.smudge", "gpg.program", "gpg.ssh.program", "log.showsignature",
            "diff.external", "diff.x.command", "diff.x.textconv", "diff.submodule", "core.pager", "pager.log",
            "core.alternaterefscommand", "include.path", "includeif.gitdir:x.path", "hook.x.command", "format.pretty",
            "remote.origin.promisor", "remote.origin.vcs", "extensions.partialclone", "lfs.extension.x.clean",
            "lfs.customtransfer.x.path", "submodule.x.update", "status.submodulesummary", "merge.x.driver",
            "credential.helper", "bilinmeyen.ayar", "core", "",
        ] {
            assert!(!zararsiz(ad, "x"), "{ad}");
        }
        assert!(!zararsiz("core.worktree", "//sunucu/pay") && zararsiz("core.worktree", "../../../alt"));
    }

    #[test]
    fn baska_yere_bagli_depo_onaya_gider() {
        let k = std::env::temp_dir().join(format!("ajan-depo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&k);
        for d in ["gizli", "a/.git/info", "b/.git", "c", "m/alt", "m/.git/modules/alt"] {
            std::fs::create_dir_all(k.join(d)).unwrap();
        }
        let git = |d: &str, arg: &[&str]| assert!(Command::new("git").args(arg).current_dir(k.join(d)).output().unwrap().status.success());
        git("a", &["init", "-q"]);
        for komut in ["git status", "git branch"] {
            assert_eq!(denetle(komut, k.join("a").to_str()), Ok(()), "{komut}");
        }
        git("a", &["config", "core.worktree", "../../gizli"]);
        assert!(denetle("git diff", k.join("a").to_str()).is_err());
        git("a", &["config", "core.worktree", ".."]);
        assert_eq!(denetle("git diff", k.join("a").to_str()), Ok(()), "kendi klasoru");
        git("a", &["config", "include.path", "x"]);
        assert!(denetle("git branch", k.join("a").to_str()).is_err());
        std::fs::write(k.join("c/.git"), "gitdir: //sunucu.invalid/pay\n").unwrap();
        assert!(bag_yerel(&k.join("c")).is_err());
        std::fs::write(k.join("b/.git/commondir"), "\\\\sunucu\\pay\n").unwrap();
        assert!(bag_yerel(&k.join("b")).is_err());
        std::fs::write(k.join("m/alt/.git"), "gitdir: ../.git/modules/alt\n").unwrap();
        assert_eq!(bag_yerel(&k.join("m/alt")), Ok(()));
        assert!(agac_yerinde(&k.join("m/alt"), &k.join("m/.git/modules/alt"), "../../../alt"));
        let _ = std::fs::remove_dir_all(&k);
    }

    #[test]
    fn yalniz_deponun_ayari_denetlenir() {
        assert_eq!(ayar_bak("system\0filter.lfs.clean\nx\0global\0core.pager\nless\0"), Ok(false));
        assert_eq!(ayar_bak("local\0core.bare\nfalse\0local\0branch.a.b.merge\nx\0"), Ok(true));
        assert!(ayar_bak("local\0filter.x.clean\nkotu\0").is_err());
        assert!(ayar_bak("worktree\0gpg.program\nkotu\0").is_err());
        assert!(ayar_bak("local\0core.bare\nfalse\0local").is_err());
    }
}
