use std::time::{Duration, Instant};

/// Counts down to the next automatic change. It can be stopped and continue
/// later from the same point. `Instant` does not advance during suspension, so
/// resuming the computer does not trigger a change either.
#[derive(Clone, Copy, Debug)]
pub struct Timer {
    left: Duration,
    running_since: Option<Instant>,
}

impl Timer {
    pub fn new(interval: Duration) -> Self {
        Self { left: interval, running_since: None }
    }

    /// Starts counting again from the whole interval.
    pub fn restart(&mut self, interval: Duration, now: Instant) {
        self.left = interval;
        if self.running_since.is_some() {
            self.running_since = Some(now);
        }
    }

    pub fn set_running(&mut self, running: bool, now: Instant) {
        match (self.running_since, running) {
            (None, true) => self.running_since = Some(now),
            (Some(since), false) => {
                self.left = self.left.saturating_sub(now - since);
                self.running_since = None;
            }
            _ => {}
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        Some(self.running_since? + self.left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continues_from_where_it_stopped() {
        let second = Duration::from_secs(1);
        let start = Instant::now();
        let mut timer = Timer::new(10 * second);
        assert_eq!(timer.deadline(), None);
        timer.set_running(true, start);
        assert_eq!(timer.deadline(), Some(start + 10 * second));
        timer.set_running(true, start + second);
        assert_eq!(timer.deadline(), Some(start + 10 * second));

        timer.set_running(false, start + 4 * second);
        assert_eq!(timer.deadline(), None);
        timer.set_running(true, start + 100 * second);
        assert_eq!(timer.deadline(), Some(start + 106 * second));

        timer.restart(5 * second, start + 101 * second);
        assert_eq!(timer.deadline(), Some(start + 106 * second));
    }

    #[test]
    fn restarting_a_stopped_timer_does_not_start_it() {
        let mut timer = Timer::new(Duration::from_secs(10));
        timer.restart(Duration::from_secs(5), Instant::now());
        assert_eq!(timer.deadline(), None);
    }
}
