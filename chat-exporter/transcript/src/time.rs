//! Dates and times, written the way Discord writes them.

use crate::lang::Lang;

/// A moment in the reader's time zone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Local {
   pub year:    i64,
   pub month:   u32,
   pub day:     u32,
   pub hour:    u32,
   pub minute:  u32,
   pub second:  u32,
   /// Sunday is 0.
   pub weekday: u32,
}

/// Tells the time zone and how times are written.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
   /// Minutes east of UTC at a moment given in milliseconds since 1970.
   pub offset:  fn(i64) -> i32,
   pub lang:    Lang,
   pub hours24: bool,
   /// Writes English dates the British way, the day first.
   pub british: bool,
}

const fn div_floor(a: i64, b: i64) -> i64 {
   a.div_euclid(b)
}

/// Days since 1970 for a date (Howard Hinnant's `days_from_civil`).
#[must_use]
pub fn days(year: i64, month: u32, day: u32) -> i64 {
   let y = if month <= 2 { year - 1 } else { year };
   let era = div_floor(y, 400);
   let yoe = y - era * 400;
   let m = i64::from(month);
   let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
   era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The date `days` after 1970-01-01.
#[must_use]
pub fn civil(days: i64) -> (i64, u32, u32) {
   let z = days + 719_468;
   let era = div_floor(z, 146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   (
      year,
      u32::try_from(month).unwrap_or(1),
      u32::try_from(day).unwrap_or(1),
   )
}

/// Reads an ISO 8601 time (`2026-12-12T15:04:05.678000+00:00`) as milliseconds
/// since 1970.
#[must_use]
pub fn parse_iso(text: &str) -> Option<i64> {
   let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
   let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
   let midnight = days(year, u32::try_from(month).ok()?, u32::try_from(day).ok()?) * 86_400_000;
   if text.len() < 19 {
      return Some(midnight);
   }
   let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
   let mut rest = &text[19..];
   let mut ms = 0;
   if let Some(fraction) = rest.strip_prefix('.') {
      let len = fraction.bytes().take_while(u8::is_ascii_digit).count();
      ms = format!("{:0<3}", &fraction[..len]).get(..3)?.parse().ok()?;
      rest = &fraction[len..];
   }
   let zone = match rest.as_bytes().first() {
      Some(sign @ (b'+' | b'-')) => {
         let hours = rest.get(1..3)?.parse::<i64>().ok()?;
         let minutes = rest.get(rest.len() - 2..)?.parse::<i64>().ok()?;
         (hours * 60 + minutes) * if *sign == b'-' { -1 } else { 1 }
      },
      _ => 0,
   };
   Some(midnight + ((hour * 60 + minute - zone) * 60 + second) * 1000 + ms)
}

/// Writes milliseconds since 1970 as ISO 8601 in UTC.
#[must_use]
pub fn iso(ms: i64) -> String {
   let t = Local::utc(ms);
   format!(
      "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
      t.year,
      t.month,
      t.day,
      t.hour,
      t.minute,
      t.second,
      ms.rem_euclid(1000)
   )
}

impl Local {
   #[must_use]
   pub fn utc(ms: i64) -> Self {
      let secs = div_floor(ms, 1000);
      let day_number = div_floor(secs, 86_400);
      let (year, month, day) = civil(day_number);
      let rest = u32::try_from(secs.rem_euclid(86_400)).unwrap_or(0);
      Self {
         year,
         month,
         day,
         hour: rest / 3600,
         minute: rest / 60 % 60,
         second: rest % 60,
         weekday: u32::try_from((day_number + 4).rem_euclid(7)).unwrap_or(0),
      }
   }
}

impl Clock {
   #[must_use]
   pub fn local(&self, ms: i64) -> Local {
      Local::utc(ms + i64::from((self.offset)(ms)) * 60_000)
   }

   fn hm(&self, t: &Local, seconds: bool) -> String {
      let secs = if seconds {
         format!(":{:02}", t.second)
      } else {
         String::new()
      };
      if self.hours24 {
         return format!("{:02}:{:02}{secs}", t.hour, t.minute);
      }
      let half = if t.hour < 12 { "AM" } else { "PM" };
      format!("{}:{:02}{secs} {half}", (t.hour + 11) % 12 + 1, t.minute)
   }

   /// `4:26 PM` / `16:26`
   #[must_use]
   pub fn time(&self, ms: i64) -> String {
      self.hm(&self.local(ms), false)
   }

   /// `12/12/2026` / `12.12.2026`
   #[must_use]
   pub fn date(&self, ms: i64) -> String {
      let t = self.local(ms);
      match self.lang {
         Lang::En if self.british => format!("{:02}/{:02}/{}", t.day, t.month, t.year),
         Lang::En => format!("{:02}/{:02}/{}", t.month, t.day, t.year),
         Lang::De => format!("{:02}.{:02}.{}", t.day, t.month, t.year),
      }
   }

   /// The time beside a message's author: `12/12/2026 4:26 PM`.
   #[must_use]
   pub fn stamp(&self, ms: i64) -> String {
      let comma = if self.british { "," } else { "" };
      format!("{}{comma} {}", self.date(ms), self.time(ms))
   }

   /// `December 12, 2026` / `12. Dezember 2026`
   #[must_use]
   pub fn long_date(&self, ms: i64) -> String {
      let t = self.local(ms);
      let month = self.lang.month(t.month);
      match self.lang {
         Lang::En if self.british => format!("{} {month} {}", t.day, t.year),
         Lang::En => format!("{month} {}, {}", t.day, t.year),
         Lang::De => format!("{}. {month} {}", t.day, t.year),
      }
   }

   /// The tooltip over a time: `Saturday, December 12, 2026 4:26 PM`.
   #[must_use]
   pub fn full(&self, ms: i64) -> String {
      let weekday = self.lang.weekday(self.local(ms).weekday);
      let at = if self.lang == Lang::En { " at" } else { " um" };
      let comma = if self.british { "" } else { "," };
      format!(
         "{weekday}{comma} {}{at} {}",
         self.long_date(ms),
         self.time(ms)
      )
   }

   /// Discord's `<t:…:style>` markup, with a relative time measured from `now`.
   #[must_use]
   pub fn markup(&self, ms: i64, style: char, now: i64) -> String {
      let t = self.local(ms);
      match style {
         't' => self.hm(&t, false),
         'T' => self.hm(&t, true),
         'd' => self.date(ms),
         'D' => self.long_date(ms),
         's' => format!("{}, {}", self.date(ms), self.hm(&t, false)),
         'S' => format!("{}, {}", self.date(ms), self.hm(&t, true)),
         'F' => self.full(ms),
         'R' => self.lang.relative((ms - now) / 1000),
         _ => {
            let at = if self.lang == Lang::En { " at" } else { " um" };
            format!("{}{at} {}", self.long_date(ms), self.hm(&t, false))
         },
      }
   }

   /// A number that differs between two moments exactly when their local days
   /// do.
   #[must_use]
   pub fn day_number(&self, ms: i64) -> i64 {
      div_floor(ms + i64::from((self.offset)(ms)) * 60_000, 86_400_000)
   }
}

/// `1:05` or `1:02:03`, for audio and video.
#[must_use]
pub fn duration(secs: f64) -> String {
   let secs = secs.ceil().max(0.0) as u64;
   let (hours, minutes, secs) = (secs / 3600, secs / 60 % 60, secs % 60);
   if hours > 0 {
      format!("{hours}:{minutes:02}:{secs:02}")
   } else {
      format!("{minutes}:{secs:02}")
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const CLOCK: Clock = Clock {
      offset:  |_| 60,
      lang:    Lang::De,
      hours24: true,
      british: false,
   };

   #[test]
   fn reads_and_writes_times() {
      let ms = parse_iso("2026-12-12T15:04:05.678000+00:00").unwrap();
      assert_eq!(iso(ms), "2026-12-12T15:04:05.678Z");
      assert_eq!(parse_iso("2026-12-12T16:04:05.678+01:00"), Some(ms));
      assert_eq!(parse_iso("2026-12-12T15:04:05.678Z"), Some(ms));
      assert_eq!(parse_iso("bogus"), None);
      assert_eq!(parse_iso("1969-12-31T23:59:59Z"), Some(-1000));
   }

   #[test]
   fn every_day_survives_the_round_trip() {
      for day in (-200_000..200_000).step_by(37) {
         let (y, m, d) = civil(day);
         assert_eq!(days(y, m, d), day);
      }
   }

   #[test]
   fn writes_both_languages() {
      let ms = parse_iso("2026-12-12T23:26:00Z").unwrap();
      assert_eq!(CLOCK.stamp(ms), "13.12.2026 00:26");
      assert_eq!(CLOCK.full(ms), "Sonntag, 13. Dezember 2026 um 00:26");
      let en = Clock {
         offset:  |_| 0,
         lang:    Lang::En,
         hours24: false,
         british: false,
      };
      assert_eq!(en.stamp(ms), "12/12/2026 11:26 PM");
      assert_eq!(en.markup(ms, 'R', ms + 7_200_000), "2 hours ago");
      assert_eq!(en.markup(ms, 'f', 0), "December 12, 2026 at 11:26 PM");
      let gb = Clock {
         hours24: true,
         british: true,
         ..en
      };
      assert_eq!(gb.stamp(ms), "12/12/2026, 23:26");
      assert_eq!(gb.full(ms), "Saturday 12 December 2026 at 23:26");
      assert_eq!(
         en.time(parse_iso("2026-12-12T00:05:00Z").unwrap()),
         "12:05 AM"
      );
   }

   #[test]
   fn writes_durations() {
      assert_eq!(duration(4.2), "0:05");
      assert_eq!(duration(3723.0), "1:02:03");
   }
}
