//! Wall clock times as the local date and time labels of the History timeline and of comments.

use crate::words;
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

const MONTHS: [texts::Text; 12] = [
    words::kit_month_1,
    words::kit_month_2,
    words::kit_month_3,
    words::kit_month_4,
    words::kit_month_5,
    words::kit_month_6,
    words::kit_month_7,
    words::kit_month_8,
    words::kit_month_9,
    words::kit_month_10,
    words::kit_month_11,
    words::kit_month_12,
];

impl Local {
    #[must_use]
    pub fn now() -> Self {
        local(i64::try_from(project::now_wall_clock()).unwrap_or(i64::MAX))
    }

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
        words::kit_date(self.day, month())
    }

    /// The day as a label under the timeline on the day of `today`: "Today", "Yesterday",
    /// "Tue 15 Dec", or "15 Dec 2025" in another year.
    #[must_use]
    pub fn day(self, today: Self) -> String {
        match today.days() - self.days() {
            0 => words::kit_today().into(),
            1 => words::kit_yesterday().into(),
            _ if self.year == today.year => words::kit_date_weekday(self.weekday(), self.date()),
            _ => words::kit_date_year(self.date(), self.year),
        }
    }

    /// The days since 1970, after Howard Hinnant's `days_from_civil`.
    fn days(self) -> i64 {
        let (month, day) = (i64::from(self.month), i64::from(self.day));
        let year = i64::from(self.year) - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let of_era = year.rem_euclid(400);
        let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
    }

    fn weekday(self) -> &'static str {
        // 1970 started on a Thursday.
        const DAYS: [texts::Text; 7] = [
            words::kit_thursday,
            words::kit_friday,
            words::kit_saturday,
            words::kit_sunday,
            words::kit_monday,
            words::kit_tuesday,
            words::kit_wednesday,
        ];
        DAYS[usize::try_from(self.days().rem_euclid(7)).unwrap_or(0)]()
    }

    /// Like "10:38".
    #[must_use]
    pub fn clock(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// Like "17 Dec, 10:38".
    #[must_use]
    pub fn label(self) -> String {
        words::kit_date_time(self.date(), self.clock())
    }

    /// Like "Today 10:38" on the day of `now`, else [`Self::label`] with the year if it differs.
    #[must_use]
    pub fn when(self, now: Self) -> String {
        if self.same_day(now) {
            words::kit_today_time(self.clock())
        } else if self.year == now.year {
            self.label()
        } else {
            words::kit_date_year_time(self.date(), self.year, self.clock())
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
