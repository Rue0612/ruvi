//! `<C-a>` and `<C-x>`: finds the number under or after the cursor and adds
//! to it, as Neovim does with `nrformats=bin,hex`.

const HEX: u32 = 16;
const BINARY: u32 = 2;

/// `text[start..end]` is a number to be replaced by `new`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NumberEdit {
    pub start: usize,
    pub end: usize,
    pub new: String,
}

/// Adds `amount` to the first number in `text` that ends after the byte
/// `from`. `None` without one.
pub(crate) fn add_to_number(text: &str, from: usize, amount: i64) -> Option<NumberEdit> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let (end, new) = if let Some((end, radix)) = prefixed_number(bytes, at) {
            (end, add_prefixed(&text[at..end], radix, amount))
        } else if let Some(end) = decimal_number(bytes, at) {
            (end, add_decimal(&text[at..end], amount))
        } else {
            at += 1;
            continue;
        };
        if end > from {
            return Some(NumberEdit {
                start: at,
                end,
                new: new?,
            });
        }
        at = end;
    }
    None
}

/// End of the digits that `is_digit` accepts from `at` on, if there is one.
fn digits(bytes: &[u8], at: usize, is_digit: impl Fn(&u8) -> bool) -> Option<usize> {
    let count = bytes.get(at..)?.iter().take_while(|b| is_digit(b)).count();
    (count > 0).then_some(at + count)
}

/// `0x1f` or `0b101` at `at`: where it ends, and its radix.
fn prefixed_number(bytes: &[u8], at: usize) -> Option<(usize, u32)> {
    if bytes[at] != b'0' {
        return None;
    }
    match bytes.get(at + 1)? {
        b'x' | b'X' => Some((digits(bytes, at + 2, u8::is_ascii_hexdigit)?, HEX)),
        b'b' | b'B' => Some((digits(bytes, at + 2, |b| matches!(b, b'0' | b'1'))?, BINARY)),
        _ => None,
    }
}

fn decimal_number(bytes: &[u8], at: usize) -> Option<usize> {
    let signed = bytes[at] == b'-';
    let first = at + usize::from(signed);
    if signed && first < bytes.len() && prefixed_number(bytes, first).is_some() {
        return None;
    }
    digits(bytes, first, u8::is_ascii_digit)
}

fn add_prefixed(number: &str, radix: u32, amount: i64) -> Option<String> {
    let (prefix, digits) = number.split_at(2);
    let value = u64::from_str_radix(digits, radix).ok()?;
    let value = value.wrapping_add_signed(amount);
    let width = digits.len();
    let upper = digits
        .chars()
        .rev()
        .find(char::is_ascii_alphabetic)
        .is_some_and(|ch| ch.is_ascii_uppercase());
    let digits = match (radix, upper) {
        (BINARY, _) => format!("{value:0width$b}"),
        (_, true) => format!("{value:0width$X}"),
        (_, false) => format!("{value:0width$x}"),
    };
    Some(format!("{prefix}{digits}"))
}

fn add_decimal(number: &str, amount: i64) -> Option<String> {
    let value: i128 = number.parse().ok()?;
    let value = value.checked_add(i128::from(amount))?;
    let old_digits = number.trim_start_matches('-');
    let width = if old_digits.starts_with('0') {
        old_digits.len()
    } else {
        0
    };
    let sign = if value < 0 { "-" } else { "" };
    Some(format!("{sign}{:0width$}", value.unsigned_abs()))
}
