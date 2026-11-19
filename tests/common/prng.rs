//! A hand-rolled splitmix64 generator for the seeded property tests (G11).
//!
//! The machine is offline and `proptest`/`quickcheck` are not in the crate
//! cache, so the tests own their randomness. splitmix64 is the reference
//! generator (Steele, Lea, and Flood 2014): one 64-bit state word, three
//! multiply-xorshift mixes, no allocation. A fixed seed always produces the
//! same sequence, so a reported failing case can be reproduced by seed alone.
//!
//! Every method takes `&mut self`; there is no global state, so the tests can
//! run in parallel and each property gets its own fixed seed.
#![allow(dead_code)]

/// splitmix64 state.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

/// The splitmix64 gamma constant: the golden-ratio odd increment.
const GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
/// Mixing constant 1.
const MIX_A: u64 = 0xbf58_476d_1ce4_e5b9;
/// Mixing constant 2.
const MIX_B: u64 = 0x94d0_49bb_1331_11eb;

impl Rng {
    /// A generator whose sequence is determined entirely by `seed`.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GAMMA);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(MIX_A);
        z = (z ^ (z >> 27)).wrapping_mul(MIX_B);
        z ^ (z >> 31)
    }

    /// The next 32 random bits (the high half of the next word).
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// One random coin.
    pub fn next_bool(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }

    /// A value in `0..n`; `0` when `n` is `0` (the caller asked for no range).
    ///
    /// The modulo bias is irrelevant for generators whose inputs are already
    /// far from the 2^64 boundary; the properties never depend on uniformity.
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next_u64() % n
        }
    }

    /// `len` arbitrary bytes.
    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let word = self.next_u64().to_le_bytes();
            let take = (len - out.len()).min(word.len());
            out.extend_from_slice(&word[..take]);
        }
        out
    }

    /// `len` printable ASCII characters (`0x20..=0x7e`).
    pub fn ascii(&mut self, len: usize) -> String {
        (0..len)
            .map(|_| char::from(b' ' + self.below(95) as u8))
            .collect()
    }

    /// One element of a non-empty slice.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        assert!(!items.is_empty(), "pick() needs a non-empty slice");
        &items[self.below(items.len() as u64) as usize]
    }
}
