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
        ("core.hooksPath", "/dev/null"),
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
        Some("log") => false,
        _ => return Ok(()),
    };
    let mut kalan = EN_COK_MODUL;
    depo(Path::new(dizin.unwrap_or(".")), false, moduller, &mut kalan)
}

fn depo(dizin: &Path, alt: bool, moduller: bool, kalan: &mut usize) -> Result<(), String> {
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
    fn yalniz_deponun_ayari_denetlenir() {
        assert_eq!(ayar_bak("system\0filter.lfs.clean\nx\0global\0core.pager\nless\0"), Ok(false));
        assert_eq!(ayar_bak("local\0core.bare\nfalse\0local\0branch.a.b.merge\nx\0"), Ok(true));
        assert!(ayar_bak("local\0filter.x.clean\nkotu\0").is_err());
        assert!(ayar_bak("worktree\0gpg.program\nkotu\0").is_err());
        assert!(ayar_bak("local\0core.bare\nfalse\0local").is_err());
    }
}
