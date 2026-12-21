//! Komut gecmisi: yukari/asagi, yarim kalan taslak korunur. Diske yazilmaz.

const LIMIT: usize = 100;

#[derive(Debug, Default)]
pub(crate) struct History {
    items: Vec<String>,
    /// items.len() = yeni satir.
    at: usize,
    draft: String,
}
impl History {
    pub(crate) fn push(&mut self, s: &str) {
        if self.items.last().is_none_or(|l| l != s) {
            self.items.push(s.to_owned());
            if self.items.len() > LIMIT {
                self.items.remove(0);
            }
        }
        self.at = self.items.len();
        self.draft.clear();
    }
    pub(crate) fn up(&mut self, current: &str) -> Option<String> {
        if self.at == 0 {
            return None;
        }
        if self.at == self.items.len() {
            self.draft = current.to_owned();
        }
        self.at -= 1;
        Some(self.items[self.at].clone())
    }
    pub(crate) fn down(&mut self) -> Option<String> {
        if self.at >= self.items.len() {
            return None;
        }
        self.at += 1;
        Some(self.items.get(self.at).unwrap_or(&self.draft).clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn yukari_asagi_taslagi_geri_getirir() {
        let mut h = History::default();
        assert_eq!((h.up("x"), h.down()), (None, None));
        h.push("bir");
        h.push("iki");
        h.push("iki");
        assert_eq!(h.up("taslak").as_deref(), Some("iki"));
        assert_eq!(h.up("iki").as_deref(), Some("bir"));
        assert_eq!(h.up("bir"), None);
        assert_eq!(h.down().as_deref(), Some("iki"));
        assert_eq!(h.down().as_deref(), Some("taslak"));
        assert_eq!(h.down(), None);
    }
    #[test]
    fn sinirli() {
        let mut h = History::default();
        for i in 0..150 {
            h.push(&i.to_string());
        }
        assert_eq!(h.items.len(), LIMIT);
        assert_eq!(h.up("").as_deref(), Some("149"));
    }
}
