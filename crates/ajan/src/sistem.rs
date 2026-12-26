//! Sistem saglik & performans izleyici (`/sistem`):
//! Saf yerel Win32 FFI (`kernel32.dll`) ile CPU, RAM, pil, sabit diskler (C:, E:, ...)
//! ve `nvidia-smi` ile GPU sicaklik/kullanim/VRAM (~160 ms, sifir PowerShell acilis maliyeti).
#[cfg(windows)]
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::Command;

#[cfg(windows)]
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const DRIVE_FIXED: u32 = 3;
#[cfg(windows)]
const CPU_ORNEK_MS: u64 = 120;

const BAYT_PER_GB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone, Default)]
pub struct GpuBilgi {
    pub ad: String,
    pub sicaklik_c: u32,
    pub kullanim_yuzde: u32,
    pub vram_kullanilan_mb: u64,
    pub vram_toplam_mb: u64,
}

#[derive(Debug, Clone, PartialEq)]
struct RamBilgi {
    kullanilan_gb: f64,
    toplam_gb: f64,
    yuzde: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DiskBilgi {
    pub id: String,
    pub bos_gb: f64,
    pub toplam_gb: f64,
}

#[cfg(windows)]
#[repr(C)]
#[allow(dead_code)]
struct MemoryStatusEx {
    dw_length: u32,
    dw_memory_load: u32,
    ull_total_phys: u64,
    ull_avail_phys: u64,
    ull_total_page_file: u64,
    ull_avail_page_file: u64,
    ull_total_virtual: u64,
    ull_avail_virtual: u64,
    ull_avail_extended_virtual: u64,
}

#[cfg(windows)]
#[repr(C)]
#[allow(dead_code)]
struct SystemPowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Copy, Clone, Default)]
struct FileTime {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

#[cfg(windows)]
impl FileTime {
    fn as_u64(self) -> u64 {
        ((self.dw_high_date_time as u64) << 32) | (self.dw_low_date_time as u64)
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    fn GetSystemPowerStatus(lp_system_power_status: *mut SystemPowerStatus) -> i32;
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(
        lp_directory_name: *const u16,
        lp_free_bytes_available_to_caller: *mut u64,
        lp_total_number_of_bytes: *mut u64,
        lp_total_number_of_free_bytes: *mut u64,
    ) -> i32;
    fn GetSystemTimes(
        lp_idle_time: *mut FileTime,
        lp_kernel_time: *mut FileTime,
        lp_user_time: *mut FileTime,
    ) -> i32;
}

fn bytes_to_gb(bytes: u64) -> f64 {
    bytes as f64 / BAYT_PER_GB
}

fn ram_bilgi_hesapla(toplam_bayt: u64, bos_bayt: u64) -> Option<RamBilgi> {
    if toplam_bayt == 0 {
        return None;
    }
    let kullanilan_bayt = toplam_bayt.saturating_sub(bos_bayt);
    let yuzde = ((kullanilan_bayt as f64 / toplam_bayt as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
    Some(RamBilgi {
        kullanilan_gb: bytes_to_gb(kullanilan_bayt),
        toplam_gb: bytes_to_gb(toplam_bayt),
        yuzde,
    })
}

fn cpu_yuzde_hesapla(
    idle1: u64,
    kernel1: u64,
    user1: u64,
    idle2: u64,
    kernel2: u64,
    user2: u64,
) -> u32 {
    let d_idle = idle2.saturating_sub(idle1);
    let d_kernel = kernel2.saturating_sub(kernel1);
    let d_user = user2.saturating_sub(user1);
    // Win32 GetSystemTimes'da kernel suresi idle suresini de icerir.
    let toplam = d_kernel.saturating_add(d_user);
    if toplam == 0 {
        return 0;
    }
    let mesgul = toplam.saturating_sub(d_idle);
    ((mesgul as f64 / toplam as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32
}

fn pil_bicimle(ac_line_status: u8, battery_flag: u8, battery_life_percent: u8) -> String {
    // 255: durum bilinmiyor; "pil yok" biti de icindedir.
    if battery_flag != 255 && (battery_flag & 128) != 0 {
        return "Yok/Fişte".to_string();
    }
    if battery_life_percent > 100 {
        return "Bilinmiyor".to_string();
    }
    match ac_line_status {
        1 if (battery_flag & 8) != 0 => format!("%{battery_life_percent} (Şarjda)"),
        1 => format!("%{battery_life_percent} (Fişte)"),
        0 => format!("%{battery_life_percent} (Pilde)"),
        _ => format!("%{battery_life_percent}"),
    }
}

fn ozet_satiri(cpu_pct: Option<u32>, ram: Option<&RamBilgi>, pil: Option<&str>) -> Option<String> {
    let mut parcalar = Vec::new();
    if let Some(cpu) = cpu_pct {
        parcalar.push(format!("**CPU:** %{cpu}"));
    }
    if let Some(r) = ram {
        parcalar.push(format!(
            "**RAM:** {:.1} / {:.1} GB (%{})",
            r.kullanilan_gb, r.toplam_gb, r.yuzde
        ));
    }
    if let Some(p) = pil {
        parcalar.push(format!("**Pil:** {p}"));
    }
    if parcalar.is_empty() {
        None
    } else {
        Some(format!("- {}", parcalar.join(" · ")))
    }
}

fn diskler_satiri(diskler: &[DiskBilgi]) -> Option<String> {
    if diskler.is_empty() {
        return None;
    }
    let parcalar: Vec<String> = diskler
        .iter()
        .map(|d| format!("`{}` {:.0}/{:.0} GB boş", d.id, d.bos_gb, d.toplam_gb))
        .collect();
    Some(format!("- **Diskler:** {}", parcalar.join(" · ")))
}

#[cfg(windows)]
fn ram_sorgula() -> Option<RamBilgi> {
    let mut mem = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut mem) };
    if ok == 0 {
        return None;
    }
    ram_bilgi_hesapla(mem.ull_total_phys, mem.ull_avail_phys)
}

#[cfg(target_os = "macos")]
fn ram_sorgula() -> Option<RamBilgi> {
    let toplam_s = Command::new("sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    let toplam: u64 = String::from_utf8_lossy(&toplam_s.stdout).trim().parse().ok()?;
    let vm_s = Command::new("vm_stat").output().ok()?;
    let vm = String::from_utf8_lossy(&vm_s.stdout);
    let page_size: u64 = vm
        .lines()
        .next()
        .and_then(|l| l.split("page size of ").nth(1))
        .and_then(|r| r.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(16384);
    let mut bos_sayfa: u64 = 0;
    for satir in vm.lines() {
        if satir.starts_with("Pages free:")
            || satir.starts_with("Pages inactive:")
            || satir.starts_with("Pages speculative:")
        {
            if let Some(val) = satir.split(':').nth(1) {
                let n: u64 = val.trim().trim_end_matches('.').parse().unwrap_or(0);
                bos_sayfa = bos_sayfa.saturating_add(n);
            }
        }
    }
    ram_bilgi_hesapla(toplam, bos_sayfa.saturating_mul(page_size))
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn ram_sorgula() -> Option<RamBilgi> {
    None
}

#[cfg(windows)]
pub(crate) fn pil_sorgula() -> Option<String> {
    let mut status = SystemPowerStatus {
        ac_line_status: 255,
        battery_flag: 255,
        battery_life_percent: 255,
        system_status_flag: 0,
        battery_life_time: 0,
        battery_full_life_time: 0,
    };
    let ok = unsafe { GetSystemPowerStatus(&mut status) };
    if ok == 0 {
        return None;
    }
    Some(pil_bicimle(
        status.ac_line_status,
        status.battery_flag,
        status.battery_life_percent,
    ))
}

#[cfg(target_os = "macos")]
pub(crate) fn pil_sorgula() -> Option<String> {
    let out = Command::new("pmset").args(["-g", "batt"]).output().ok()?;
    let txt = String::from_utf8_lossy(&out.stdout);
    txt.lines().nth(1).map(|l| l.trim().to_string()).filter(|s| !s.is_empty())
}

#[cfg(all(not(windows), not(target_os = "macos")))]
pub(crate) fn pil_sorgula() -> Option<String> {
    None
}

#[cfg(windows)]
pub(crate) fn diskler_sorgula() -> Vec<DiskBilgi> {
    let mut diskler = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if (mask & (1u32 << i)) == 0 {
            continue;
        }
        let harf = (b'A' + i) as char;
        let kok: [u16; 4] = [harf as u16, b':' as u16, b'\\' as u16, 0];
        if unsafe { GetDriveTypeW(kok.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let mut avail: u64 = 0;
        let mut total: u64 = 0;
        let mut free: u64 = 0;
        let ok = unsafe { GetDiskFreeSpaceExW(kok.as_ptr(), &mut avail, &mut total, &mut free) };
        if ok != 0 && total > 0 {
            diskler.push(DiskBilgi {
                id: format!("{harf}:"),
                bos_gb: bytes_to_gb(avail),
                toplam_gb: bytes_to_gb(total),
            });
        }
    }
    diskler
}

#[cfg(target_os = "macos")]
pub(crate) fn diskler_sorgula() -> Vec<DiskBilgi> {
    let Ok(out) = Command::new("df").args(["-k", "/"]).output() else {
        return Vec::new();
    };
    let txt = String::from_utf8_lossy(&out.stdout);
    let Some(satir) = txt.lines().nth(1) else {
        return Vec::new();
    };
    let p: Vec<&str> = satir.split_whitespace().collect();
    if p.len() < 4 {
        return Vec::new();
    }
    let toplam_kb: u64 = p[1].parse().unwrap_or(0);
    let bos_kb: u64 = p[3].parse().unwrap_or(0);
    if toplam_kb == 0 {
        return Vec::new();
    }
    vec![DiskBilgi {
        id: "/".into(),
        bos_gb: bytes_to_gb(bos_kb.saturating_mul(1024)),
        toplam_gb: bytes_to_gb(toplam_kb.saturating_mul(1024)),
    }]
}

#[cfg(all(not(windows), not(target_os = "macos")))]
pub(crate) fn diskler_sorgula() -> Vec<DiskBilgi> {
    Vec::new()
}

#[cfg(windows)]
fn cpu_sorgula() -> Option<u32> {
    let mut idle1 = FileTime::default();
    let mut kernel1 = FileTime::default();
    let mut user1 = FileTime::default();
    if unsafe { GetSystemTimes(&mut idle1, &mut kernel1, &mut user1) } == 0 {
        return None;
    }

    std::thread::sleep(std::time::Duration::from_millis(CPU_ORNEK_MS));

    let mut idle2 = FileTime::default();
    let mut kernel2 = FileTime::default();
    let mut user2 = FileTime::default();
    if unsafe { GetSystemTimes(&mut idle2, &mut kernel2, &mut user2) } == 0 {
        return None;
    }

    Some(cpu_yuzde_hesapla(
        idle1.as_u64(),
        kernel1.as_u64(),
        user1.as_u64(),
        idle2.as_u64(),
        kernel2.as_u64(),
        user2.as_u64(),
    ))
}

#[cfg(target_os = "macos")]
fn cpu_sorgula() -> Option<u32> {
    let load_out = Command::new("sysctl").args(["-n", "vm.loadavg"]).output().ok()?;
    let ncpu_out = Command::new("sysctl").args(["-n", "hw.ncpu"]).output().ok()?;
    let load_s = String::from_utf8_lossy(&load_out.stdout);
    let load1: f64 = load_s
        .trim()
        .trim_matches(|c| c == '{' || c == '}')
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let ncpu: f64 = String::from_utf8_lossy(&ncpu_out.stdout).trim().parse().ok()?;
    if ncpu <= 0.0 {
        return None;
    }
    Some(((load1 / ncpu) * 100.0).round().clamp(0.0, 100.0) as u32)
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn cpu_sorgula() -> Option<u32> {
    None
}

pub(crate) fn gpu_sorgula() -> Option<GpuBilgi> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,temperature.gpu,utilization.gpu,memory.used,memory.total",
        "--format=csv,noheader,nounits",
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    parse_gpu_csv(&crate::gpu::sureli_cikti(cmd, crate::gpu::SORGU_SURESI)?)
}

fn parse_gpu_csv(csv: &str) -> Option<GpuBilgi> {
    let line = csv.lines().find(|l| !l.trim().is_empty())?;
    let p: Vec<&str> = line.split(',').map(str::trim).collect();
    // Surucu uyurken "[N/A]" gelir; sifir gibi gosterilmez.
    if p.len() < 5 || p[4].parse::<u64>().is_err() {
        return None;
    }
    Some(GpuBilgi {
        ad: p[0].to_string(),
        sicaklik_c: p[1].parse().unwrap_or(0),
        kullanim_yuzde: p[2].parse().unwrap_or(0),
        vram_kullanilan_mb: p[3].parse().unwrap_or(0),
        vram_toplam_mb: p[4].parse().unwrap_or(0),
    })
}

pub(crate) fn vram_yuzde(g: &GpuBilgi) -> u64 {
    if g.vram_toplam_mb > 0 {
        (g.vram_kullanilan_mb * 100 / g.vram_toplam_mb).min(100)
    } else {
        0
    }
}

/// Sistem metriklerindeki olasi darbogazlari tespit eder.
pub fn darbogaz_uyarilari(
    gpu: Option<&GpuBilgi>,
    cpu_pct: Option<u32>,
    ram_pct: Option<u32>,
    diskler: &[(&str, f64)],
) -> Vec<String> {
    let mut uyarilar = Vec::new();

    if let Some(g) = gpu {
        if g.sicaklik_c >= 80 {
            uyarilar.push("GPU sıcak, fan/soğutma kontrolü önerilir".to_string());
        }
        if vram_yuzde(g) >= 85 {
            uyarilar.push("GPU VRAM dolu, `/vram bosalt` ile boşaltabilirsin".to_string());
        }
    }

    if let Some(cpu) = cpu_pct {
        if cpu >= 85 {
            uyarilar.push("CPU yükü yüksek".to_string());
        }
    }

    if let Some(ram) = ram_pct {
        if ram >= 85 {
            uyarilar.push("RAM kullanımı yüksek".to_string());
        }
    }

    for &(id, bos_gb) in diskler {
        if bos_gb < 20.0 {
            uyarilar.push(format!("`{id}` diski kritik seviyede az boş alana sahip"));
        }
    }

    uyarilar
}

/// Yerel Win32 FFI (`kernel32.dll`) ve `nvidia-smi` ile CPU, RAM, pil, sabit diskler ve GPU durumunu okur.
pub fn rapor() -> String {
    let mut out = String::from("**Sistem Sağlık & Performans Özeti**\n");

    let gpu = gpu_sorgula();
    if let Some(ref g) = gpu {
        let yuzde = vram_yuzde(g);
        out.push_str(&format!(
            "- **GPU:** {} — **{}°C**, Yük: **%{}**, VRAM: **{} / {} MB** (%{})\n",
            g.ad, g.sicaklik_c, g.kullanim_yuzde, g.vram_kullanilan_mb, g.vram_toplam_mb, yuzde
        ));
    }

    let cpu_pct = cpu_sorgula();
    let ram = ram_sorgula();
    let ram_pct = ram.as_ref().map(|r| r.yuzde);
    let pil = pil_sorgula();
    let diskler = diskler_sorgula();

    if let Some(satir) = ozet_satiri(cpu_pct, ram.as_ref(), pil.as_deref()) {
        out.push_str(&satir);
        out.push('\n');
    }

    if let Some(satir) = diskler_satiri(&diskler) {
        out.push_str(&satir);
        out.push('\n');
    }

    let disk_ref: Vec<(&str, f64)> = diskler.iter().map(|d| (d.id.as_str(), d.bos_gb)).collect();
    let uyarilar = darbogaz_uyarilari(gpu.as_ref(), cpu_pct, ram_pct, &disk_ref);
    if uyarilar.is_empty() {
        out.push_str("- Durum: Normal, darboğaz yok.\n");
    } else {
        out.push_str(&format!("- **Uyarılar:** {}\n", uyarilar.join(" · ")));
    }

    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_csv_cozulur() {
        let g = parse_gpu_csv("NVIDIA GeForce RTX 4060 Laptop GPU, 52, 18, 1240, 8188\n").unwrap();
        assert_eq!(g.sicaklik_c, 52);
        assert_eq!(g.kullanim_yuzde, 18);
        assert_eq!(g.vram_kullanilan_mb, 1240);
        assert_eq!(g.vram_toplam_mb, 8188);
    }

    #[test]
    fn darbogaz_yok_saglikli_esikler() {
        let gpu = GpuBilgi {
            ad: "RTX 4060".to_string(),
            sicaklik_c: 79,
            kullanim_yuzde: 60,
            vram_kullanilan_mb: 6877, // %84
            vram_toplam_mb: 8188,
        };
        let uyarilar = darbogaz_uyarilari(Some(&gpu), Some(84), Some(84), &[("C:", 20.0), ("E:", 150.0)]);
        assert!(uyarilar.is_empty(), "Beklenmeyen uyari: {:?}", uyarilar);
    }

    #[test]
    fn darbogaz_tum_esikler_tetiklenir() {
        let gpu = GpuBilgi {
            ad: "RTX 4060".to_string(),
            sicaklik_c: 80,
            kullanim_yuzde: 95,
            vram_kullanilan_mb: 6960, // %85
            vram_toplam_mb: 8188,
        };
        let uyarilar = darbogaz_uyarilari(Some(&gpu), Some(85), Some(85), &[("C:", 19.9), ("E:", 50.0)]);
        assert_eq!(uyarilar.len(), 5);
        assert!(uyarilar.contains(&"GPU sıcak, fan/soğutma kontrolü önerilir".to_string()));
        assert!(uyarilar.contains(&"GPU VRAM dolu, `/vram bosalt` ile boşaltabilirsin".to_string()));
        assert!(uyarilar.contains(&"CPU yükü yüksek".to_string()));
        assert!(uyarilar.contains(&"RAM kullanımı yüksek".to_string()));
        assert!(uyarilar.contains(&"`C:` diski kritik seviyede az boş alana sahip".to_string()));
    }

    #[test]
    fn darbogaz_gpu_yoksa_digerleri_calisir() {
        let uyarilar = darbogaz_uyarilari(None, Some(92), Some(40), &[("C:", 12.5), ("D:", 8.0)]);
        assert_eq!(uyarilar.len(), 3);
        assert!(uyarilar.contains(&"CPU yükü yüksek".to_string()));
        assert!(uyarilar.contains(&"`C:` diski kritik seviyede az boş alana sahip".to_string()));
        assert!(uyarilar.contains(&"`D:` diski kritik seviyede az boş alana sahip".to_string()));
    }

    #[test]
    fn yerel_win32_ram_disk_cpu_pil_bicimleme() {
        let gb: u64 = 1024 * 1024 * 1024;
        let ram = ram_bilgi_hesapla(16 * gb, 6 * gb).unwrap();
        assert!((ram.kullanilan_gb - 10.0).abs() < 0.01);
        assert!((ram.toplam_gb - 16.0).abs() < 0.01);
        assert_eq!(ram.yuzde, 63);
        assert!(ram_bilgi_hesapla(0, 0).is_none());

        // Kernel suresi idle'i icerir: toplam = 600 + 400 = 1000, mesgul = 1000 - 250 = 750 -> %75
        assert_eq!(cpu_yuzde_hesapla(100, 200, 300, 350, 800, 700), 75);
        assert_eq!(cpu_yuzde_hesapla(100, 200, 300, 100, 200, 300), 0);

        assert_eq!(pil_bicimle(1, 8, 82), "%82 (Şarjda)");
        assert_eq!(pil_bicimle(1, 1, 100), "%100 (Fişte)");
        assert_eq!(pil_bicimle(0, 1, 64), "%64 (Pilde)");
        assert_eq!(pil_bicimle(1, 128, 255), "Yok/Fişte");
        assert_eq!(pil_bicimle(0, 255, 255), "Bilinmiyor");

        let ozet = ozet_satiri(Some(24), Some(&ram), Some("%82 (Şarjda)")).unwrap();
        assert_eq!(
            ozet,
            "- **CPU:** %24 · **RAM:** 10.0 / 16.0 GB (%63) · **Pil:** %82 (Şarjda)"
        );

        let diskler = vec![
            DiskBilgi {
                id: "C:".to_string(),
                bos_gb: 84.4,
                toplam_gb: 476.9,
            },
            DiskBilgi {
                id: "E:".to_string(),
                bos_gb: 312.6,
                toplam_gb: 931.5,
            },
        ];
        assert_eq!(
            diskler_satiri(&diskler).unwrap(),
            "- **Diskler:** `C:` 84/477 GB boş · `E:` 313/932 GB boş"
        );
        assert!(diskler_satiri(&[]).is_none());
    }
}
