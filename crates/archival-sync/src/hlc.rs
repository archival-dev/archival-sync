use serde::{Deserialize, Serialize};

/// Hybrid logical clock. Ordering is `(ms, n)`.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize,
)]
pub struct Hlc {
    pub ms: u64,
    pub n: u32,
}

impl Hlc {
    pub fn new(ms: u64) -> Self {
        Hlc { ms, n: 0 }
    }

    /// Next local timestamp given the wall clock.
    pub fn tick(self, now_ms: u64) -> Hlc {
        if now_ms > self.ms {
            Hlc { ms: now_ms, n: 0 }
        } else {
            Hlc {
                ms: self.ms,
                n: self.n + 1,
            }
        }
    }

    /// The smallest timestamp that is `>= self` and strictly after `other`.
    pub fn after(self, other: Hlc) -> Hlc {
        if self > other {
            self
        } else {
            Hlc {
                ms: other.ms,
                n: other.n + 1,
            }
        }
    }

    pub fn to_bytes(self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[..8].copy_from_slice(&self.ms.to_be_bytes());
        out[8..].copy_from_slice(&self.n.to_be_bytes());
        out
    }
}
