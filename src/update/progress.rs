use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct DownloadProgress(Mutex<Option<Transfer>>);

struct Transfer {
    received: u64,
    total: u64,
    sampled_bytes: u64,
    sampled_at: Instant,
    rate: Option<u64>,
}

pub(crate) struct Sample {
    pub percent: i32,
    pub amount: String,
    pub speed: String,
}

impl DownloadProgress {
    pub(super) fn start(&self, total: u64) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Transfer {
            received: 0,
            total,
            sampled_bytes: 0,
            sampled_at: Instant::now(),
            rate: None,
        });
    }

    pub(super) fn received(&self, bytes: u64) {
        if let Some(transfer) = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            transfer.received = bytes;
        }
    }

    pub(crate) fn sample(&self) -> Option<Sample> {
        Some(
            self.0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()?
                .sample(Instant::now()),
        )
    }
}

impl Transfer {
    fn sample(&mut self, now: Instant) -> Sample {
        let elapsed = now.duration_since(self.sampled_at);
        if elapsed >= Duration::from_millis(250) {
            // After the window was hidden, wait for a fresh interval instead of showing a stale rate.
            self.rate = (elapsed <= Duration::from_secs(2)).then(|| {
                ((self.received - self.sampled_bytes) as f64 / elapsed.as_secs_f64()).round() as u64
            });
            self.sampled_bytes = self.received;
            self.sampled_at = now;
        }
        Sample {
            percent: (self.received * 100 / self.total) as i32,
            amount: format!("{} / {}", byte_size(self.received), byte_size(self.total)),
            speed: self
                .rate
                .map(|rate| format!("{}/s", byte_size(rate)))
                .unwrap_or_default(),
        }
    }
}

fn byte_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_payload_rate_and_drops_stale_speed() {
        let now = Instant::now();
        let mut transfer = Transfer {
            received: 1024,
            total: 4096,
            sampled_at: now,
            sampled_bytes: 0,
            rate: None,
        };
        assert!(transfer.sample(now).speed.is_empty());
        let first = transfer.sample(now + Duration::from_millis(500));
        assert_eq!(first.percent, 25);
        assert_eq!(first.amount, "1.0 KiB / 4.0 KiB");
        assert_eq!(first.speed, "2.0 KiB/s");
        assert_eq!(transfer.sample(now + Duration::from_secs(1)).speed, "0 B/s");
        transfer.received = 4096;
        let resumed = transfer.sample(now + Duration::from_secs(10));
        assert!(resumed.speed.is_empty());
        assert_eq!(resumed.percent, 100);
    }
}
