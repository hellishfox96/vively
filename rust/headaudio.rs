//! Streaming Rust adaptation of HeadAudio by Mika Suominen (MIT).
//! See third_party/HeadAudio for the pinned model and license.
use std::{array::from_fn, f64::consts::PI, sync::OnceLock};

static MODEL: &[u8; 14352] = include_bytes!("../third_party/HeadAudio/model-en-mixed.bin");
const SIL: usize = 14;

struct Prototype {
    id: usize,
    mean: [f32; 12],
    lower: [f32; 78],
}
struct Tables {
    filter: [f32; 32],
    window: [f32; 512],
    twiddle: [(f32, f32); 256],
    bins: [usize; 42],
    dct: [[f32; 40]; 12],
    prototypes: Vec<Prototype>,
}
fn tables() -> &'static Tables {
    static DATA: OnceLock<Tables> = OnceLock::new();
    DATA.get_or_init(|| {
        let hamming = |i: usize, n: f64| 0.54 - 0.46 * (2. * PI * i as f64 / (n - 1.)).cos();
        let low = (1. + 30. / 700f64).ln();
        let high = (1. + 7800. / 700f64).ln();
        Tables {
            filter: from_fn(|i| {
                let x = i as f64 - 15.5;
                ((0.9 * PI * x).sin() / (PI * x) * hamming(i, 32.)) as f32
            }),
            window: from_fn(|i| hamming(i, 512.) as f32),
            twiddle: from_fn(|i| {
                let a = -PI * i as f64 / 256.;
                (a.cos() as f32, a.sin() as f32)
            }),
            bins: from_fn(|i| {
                ((low + (high - low) * i as f64 / 41.).exp_m1() * 700. * 512. / 16000.) as usize
            }),
            dct: from_fn(|i| {
                from_fn(|j| {
                    let k = (i + 1) as f64;
                    ((2. / 40f64).sqrt()
                        * (PI * k * (j as f64 + 0.5) / 40.).cos()
                        * (1. + 11. * (PI * k / 22.).sin())) as f32
                })
            }),
            prototypes: MODEL
                .chunks_exact(368)
                .map(|p| {
                    let read =
                        |i: usize| f32::from_le_bytes(p[8 + i * 4..12 + i * 4].try_into().unwrap());
                    Prototype {
                        id: p[7] as usize,
                        mean: from_fn(read),
                        lower: from_fn(|i| read(12 + i)),
                    }
                })
                .collect(),
        }
    })
}
pub(crate) fn classify(block: &[f32; 512]) -> usize {
    let t = tables();
    let mut fft = [(0f32, 0f32); 512];
    for (i, &sample) in block.iter().enumerate() {
        fft[i.reverse_bits() >> (usize::BITS - 9)].0 = sample * t.window[i];
    }
    for stage in 1..=9 {
        let n = 1 << stage;
        for chunk in fft.chunks_exact_mut(n) {
            let (left, right) = chunk.split_at_mut(n / 2);
            for (i, (a, b)) in left.iter_mut().zip(right).enumerate() {
                let (c, s) = t.twiddle[i * (512 / n)];
                let (x, y) = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                *b = (a.0 - x, a.1 - y);
                *a = (a.0 + x, a.1 + y);
            }
        }
    }
    let power: [f32; 256] = from_fn(|i| {
        let (x, y) = fft[i];
        (x * x + y * y) / 512.
    });
    let mel: [f32; 40] = from_fn(|i| {
        let (a, b, c) = (t.bins[i], t.bins[i + 1], t.bins[i + 2]);
        let mut sum = 1e-10;
        for k in a..b {
            sum += power[k] * (k - a) as f32 / (b - a) as f32;
        }
        for k in b..c {
            sum += power[k] * (c - k) as f32 / (c - b) as f32;
        }
        sum.log10()
    });
    let features = t
        .dct
        .each_ref()
        .map(|row| row.iter().zip(mel).map(|(x, y)| x * y).sum::<f32>().tanh());
    let mut best = (f32::INFINITY, SIL);
    for p in &t.prototypes {
        let diff: [f32; 12] = from_fn(|i| features[i] - p.mean[i]);
        let mut d = 0.;
        let mut pos = 0;
        for (i, &x) in diff.iter().enumerate() {
            for &y in &diff[..i] {
                d += 2. * x * y * p.lower[pos];
                pos += 1;
            }
            d += x * x * p.lower[pos];
            pos += 1;
        }
        if p.id == SIL {
            d /= 1.2
        }
        if d <= best.0 {
            best = (d, p.id)
        }
    }
    best.1
}

pub struct Detector {
    prev: f32,
    fir: [f32; 32],
    pos: usize,
    block: [f32; 512],
    used: usize,
    votes: [usize; 6],
    pub id: usize,
}
impl Default for Detector {
    fn default() -> Self {
        Self {
            prev: 0.,
            fir: [0.; 32],
            pos: 0,
            block: [0.; 512],
            used: 0,
            votes: [SIL; 6],
            id: SIL,
        }
    }
}
impl Detector {
    // WinMM: mono PCM16, 48 kHz. Keep overlap across buffer boundaries.
    pub fn push(&mut self, pcm: &[i16]) {
        let t = tables();
        for &v in pcm {
            let x = v as f32 / 32768.;
            self.fir[self.pos % 32] = x - 0.97 * self.prev;
            self.prev = x;
            self.pos = (self.pos + 1) % 96;
            if self.pos % 3 != 0 {
                continue;
            }
            self.block[self.used] = t
                .filter
                .iter()
                .enumerate()
                .map(|(i, f)| f * self.fir[(self.pos + i) % 32])
                .sum();
            self.used += 1;
            if self.used == 512 {
                self.votes.rotate_left(1);
                self.votes[5] = classify(&self.block);
                let mut counts = [0u8; 15];
                for v in self.votes {
                    counts[v] += 1;
                }
                self.id = (0..15).max_by_key(|&i| counts[i]).unwrap();
                self.block.copy_within(256.., 0);
                self.used = 256;
            }
        }
    }
    pub fn frame(&self) -> usize {
        // aa, E, I, O, U, PP, SS, TH, DD, FF, kk, nn, RR, CH, sil
        [5, 9, 7, 6, 8, 11, 13, 13, 1, 12, 1, 1, 1, 14, 0][self.id]
    }
}
#[cfg(test)]
#[test]
fn stream_continuity() {
    let pcm: Vec<_> = (0..48000)
        .map(|i| ((i as f32 * 0.087).sin() * 9000.) as i16)
        .collect();
    let mut a = Detector::default();
    let mut b = Detector::default();
    a.push(&pcm);
    for part in pcm.chunks(257) {
        b.push(part)
    }
    assert_eq!(a.votes, b.votes);
    assert_eq!(a.used, b.used);
    assert_eq!(a.block, b.block);
    assert_eq!(tables().prototypes.len(), 39);
    for p in &tables().prototypes {
        assert!(p.id <= SIL);
    }
}
