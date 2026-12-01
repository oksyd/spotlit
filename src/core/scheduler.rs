use jiff::{SignedDuration, Timestamp};

#[derive(Debug, Clone, Copy)]
pub struct SchedulerSettings {
    pub auto_sync_lock_screen: bool,
    pub sync_interval_minutes: u32,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum SchedulerDecision {
    SyncNow,
    Wait,
    Disabled,
}

impl SchedulerSettings {
    pub fn decide(&self, last_synced_at: Option<Timestamp>) -> SchedulerDecision {
        self.decide_at(last_synced_at, Timestamp::now())
    }

    fn decide_at(&self, last_synced_at: Option<Timestamp>, now: Timestamp) -> SchedulerDecision {
        if !self.auto_sync_lock_screen {
            return SchedulerDecision::Disabled;
        }

        let Some(last_synced_at) = last_synced_at else {
            return SchedulerDecision::SyncNow;
        };

        let interval = SignedDuration::from_mins(i64::from(self.sync_interval_minutes.max(1)));
        if now.duration_since(last_synced_at) >= interval {
            SchedulerDecision::SyncNow
        } else {
            SchedulerDecision::Wait
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, Timestamp};

    use super::{SchedulerDecision, SchedulerSettings};

    #[test]
    fn scheduler_is_disabled_when_auto_sync_is_off() {
        let settings = SchedulerSettings {
            auto_sync_lock_screen: false,
            sync_interval_minutes: 30,
        };

        assert_eq!(settings.decide(None), SchedulerDecision::Disabled);
    }

    #[test]
    fn scheduler_syncs_when_no_previous_sync_exists() {
        let settings = SchedulerSettings {
            auto_sync_lock_screen: true,
            sync_interval_minutes: 30,
        };

        assert_eq!(settings.decide(None), SchedulerDecision::SyncNow);
    }

    #[test]
    fn scheduler_waits_until_interval_has_elapsed() {
        let settings = SchedulerSettings {
            auto_sync_lock_screen: true,
            sync_interval_minutes: 30,
        };

        let last: Timestamp = "2026-12-01T00:00:00Z".parse().unwrap();
        let due = last + SignedDuration::from_mins(30);

        for (now, expected) in [
            (last + SignedDuration::from_mins(5), SchedulerDecision::Wait),
            (due - SignedDuration::from_nanos(1), SchedulerDecision::Wait),
            (due, SchedulerDecision::SyncNow),
            (
                due + SignedDuration::from_nanos(1),
                SchedulerDecision::SyncNow,
            ),
        ] {
            assert_eq!(settings.decide_at(Some(last), now), expected, "{now}");
        }
    }

    #[test]
    fn scheduler_waits_when_previous_sync_is_in_the_future() {
        let settings = SchedulerSettings {
            auto_sync_lock_screen: true,
            sync_interval_minutes: 30,
        };
        let now: Timestamp = "2026-12-01T00:00:00Z".parse().unwrap();

        assert_eq!(
            settings.decide_at(Some(now + SignedDuration::from_mins(1)), now),
            SchedulerDecision::Wait
        );
    }

    #[test]
    fn scheduler_clamps_zero_interval_and_handles_maximum_interval() {
        let last: Timestamp = "0001-01-01T00:00:00Z".parse().unwrap();

        for minutes in [0, u32::MAX] {
            let settings = SchedulerSettings {
                auto_sync_lock_screen: true,
                sync_interval_minutes: minutes,
            };
            let due = last + SignedDuration::from_mins(i64::from(minutes.max(1)));
            assert_eq!(
                settings.decide_at(Some(last), due - SignedDuration::from_nanos(1)),
                SchedulerDecision::Wait
            );
            assert_eq!(
                settings.decide_at(Some(last), due),
                SchedulerDecision::SyncNow
            );
        }
    }

    #[test]
    fn scheduler_uses_elapsed_time_across_daylight_saving_transitions() {
        let settings = SchedulerSettings {
            auto_sync_lock_screen: true,
            sync_interval_minutes: 30,
        };

        for (last, before_due, due) in [
            (
                "2026-03-29T01:45:00+01:00",
                "2026-03-29T03:14:59+02:00",
                "2026-03-29T03:15:00+02:00",
            ),
            (
                "2026-10-25T02:45:00+02:00",
                "2026-10-25T02:14:59+01:00",
                "2026-10-25T02:15:00+01:00",
            ),
        ] {
            let last = last.parse().unwrap();
            assert_eq!(
                settings.decide_at(Some(last), before_due.parse().unwrap()),
                SchedulerDecision::Wait
            );
            assert_eq!(
                settings.decide_at(Some(last), due.parse().unwrap()),
                SchedulerDecision::SyncNow
            );
        }
    }
}
