//! Expiry dates are calendar days in the user's time zone. A secret works until that day ends.

use std::mem;

use anyhow::{Result, anyhow, ensure};
use time::{Date, Duration, Month, OffsetDateTime, macros::format_description};

const DAYS_MAX: i64 = 3660;

pub fn parse(text: &str) -> Result<Date> {
    Date::parse(text, format_description!("[year]-[month]-[day]"))
        .map_err(|_| anyhow!("The expiry date must look like 2027-03-31"))
}

pub fn today() -> Result<Date> {
    let now: libc::time_t = OffsetDateTime::now_utc().unix_timestamp();
    let mut local: libc::tm = unsafe { mem::zeroed() };
    // SAFETY: both pointers are valid for the call, and localtime_r keeps none of them.
    ensure!(
        !unsafe { libc::localtime_r(&now, &mut local) }.is_null(),
        "Could not read the local time"
    );
    Ok(Date::from_calendar_date(
        local.tm_year + 1900,
        Month::try_from(local.tm_mon as u8 + 1)?,
        local.tm_mday as u8,
    )?)
}

/// Days from today until `text`.
pub fn days_until(text: &str) -> Result<i64> {
    let days = (parse(text)? - today()?).whole_days();
    ensure!(days >= 0, "The expiry date is in the past");
    ensure!(
        days <= DAYS_MAX,
        "The expiry date is more than ten years away"
    );
    Ok(days)
}

/// The last second of that day.
pub fn expiry(text: Option<&str>) -> Result<Option<OffsetDateTime>> {
    let Some(text) = text else { return Ok(None) };
    days_until(text)?;
    let next = parse(text)? + Duration::days(1);
    let mut local: libc::tm = unsafe { mem::zeroed() };
    local.tm_year = next.year() - 1900;
    local.tm_mon = u8::from(next.month()) as i32 - 1;
    local.tm_mday = next.day().into();
    local.tm_isdst = -1;
    // SAFETY: `local` is a valid, initialized tm.
    let midnight = unsafe { libc::mktime(&mut local) };
    ensure!(midnight != -1, "Could not read the local time");
    Ok(Some(OffsetDateTime::from_unix_timestamp(midnight - 1)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_lasts_until_the_local_day_ends() {
        let today = today().unwrap();
        let end = expiry(Some(&today.to_string())).unwrap().unwrap();
        let left = end - OffsetDateTime::now_utc();
        assert!(
            left > -Duration::SECOND && left <= Duration::hours(25),
            "{left}"
        );
        assert_eq!((end.second(), end.minute() % 15), (59, 14));
        assert_eq!(
            days_until(&(today + Duration::days(40)).to_string()).unwrap(),
            40
        );
        assert!(expiry(None).unwrap().is_none());
    }

    #[test]
    fn refuses_dates_that_make_no_sense() {
        let past = (today().unwrap() - Duration::days(1)).to_string();
        for text in [
            &past,
            "2999-01-01",
            "2027-02-30",
            "31.03.2027",
            "2027-3-1",
            "",
        ] {
            assert!(expiry(Some(text)).is_err(), "{text}");
        }
    }
}
