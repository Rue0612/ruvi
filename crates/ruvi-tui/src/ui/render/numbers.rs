//! Line and column numbers written without an allocation.

pub(super) fn format_usize_to_buf(buf: &mut [u8; 24], mut n: usize) -> usize {
    if n == 0 {
        buf[0] = b'0';
        return 1;
    }
    let mut rev = [0u8; 24];
    let mut count = 0usize;
    while n > 0 && count < rev.len() {
        rev[count] = b'0' + u8::try_from(n % 10).unwrap_or(0);
        n /= 10;
        count += 1;
    }
    for i in 0..count {
        buf[i] = rev[count - 1 - i];
    }
    count
}

pub(super) fn format_cursor_pos(buf: &mut [u8; 48], line: usize, col: usize) -> &str {
    let mut tmp = [0u8; 24];
    let mut pos = 0usize;

    buf[pos] = b' ';
    pos += 1;

    let l_len = format_usize_to_buf(&mut tmp, line);
    buf[pos..pos + l_len].copy_from_slice(&tmp[..l_len]);
    pos += l_len;

    buf[pos] = b':';
    pos += 1;

    let c_len = format_usize_to_buf(&mut tmp, col);
    buf[pos..pos + c_len].copy_from_slice(&tmp[..c_len]);
    pos += c_len;

    buf[pos] = b' ';
    pos += 1;

    std::str::from_utf8(&buf[..pos]).unwrap_or(" ")
}
