pub(super) struct Type3Random {
    state: [u32; 31],
    front: usize,
    rear: usize,
}

impl Type3Random {
    /// The Crayon2 host adapter and the Pencil AOSP bionic model seed with unsigned words.
    pub(super) fn from_unsigned_seed(seed: u32) -> Self {
        Self::from_seed(seed, |word| {
            let next = park_miller_step(i64::from(word));
            if next <= 0 {
                (next + 0x7fff_ffff) as u32
            } else {
                next as u32
            }
        })
    }

    /// glibc 2.41 treats each word as int32_t and substitutes one for a zero seed.
    pub(super) fn from_glibc_seed(seed: u32) -> Self {
        Self::from_seed(seed.max(1), |word| {
            let next = park_miller_step(i64::from(word as i32));
            if next < 0 {
                (next + 0x7fff_ffff) as u32
            } else {
                next as u32
            }
        })
    }

    fn from_seed(seed: u32, next_word: impl Fn(u32) -> u32) -> Self {
        let mut state = [0; 31];
        state[0] = seed;
        for i in 1..state.len() {
            state[i] = next_word(state[i - 1]);
        }
        let mut random = Self {
            state,
            front: 3,
            rear: 0,
        };
        for _ in 0..310 {
            random.next();
        }
        random
    }

    pub(super) fn next(&mut self) -> u32 {
        let sum = self.state[self.front].wrapping_add(self.state[self.rear]);
        self.state[self.front] = sum;
        self.front = (self.front + 1) % self.state.len();
        self.rear = (self.rear + 1) % self.state.len();
        sum >> 1
    }
}

fn park_miller_step(previous: i64) -> i64 {
    16_807 * (previous % 127_773) - 2_836 * (previous / 127_773)
}

#[cfg(test)]
mod tests {
    use super::Type3Random;

    #[test]
    fn unsigned_seed_boundaries_match_crayon_capture_adapter() {
        // First two draws of _CrayonBionicRandom in tools/crayon2-varied-path/capture.py.
        for (seed, expected) in [
            (0, [2_059_215_011, 2_052_119_187]),
            (0x7fff_ffff, [977_399_425, 2_046_899_839]),
            (0x8000_0000, [722_473_798, 841_711_538]),
            (u32::MAX, [1_788_141_860, 836_492_190]),
        ] {
            let mut rng = Type3Random::from_unsigned_seed(seed);
            assert_eq!([rng.next(), rng.next()], expected, "seed {seed:#010x}");
        }
    }
}
