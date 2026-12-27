/// A size as the systems write it, by thousands: `34 KB`, `5.2 MB`, `340 MB`.
pub fn size(bytes: u64) -> String {
    let (mut amount, mut unit) = (bytes as f64, 0);
    // What would be written as 1000 is one of the next unit.
    while amount >= 999.5 && unit < 4 {
        amount /= 1e3;
        unit += 1;
    }
    let digits = usize::from(unit > 1 && amount < 9.95);
    format!("{amount:.digits$} {}", ["B", "KB", "MB", "GB", "TB"][unit])
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn a_size_has_as_many_digits_as_say_something() {
        let sizes = [0, 999, 1_000, 33_600, 999_499, 999_500, 5_250_000, 9_960_000, 340_200_000, 1_240_000_000, 5_000_000_000_000_000];
        assert_eq!(sizes.map(size), ["0 B", "999 B", "1 KB", "34 KB", "999 KB", "1.0 MB", "5.2 MB", "10 MB", "340 MB", "1.2 GB", "5000 TB"]);
    }
}
