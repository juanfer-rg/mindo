use std::{fmt, str::FromStr, time::Duration};

use serde::{Deserialize, Serialize};

/// Time between automatic changes, written as `30s`, `15m` or `2h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Interval(u64);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IntervalError {
    #[error("invalid interval \"{0}\": use a whole number and a unit, such as 30s, 15m or 2h")]
    Syntax(String),
    #[error("interval \"{0}\" is too short: the minimum is 5s")]
    TooShort(String),
    #[error("interval \"{0}\" is too long: the maximum is 8760h")]
    TooLong(String),
}

impl Interval {
    /// Leaves enough time to prepare the next images.
    pub const MIN_SECONDS: u64 = 5;
    /// One year. Keeps timer arithmetic far from overflowing.
    pub const MAX_SECONDS: u64 = 8760 * 3600;

    pub fn as_duration(self) -> Duration {
        Duration::from_secs(self.0)
    }
}

impl Default for Interval {
    fn default() -> Self {
        Self(15 * 60)
    }
}

impl FromStr for Interval {
    type Err = IntervalError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let syntax = || IntervalError::Syntax(text.to_owned());
        let trimmed = text.trim();
        let digits = trimmed.trim_end_matches(|c: char| !c.is_ascii_digit());
        let unit = match trimmed[digits.len()..].trim_start() {
            "s" => 1,
            "m" => 60,
            "h" => 3600,
            _ => return Err(syntax()),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(syntax());
        }
        // Only digits are left, so a failure here means overflow.
        let seconds = digits
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_mul(unit))
            .filter(|&s| s <= Self::MAX_SECONDS)
            .ok_or_else(|| IntervalError::TooLong(text.to_owned()))?;
        if seconds < Self::MIN_SECONDS {
            return Err(IntervalError::TooShort(text.to_owned()));
        }
        Ok(Self(seconds))
    }
}

impl TryFrom<String> for Interval {
    type Error = IntervalError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Interval> for String {
    fn from(interval: Interval) -> Self {
        interval.to_string()
    }
}

impl fmt::Display for Interval {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.0 {
            s if s % 3600 == 0 => write!(f, "{}h", s / 3600),
            s if s % 60 == 0 => write!(f, "{}m", s / 60),
            s => write!(f, "{s}s"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(text: &str) -> u64 {
        text.parse::<Interval>().unwrap().as_duration().as_secs()
    }

    #[test]
    fn parses_every_unit() {
        assert_eq!(seconds("5s"), 5);
        assert_eq!(seconds("30s"), 30);
        assert_eq!(seconds("15m"), 900);
        assert_eq!(seconds("2h"), 7200);
        assert_eq!(seconds(" 15 m "), 900);
        assert_eq!(seconds("8760h"), Interval::MAX_SECONDS);
    }

    #[test]
    fn rejects_bad_syntax() {
        for text in ["", "s", "30", "-5s", "1.5h", "5 5s", "5d", "5ss", "5é", "+9s"] {
            let error = text.parse::<Interval>().unwrap_err();
            assert!(matches!(error, IntervalError::Syntax(_)), "{text}: {error}");
        }
    }

    #[test]
    fn enforces_the_limits() {
        for text in ["0s", "4s", "0h"] {
            let error = text.parse::<Interval>().unwrap_err();
            assert!(matches!(error, IntervalError::TooShort(_)), "{text}");
        }
        for text in ["8761h", "18446744073709551615h", "99999999999999999999s"] {
            let error = text.parse::<Interval>().unwrap_err();
            assert!(matches!(error, IntervalError::TooLong(_)), "{text}");
        }
    }

    #[test]
    fn prints_the_largest_exact_unit() {
        for (text, printed) in [("90s", "90s"), ("120s", "2m"), ("60m", "1h"), ("90m", "90m")] {
            assert_eq!(text.parse::<Interval>().unwrap().to_string(), printed);
        }
    }
}
