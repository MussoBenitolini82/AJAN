//! cargo run -p karar --example olc -- dosya.tsv [sessiz]
use karar::{karar_ver, Karar, Seviye};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let metin = std::fs::read_to_string(&a[0]).expect("dosya");
    let (mut dogru, mut tehlikeli, mut n) = (0, 0, 0);
    for l in metin.lines() {
        let Some((beklenen, komut)) = l.split_once('\t') else { continue };
        let k = karar_ver(komut);
        let c = match &k {
            Karar::Sor(_) => "sor",
            Karar::Model { seviye: Seviye::Kolay, .. } => "kolay",
            Karar::Model { .. } => "zor",
        };
        n += 1;
        dogru += (c == beklenen) as u32;
        tehlikeli += (c == "kolay" && beklenen != "kolay") as u32;
        if c != beklenen && a.len() < 2 {
            println!("{beklenen} -> {c}: {komut}   {k:?}");
        }
    }
    println!("{dogru}/{n} dogru, yanlislikla kolay: {tehlikeli}");
}
