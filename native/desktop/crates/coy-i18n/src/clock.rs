use crate::{Locale, Strings};

impl Strings {
    /// A time of day as the language writes it (CLDR's short time): on a 12-hour clock in English, Korean and Traditional
    /// Chinese, on a 24-hour one elsewhere. `hour` counts from 0 to 23.
    pub fn time_of_day(&self, hour: u32, minute: u32) -> String {
        let twelve = (hour + 11) % 12 + 1;
        let after_noon = hour >= 12;
        match self.locale() {
            Locale::En => format!("{twelve}:{minute:02} {}", if after_noon { "PM" } else { "AM" }),
            Locale::Ko => format!("{} {twelve}:{minute:02}", if after_noon { "오후" } else { "오전" }),
            Locale::ZhTw => format!("{}{twelve}:{minute:02}", if after_noon { "下午" } else { "上午" }),
            _ => format!("{hour:02}:{minute:02}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_day_is_written_as_the_language_does() {
        let at = |locale, hour, minute| Strings::new(locale).time_of_day(hour, minute);
        assert_eq!([at(Locale::En, 0, 5), at(Locale::En, 12, 0), at(Locale::En, 14, 32)], ["12:05 AM", "12:00 PM", "2:32 PM"]);
        assert_eq!([at(Locale::Ko, 9, 5), at(Locale::Ko, 14, 32)], ["오전 9:05", "오후 2:32"]);
        assert_eq!([at(Locale::ZhTw, 0, 0), at(Locale::ZhTw, 14, 32)], ["上午12:00", "下午2:32"]);
        for locale in Locale::ALL.into_iter().filter(|locale| !matches!(locale, Locale::En | Locale::Ko | Locale::ZhTw)) {
            assert_eq!([at(locale, 0, 5), at(locale, 14, 32)], ["00:05", "14:32"], "{locale:?}");
        }
    }
}
