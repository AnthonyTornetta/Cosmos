//! Seeded noise and random numbers for the planet map.
//!
//! Only integer math, `+ - * /`, `floor` and `sqrt` are used here: those give bit-identical
//! results on every machine, so the server and every client build exactly the same map.

/// Mixes a 64-bit value (SplitMix64's finalizer).
pub fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A small deterministic random number generator.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// Creates a generator for one purpose (`stream`) of one planet (`seed`).
    pub fn new(seed: u64, stream: u64) -> Self {
        Self(mix64(seed ^ mix64(stream.wrapping_add(0x9E37_79B9_7F4A_7C15))))
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix64(self.0)
    }

    /// A random number in [0, 1).
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A random number in [lo, hi).
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }

    /// A random integer in [lo, hi).
    pub fn range_usize(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.next_u64() % (hi - lo) as u64) as usize
    }

    /// A random unit vector, uniformly distributed over the sphere.
    pub fn unit_vector(&mut self) -> [f32; 3] {
        loop {
            let p = [self.range(-1.0, 1.0), self.range(-1.0, 1.0), self.range(-1.0, 1.0)];
            let len2 = p[0] * p[0] + p[1] * p[1] + p[2] * p[2];
            if len2 > 0.01 && len2 <= 1.0 {
                let len = len2.sqrt();
                return [p[0] / len, p[1] / len, p[2] / len];
            }
        }
    }
}

/// Seeded 3D gradient noise in about [-1, 1].
#[derive(Clone, Copy, Debug)]
pub struct Noise {
    seed: u64,
}

const GRADIENTS: [[f32; 3]; 12] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
];

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Noise {
    /// Creates noise for one purpose (`stream`) of one planet (`seed`).
    pub fn new(seed: u64, stream: u64) -> Self {
        Self {
            seed: mix64(seed ^ mix64(stream ^ 0xD1B5_4A32_D192_ED03)),
        }
    }

    fn gradient(&self, x: i64, y: i64, z: i64) -> [f32; 3] {
        let h = mix64(
            self.seed
                ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9),
        );
        GRADIENTS[(h % 12) as usize]
    }

    /// Gradient noise at `p`, in about [-1, 1].
    pub fn sample(&self, p: [f32; 3]) -> f32 {
        let cell = [p[0].floor(), p[1].floor(), p[2].floor()];
        let f = [p[0] - cell[0], p[1] - cell[1], p[2] - cell[2]];
        let c = [cell[0] as i64, cell[1] as i64, cell[2] as i64];

        let corner = |dx: i64, dy: i64, dz: i64| {
            let g = self.gradient(c[0] + dx, c[1] + dy, c[2] + dz);
            g[0] * (f[0] - dx as f32) + g[1] * (f[1] - dy as f32) + g[2] * (f[2] - dz as f32)
        };

        let u = [fade(f[0]), fade(f[1]), fade(f[2])];
        let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), u[0]);
        let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), u[0]);
        let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), u[0]);
        let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), u[0]);
        lerp(lerp(x00, x10, u[1]), lerp(x01, x11, u[1]), u[2])
    }

    /// Fractal noise: `octaves` layers, each at twice the frequency and half the amplitude of the
    /// last. In about [-1, 1].
    pub fn fbm(&self, p: [f32; 3], octaves: u32) -> f32 {
        let mut sum = 0.0;
        let mut amplitude = 1.0;
        let mut norm = 0.0;
        let mut q = p;
        for octave in 0..octaves {
            // Shift each octave so they don't all share a lattice point at the origin.
            let shift = octave as f32 * 17.31;
            sum += amplitude * self.sample([q[0] + shift, q[1] - shift, q[2] + shift * 0.5]);
            norm += amplitude;
            amplitude *= 0.5;
            q = [q[0] * 2.0, q[1] * 2.0, q[2] * 2.0];
        }
        // Raw gradient noise rarely leaves [-0.7, 0.7], so stretch it a little.
        (sum / norm * 1.4).clamp(-1.0, 1.0)
    }
}

/// `e^x` using only arithmetic (so it's identical on every machine). Accurate to about 1e-6
/// relative for x in [-30, 30].
pub fn exp(x: f32) -> f32 {
    let x = x.clamp(-80.0, 80.0);
    // e^x = 2^k * e^r, with |r| <= ln(2) / 2.
    const LN2: f32 = std::f32::consts::LN_2;
    let k = (x / LN2 + 0.5).floor();
    let r = x - k * LN2;
    let mut e = 1.0 + r * (1.0 + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0 + r * (1.0 / 720.0))))));
    let mut k = k as i32;
    while k > 0 {
        e *= 2.0;
        k -= 1;
    }
    while k < 0 {
        e *= 0.5;
        k += 1;
    }
    e
}

/// Smooth Hermite step from 0 at `lo` to 1 at `hi`.
pub fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_matches_std() {
        for k in -200..=200 {
            let x = k as f32 * 0.1;
            let rel = (exp(x) - x.exp()).abs() / x.exp();
            assert!(rel < 2e-6, "{x}: {} vs {}", exp(x), x.exp());
        }
    }

    #[test]
    fn noise_is_continuous_and_bounded() {
        let noise = Noise::new(7, 1);
        let mut previous = noise.sample([0.0, 0.3, 0.7]);
        for k in 1..2000 {
            let x = k as f32 * 0.003;
            let v = noise.sample([x, 0.3 + x * 0.5, 0.7]);
            assert!(v.abs() <= 1.0);
            assert!((v - previous).abs() < 0.05);
            previous = v;
        }
    }
}
