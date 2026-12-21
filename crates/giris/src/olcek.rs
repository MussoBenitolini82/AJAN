//! BGRA goruntu icin alan ortalamali kucultme ve hizli ozet (saf kod).

/// Bir DIB'in kirpilmis gorunumu; `stride` satir basina bayt.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl<'a> View<'a> {
    fn row(&self, y: usize) -> &'a [u8] {
        let start = (self.y + y) * self.stride + self.x * 4;
        &self.data[start..start + self.w * 4]
    }

    /// Alfa baytini saymayan 64 bitlik ozet.
    pub(crate) fn hash(&self) -> u64 {
        const K: u64 = 0x9E37_79B9_7F4A_7C15;
        const RGB2: u64 = 0x00FF_FFFF_00FF_FFFF;
        let mut lanes = [self.w as u64 ^ K, self.h as u64, K.rotate_left(17), K.rotate_left(41)];
        for y in 0..self.h {
            let (blocks, rest) = self.row(y).as_chunks::<32>();
            for b in blocks {
                for (i, lane) in lanes.iter_mut().enumerate() {
                    let v = u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()) & RGB2;
                    *lane = (*lane ^ v).wrapping_mul(K).rotate_left(29);
                }
            }
            for px in rest.as_chunks::<4>().0 {
                let v = u32::from_le_bytes(*px) & 0x00FF_FFFF;
                lanes[0] = (lanes[0] ^ u64::from(v)).wrapping_mul(K).rotate_left(29);
            }
        }
        let mut h = K;
        for lane in lanes {
            h = (h ^ lane).wrapping_mul(K);
            h ^= h >> 32;
        }
        h
    }

    pub(crate) fn scaled(&self, dw: usize, dh: usize) -> Vec<u8> {
        if (dw, dh) == (self.w, self.h) {
            return (0..self.h).flat_map(|y| self.row(y)).copied().collect();
        }
        let (cols, rows) = (weights(self.w, dw), weights(self.h, dh));
        let mut out = vec![0u8; dw * dh * 4];
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        let band = dh.div_ceil(workers);
        std::thread::scope(|s| {
            for (part, spans) in out.chunks_mut(band * dw * 4).zip(rows.chunks(band)) {
                let cols = &cols;
                s.spawn(move || self.scale_band(part, dw, spans, cols));
            }
        });
        out
    }

    fn scale_band(&self, out: &mut [u8], dw: usize, rows: &[Span], cols: &[Span]) {
        // Agirliklar toplami 256: 255*256 u16'ya sigar, dikey gecis iyi vektorlesir.
        let mut acc = vec![0u16; self.w * 4];
        for (dst, span) in out.chunks_exact_mut(dw * 4).zip(rows) {
            acc.fill(0);
            for (i, &wy) in span.w.iter().enumerate() {
                for (a, &s) in acc.iter_mut().zip(self.row(span.start + i)) {
                    *a += u16::from(s) * wy;
                }
            }
            for (px, span) in dst.as_chunks_mut::<4>().0.iter_mut().zip(cols) {
                let mut sum = [0u32; 3];
                let src = &acc[span.start * 4..(span.start + span.w.len()) * 4];
                for (s, &wx) in src.as_chunks::<4>().0.iter().zip(&span.w) {
                    for c in 0..3 {
                        sum[c] += u32::from(s[c]) * u32::from(wx);
                    }
                }
                for c in 0..3 {
                    px[c] = ((sum[c] + 0x8000) >> 16) as u8;
                }
                px[3] = 255;
            }
        }
    }
}

struct Span {
    start: usize,
    w: Vec<u16>,
}

/// Her hedef pikselin kaynak araligi; agirliklarin toplami tam 256.
fn weights(src: usize, dst: usize) -> Vec<Span> {
    (0..dst)
        .map(|d| {
            // Konumlar 1/dst piksel biriminde: yuvarlama hatasi birikmez.
            let (a, b) = (d * src, (d + 1) * src);
            let start = a / dst;
            let end = b.div_ceil(dst).max(start + 1);
            let mut before = 0;
            let w = (start..end)
                .map(|s| {
                    let edge = ((s + 1) * dst).min(b) - a;
                    let total = (edge * 256 + (b - a) / 2) / (b - a);
                    let w = (total - before) as u16;
                    before = total;
                    w
                })
                .collect();
            Span { start, w }
        })
        .collect()
}

/// Oran korunur, hicbir zaman buyutulmez.
pub(crate) fn fit(w: usize, h: usize, max_edge: usize) -> (usize, usize) {
    let long = w.max(h);
    if long <= max_edge {
        return (w, h);
    }
    let f = |v: usize| ((v * max_edge + long / 2) / long).max(1);
    (f(w), f(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(data: &[u8], w: usize, h: usize) -> View<'_> {
        View { data, stride: w * 4, x: 0, y: 0, w, h }
    }

    #[test]
    fn boyut_orani_ve_siniri() {
        assert_eq!(fit(1920, 1200, 1280), (1280, 800));
        assert_eq!(fit(1200, 1920, 1280), (800, 1280));
        assert_eq!(fit(640, 480, 1280), (640, 480));
        assert_eq!(fit(5000, 2, 100), (100, 1));
    }

    #[test]
    fn agirliklar_tam_256() {
        for (s, d) in [(1920, 1280), (1921, 777), (7, 7), (1000, 1), (3, 2)] {
            let spans = weights(s, d);
            assert!(spans.iter().all(|x| x.w.iter().map(|&v| u32::from(v)).sum::<u32>() == 256));
            let last = spans.last().unwrap();
            assert_eq!(last.start + last.w.len(), s);
        }
    }

    #[test]
    fn kucultme_ortalar_ve_kirpar() {
        // 4x2: solda beyaz, sagda siyah; disaridaki sutun sonuca karismamali.
        let mut d = vec![0u8; 4 * 2 * 4];
        for y in 0..2 {
            d[y * 16..y * 16 + 8].fill(255);
        }
        assert_eq!(view(&d, 4, 2).scaled(2, 1), [255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(view(&d, 4, 2).scaled(1, 1)[..3], [128; 3]);
        let right = View { data: &d, stride: 16, x: 2, y: 0, w: 2, h: 2 };
        assert_eq!(right.scaled(1, 1)[..3], [0; 3]);
    }

    #[test]
    fn ozet_rengi_gorur_alfayi_gormez() {
        let mut d = vec![7u8; 11 * 3 * 4];
        let h = view(&d, 11, 3).hash();
        d[3] = 99;
        d[10 * 4 + 3] = 1;
        assert_eq!(view(&d, 11, 3).hash(), h);
        for i in [0, 10 * 4 + 1] {
            let mut e = d.clone();
            e[i] ^= 1;
            assert_ne!(view(&e, 11, 3).hash(), h);
        }
        assert_ne!(view(&d, 3, 11).hash(), h);
    }
}
