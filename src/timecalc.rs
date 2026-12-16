//! 時間差計算：年、月、日、時、分。
//!
//! 先算整月數（月底以該月最後一天計，例如 1/31 加一個月是 2/28 或 2/29），
//! 剩下不足一個月的部分再換算成日、時、分。最小單位是分鐘，秒數一律捨去。

use chrono::{Datelike, Local, Months, NaiveDateTime, Timelike};

/// 各單位的顯示文字，順序與 [`diff`] 的回傳值相同。
pub const UNITS: [&str; 5] = ["年", "月", "日", "時", "分"];

/// 一列計數的狀態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// 起始時間還沒到。
    NotStarted,
    /// 正在計數：[年, 月, 日, 時, 分]。
    Running([i64; 5]),
    /// 已過截止時間，值是超過多久：[年, 月, 日, 時, 分]。
    Overdue([i64; 5]),
}

/// 把秒與更小的單位捨去。
pub fn truncate_to_minute(t: NaiveDateTime) -> NaiveDateTime {
    t.with_second(0).and_then(|t| t.with_nanosecond(0)).unwrap_or(t)
}

/// 現在的本地時間（捨去秒數）。
pub fn now_minute() -> NaiveDateTime {
    truncate_to_minute(Local::now().naive_local())
}

/// 計算 `a` 到 `b` 的差距，回傳 [年, 月, 日, 時, 分]。`b` 不晚於 `a` 時回傳全 0。
pub fn diff(a: NaiveDateTime, b: NaiveDateTime) -> [i64; 5] {
    let a = truncate_to_minute(a);
    let b = truncate_to_minute(b);
    if b <= a {
        return [0; 5];
    }
    let add_months = |m: i64| a.checked_add_months(Months::new(m as u32)).unwrap_or(a);
    let mut months =
        i64::from(b.year() - a.year()) * 12 + i64::from(b.month()) - i64::from(a.month());
    // 同月份但日期或時刻還沒到，最後一個月不算滿。
    if add_months(months) > b {
        months -= 1;
    }
    let rest = (b - add_months(months)).num_minutes();
    [months / 12, months % 12, rest / 1440, rest % 1440 / 60, rest % 60]
}

/// 「已經過」列：從 `start` 到 `now`。
pub fn elapsed(start: NaiveDateTime, now: NaiveDateTime) -> Status {
    if now < start {
        Status::NotStarted
    } else {
        Status::Running(diff(start, now))
    }
}

/// 「倒數」列：從 `now` 到 `end`；過了截止時間就改算超過多久。
pub fn countdown(now: NaiveDateTime, end: NaiveDateTime) -> Status {
    if now >= end {
        Status::Overdue(diff(end, now))
    } else {
        Status::Running(diff(now, end))
    }
}

/// 要顯示的數值與單位：開頭為 0 的單位不顯示，之後的 0 保留（版面才不會跳動），「分」一定顯示。
pub fn visible_parts(v: &[i64; 5]) -> impl Iterator<Item = (i64, &'static str)> + '_ {
    let first = v[..4].iter().position(|&n| n != 0).unwrap_or(4);
    (first..5).map(move |i| (v[i], UNITS[i]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, 0).unwrap()
    }

    #[test]
    fn month_end_uses_last_day_of_month() {
        // 1/31 加一個月是 2/28，再到 3/1 是 1 天。
        assert_eq!(diff(dt(2027, 1, 31, 0, 0), dt(2027, 3, 1, 0, 0)), [0, 1, 1, 0, 0]);
        // 閏年：1/31 加一個月是 2/29。
        assert_eq!(diff(dt(2028, 1, 31, 0, 0), dt(2028, 3, 1, 0, 0)), [0, 1, 1, 0, 0]);
        // 2/29 滿一年是隔年 2/28。
        assert_eq!(diff(dt(2024, 2, 29, 0, 0), dt(2025, 2, 28, 0, 0)), [1, 0, 0, 0, 0]);
    }

    #[test]
    fn partial_month_is_not_counted() {
        // 同一天但時刻還沒到，不滿一個月。
        assert_eq!(diff(dt(2026, 1, 18, 8, 30), dt(2026, 2, 18, 8, 0)), [0, 0, 30, 23, 30]);
        assert_eq!(diff(dt(2026, 1, 18, 8, 30), dt(2026, 2, 18, 8, 30)), [0, 1, 0, 0, 0]);
    }

    #[test]
    fn built_in_defaults() {
        // 內建起始 2008/11/18 08:30 到 2026/12/16 10:05。
        assert_eq!(diff(dt(2008, 11, 18, 8, 30), dt(2026, 12, 16, 10, 5)), [18, 0, 28, 1, 35]);
        // 2026/12/16 10:05 到內建截止 2031/04/24 17:30。
        assert_eq!(diff(dt(2026, 12, 16, 10, 5), dt(2031, 4, 24, 17, 30)), [4, 4, 8, 7, 25]);
    }

    #[test]
    fn seconds_are_ignored() {
        let a = dt(2026, 1, 1, 8, 30);
        let b = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(8, 31, 59).unwrap();
        assert_eq!(diff(a, b), [0, 0, 0, 0, 1]);
    }

    #[test]
    fn status_edges() {
        let t = dt(2030, 1, 1, 0, 0);
        assert_eq!(elapsed(t, dt(2029, 12, 31, 23, 59)), Status::NotStarted);
        assert_eq!(elapsed(t, t), Status::Running([0; 5]));
        assert_eq!(countdown(dt(2029, 12, 31, 23, 59), t), Status::Running([0, 0, 0, 0, 1]));
    }

    #[test]
    fn countdown_keeps_counting_after_end() {
        let end = dt(2030, 1, 1, 0, 0);
        // 剛好到截止時間：超過 0 分。
        assert_eq!(countdown(end, end), Status::Overdue([0; 5]));
        assert_eq!(countdown(dt(2030, 1, 1, 0, 1), end), Status::Overdue([0, 0, 0, 0, 1]));
        // 超過 1 年 2 個月 1 天 3 小時 4 分。
        assert_eq!(countdown(dt(2031, 3, 2, 3, 4), end), Status::Overdue([1, 2, 1, 3, 4]));
    }

    #[test]
    fn leading_zero_units_are_hidden() {
        let parts = |v: [i64; 5]| visible_parts(&v).collect::<Vec<_>>();
        assert_eq!(parts([0, 0, 5, 0, 3]), vec![(5, "日"), (0, "時"), (3, "分")]);
        assert_eq!(parts([0; 5]), vec![(0, "分")]);
        assert_eq!(parts([18, 0, 28, 1, 35]).len(), 5);
        assert_eq!(parts([0, 2, 0, 0, 0]), vec![(2, "月"), (0, "日"), (0, "時"), (0, "分")]);
    }
}
