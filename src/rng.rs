//! Random numbers that repeat exactly: the same streams as numpy's `default_rng([seed, crc32(tag)])`,
//! so recipes saved by the first (Python) version still make the same textures.

const MULT: u128 = 0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645;

pub struct Rng {
    state: u128,
    inc: u128,
}

impl Rng {
    pub fn new(seed: u32, tag: &str) -> Rng {
        let mut hash = 0x43b0_d7e5u32;
        let mut hashmix = |value: u32| {
            let value = value ^ hash;
            hash = hash.wrapping_mul(0x931e_8875);
            let value = value.wrapping_mul(hash);
            value ^ (value >> 16)
        };
        let mut pool = [seed, crc32fast::hash(tag.as_bytes()), 0, 0].map(&mut hashmix);
        for src in 0..4 {
            for dst in 0..4 {
                if src != dst {
                    let y = hashmix(pool[src]);
                    let x = 0xca01_f9ddu32.wrapping_mul(pool[dst]).wrapping_sub(0x4973_f715u32.wrapping_mul(y));
                    pool[dst] = x ^ (x >> 16);
                }
            }
        }
        let mut hash = 0x8b51_f9ddu32;
        let words: Vec<u64> = (0..8)
            .map(|i| {
                let x = pool[i % 4] ^ hash;
                hash = hash.wrapping_mul(0x58f3_8ded);
                let x = x.wrapping_mul(hash);
                (x ^ (x >> 16)) as u64
            })
            .collect();
        let wide = |i: usize| ((words[i] | words[i + 1] << 32) as u128) << 64 | (words[i + 2] | words[i + 3] << 32) as u128;
        let mut r = Rng { state: 0, inc: wide(4) << 1 | 1 };
        r.step();
        r.state = r.state.wrapping_add(wide(0));
        r.step();
        r
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(MULT).wrapping_add(self.inc);
    }

    /// Jump ahead, as if `count` numbers had been drawn.
    pub fn skip(mut self, mut count: u64) -> Rng {
        let (mut mult, mut plus, mut m, mut p) = (1u128, 0u128, MULT, self.inc);
        while count > 0 {
            if count & 1 == 1 {
                mult = mult.wrapping_mul(m);
                plus = plus.wrapping_mul(m).wrapping_add(p);
            }
            p = m.wrapping_add(1).wrapping_mul(p);
            m = m.wrapping_mul(m);
            count >>= 1;
        }
        self.state = mult.wrapping_mul(self.state).wrapping_add(plus);
        self
    }

    /// 0 up to, but not including, 1.
    pub fn next(&mut self) -> f64 {
        self.step();
        let x = ((self.state >> 64) as u64 ^ self.state as u64).rotate_right((self.state >> 122) as u32);
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Bell curve, standard deviation 1.
    pub fn gauss(&mut self) -> f64 {
        let r = (-2.0 * (1.0 - self.next()).ln()).sqrt();
        r * (std::f64::consts::TAU * self.next()).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_numbers_as_numpy() {
        // np.random.default_rng([seed, zlib.crc32(tag)]).random(4)
        for (seed, tag, want) in include!("../tests/numpy_random.in") {
            let mut r = Rng::new(seed, tag);
            let got: Vec<f64> = (0..4).map(|_| r.next()).collect();
            assert_eq!(got, want, "{seed} {tag}");
            assert_eq!(Rng::new(seed, tag).skip(3).next(), want[3]);
        }
    }
}
