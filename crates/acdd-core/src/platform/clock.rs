//! Pure-Rust constructor-injected wall-clock seam (`Clock`, `SystemClock`, `FakeClock`).

use super::telemetry::{civil_parts_from_unix_ms, unix_epoch_ms};

/// Wall-clock source injected into state commands so production uses [`SystemClock`] and tests
/// can advance deterministic timestamps without ambient wall-clock reads.
pub trait Clock: Send + Sync {
    /// Returns whole milliseconds elapsed since `UNIX_EPOCH`.
    fn unix_epoch_ms(&self) -> u128;

    /// Returns the current UTC timestamp formatted as `%Y-%m-%dT%H:%M:%S.fffZ`.
    fn now_utc_iso_ms(&self) -> String {
        let (year, m, d, hour, minute, second, millis) =
            civil_parts_from_unix_ms(self.unix_epoch_ms());
        format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
    }

    /// Returns the current UTC timestamp formatted compactly as `%Y%m%d%H%M%S`.
    fn now_utc_compact(&self) -> String {
        let (year, m, d, hour, minute, second, _) = civil_parts_from_unix_ms(self.unix_epoch_ms());
        format!("{year:04}{m:02}{d:02}{hour:02}{minute:02}{second:02}")
    }
}

/// Production [`Clock`] backed by [`std::time::SystemTime`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn unix_epoch_ms(&self) -> u128 {
        unix_epoch_ms()
    }
}

/// Deterministic test [`Clock`] backed by an atomic millisecond counter.
#[cfg(any(test, feature = "test-support"))]
pub struct FakeClock {
    epoch_ms: std::sync::atomic::AtomicU64,
}

#[cfg(any(test, feature = "test-support"))]
impl FakeClock {
    /// Creates a fake clock initialized to `epoch_ms` milliseconds since `UNIX_EPOCH`.
    pub fn new(epoch_ms: u64) -> Self {
        Self {
            epoch_ms: std::sync::atomic::AtomicU64::new(epoch_ms),
        }
    }

    /// Advances the fake clock forward by `delta_ms` milliseconds.
    pub fn advance_ms(&self, delta_ms: u64) {
        self.epoch_ms
            .fetch_add(delta_ms, std::sync::atomic::Ordering::SeqCst);
    }

    /// Sets the fake clock to `epoch_ms` milliseconds since `UNIX_EPOCH`.
    pub fn set_ms(&self, epoch_ms: u64) {
        self.epoch_ms
            .store(epoch_ms, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Clock for FakeClock {
    fn unix_epoch_ms(&self) -> u128 {
        u128::from(self.epoch_ms.load(std::sync::atomic::Ordering::SeqCst))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_clock_formats_and_advances_deterministically() {
        // 2026-01-02T03:04:05.678Z
        let clock = FakeClock::new(1_767_323_045_678);
        assert_eq!(clock.unix_epoch_ms(), 1_767_323_045_678);
        assert_eq!(clock.now_utc_iso_ms(), "2026-01-02T03:04:05.678Z");
        assert_eq!(clock.now_utc_compact(), "20260102030405");

        clock.advance_ms(1_500);
        assert_eq!(clock.now_utc_iso_ms(), "2026-01-02T03:04:07.178Z");
        assert_eq!(clock.now_utc_compact(), "20260102030407");

        clock.set_ms(0);
        assert_eq!(clock.now_utc_iso_ms(), "1970-01-01T00:00:00.000Z");
        assert_eq!(clock.now_utc_compact(), "19700101000000");
    }
}
