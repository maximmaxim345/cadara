//! Wall clock times as the local date and time labels of the History timeline and of comments.

use std::time::{SystemTime, UNIX_EPOCH};

/// A moment in the local time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

impl Local {
    #[must_use]
    pub fn of(time: SystemTime) -> Self {
        let millis = time
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        local(i64::try_from(millis).unwrap_or(i64::MAX))
    }

    /// `millis` milliseconds since 1970.
    #[must_use]
    pub fn of_millis(millis: u64) -> Self {
        local(i64::try_from(millis).unwrap_or(i64::MAX))
    }

    #[must_use]
    pub const fn same_day(self, other: Self) -> bool {
        self.year == other.year && self.month == other.month && self.day == other.day
    }

    /// Like "17 Dec".
    #[must_use]
    pub fn date(self) -> String {
        let month = MONTHS[(self.month.clamp(1, 12) - 1) as usize];
        format!("{} {month}", self.day)
    }

    /// Like "10:38".
    #[must_use]
    pub fn clock(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// Like "17 Dec, 10:38".
    #[must_use]
    pub fn label(self) -> String {
        format!("{}, {}", self.date(), self.clock())
    }

    /// Like "Today 10:38" on the day of `now`, else [`Self::label`] with the year if it differs.
    #[must_use]
    pub fn when(self, now: Self) -> String {
        if self.same_day(now) {
            format!("Today {}", self.clock())
        } else if self.year == now.year {
            self.label()
        } else {
            format!("{} {}, {}", self.date(), self.year, self.clock())
        }
    }

    /// Like "2026-12-17 10-38", for a file name.
    #[must_use]
    pub fn stamp(self) -> String {
        format!(
            "{}-{:02}-{:02} {:02}-{:02}",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }
}

/// Milliseconds since 1970 on this computer's clock.
#[must_use]
pub fn now() -> u64 {
    #[cfg(target_arch = "wasm32")]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole milliseconds since 1970"
    )]
    return js_sys::Date::now() as u64;
    #[cfg(not(target_arch = "wasm32"))]
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(target_arch = "wasm32")]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a date's parts are small whole numbers"
)]
fn local(millis: i64) -> Local {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(millis as f64));
    Local {
        year: date.get_full_year() as i32,
        month: date.get_month() + 1,
        day: date.get_date(),
        hour: date.get_hours(),
        minute: date.get_minutes(),
    }
}

#[cfg(unix)]
#[allow(
    clippy::cast_sign_loss,
    reason = "localtime_r gives non negative months, days, hours and minutes"
)]
fn local(millis: i64) -> Local {
    let secs: libc::time_t = millis.div_euclid(1000);
    // SAFETY: `localtime_r` writes only into `tm`, which outlives the call.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&raw const secs, &raw mut tm).is_null() {
            return utc(millis);
        }
        tm
    };
    Local {
        year: tm.tm_year + 1900,
        month: tm.tm_mon as u32 + 1,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
    }
}

#[cfg(not(any(unix, target_arch = "wasm32")))]
fn local(millis: i64) -> Local {
    utc(millis)
}

/// `millis` since 1970 in UTC, for systems whose time zone the app does not read.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a date's parts are small whole numbers"
)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn utc(millis: i64) -> Local {
    let secs = millis.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    // Days to a civil date, after Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Local {
        year: year as i32,
        month: month as u32,
        day: day as u32,
        hour: (of_day / 3600) as u32,
        minute: (of_day / 60 % 60) as u32,
    }
}
