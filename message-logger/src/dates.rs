//! Day arithmetic for how long history is kept and how its dates read.

/// Milliseconds in a day.
pub const DAY: u64 = 86_400_000;

/// How long after "Days to keep" or "Archive instead of deleting" changes
/// before anything is aged out. Sunbird reports a number on every keystroke, so
/// a value just set may be half typed.
pub const SETTLE: u64 = 300_000;

/// Whether those settings, last changed at `changed`, have stood long enough to
/// act on.
pub fn settled(now: u64, changed: Option<u64>) -> bool {
   changed.is_none_or(|at| now.saturating_sub(at) >= SETTLE)
}

/// The "days to keep" setting as whole days, falling back to the default of 30
/// when it is not a number.
pub fn whole_days(setting: f64) -> u64 {
   if setting.is_finite() {
      setting.max(0.0).floor() as u64
   } else {
      30
   }
}

/// The time (ms since the epoch) before which history is older than `days`,
/// or 0 when `days` is 0 and everything is kept.
pub fn cutoff(now: u64, days: u64) -> u64 {
   if days > 0 {
      now.saturating_sub(days.saturating_mul(DAY))
   } else {
      0
   }
}

/// The cutoff to archive before, once the `oldest` row has passed twice the
/// days kept. Waiting that long makes each archive cover a span of `days`
/// rather than the few rows that expired since the last one.
pub fn rotation(now: u64, days: u64, oldest: Option<u64>) -> Option<u64> {
   let due = cutoff(now, days.saturating_mul(2));
   oldest.filter(|&at| at < due).map(|_| cutoff(now, days))
}

/// Year, month (1 to 12) and day of `days` since 1970-01-01, after Howard
/// Hinnant's `civil_from_days`.
pub fn civil(days: i64) -> (i64, i64, i64) {
   let z = days + 719_468;
   let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   (yoe + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn settings_become_whole_days() {
      assert_eq!(
         [whole_days(30.9), whole_days(-1.0), whole_days(f64::NAN)],
         [30, 0, 30]
      );
   }

   #[test]
   fn settings_settle_after_five_minutes() {
      assert!(settled(0, None));
      assert!(!settled(DAY, Some(DAY)));
      assert!(!settled(DAY + SETTLE - 1, Some(DAY)));
      assert!(settled(DAY + SETTLE, Some(DAY)));
      // A clock set back does not count as time passed.
      assert!(!settled(0, Some(DAY)));
   }

   #[test]
   fn cutoffs() {
      assert_eq!(cutoff(100 * DAY, 30), 70 * DAY);
      assert_eq!(cutoff(100 * DAY, 0), 0);
      assert_eq!(cutoff(DAY, 30), 0);
   }

   #[test]
   fn rotation_waits_for_twice_the_days_kept() {
      // Due once the oldest row passes twice the days kept, then takes all past
      // one.
      assert_eq!(rotation(100 * DAY, 30, Some(40 * DAY)), None);
      assert_eq!(rotation(100 * DAY, 30, Some(40 * DAY - 1)), Some(70 * DAY));
      assert_eq!(rotation(100 * DAY, 0, Some(1)), None);
      assert_eq!(rotation(100 * DAY, 30, None), None);
      assert_eq!(rotation(10 * DAY, 30, Some(1)), None);
   }

   #[test]
   fn civil_dates() {
      assert_eq!(civil(-1), (1969, 12, 31));
      assert_eq!(civil(0), (1970, 1, 1));
      assert_eq!(civil(19_782), (2024, 2, 29));
      assert_eq!(civil(20_818), (2026, 12, 31));
   }
}
