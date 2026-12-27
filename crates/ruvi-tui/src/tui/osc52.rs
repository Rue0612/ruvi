//! OSC 52 terminal clipboard sequence encoding and writing.
//!
//! Used as a clipboard fallback on headless/SSH hosts where no desktop
//! clipboard (X11/Wayland/AppKit) is available.

use std::io::Write;

const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes `input` using standard RFC 4648 base64 with `=` padding.
#[must_use]
pub fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(char::from(BASE64_TABLE[((triple >> 18) & 0x3f) as usize]));
        out.push(char::from(BASE64_TABLE[((triple >> 12) & 0x3f) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(BASE64_TABLE[((triple >> 6) & 0x3f) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(BASE64_TABLE[(triple & 0x3f) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}

/// Formats an OSC 52 clipboard write sequence targeting the system clipboard
/// (`c`) with BEL (`\x07`) termination.
#[must_use]
pub fn encode_osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", encode_base64(text.as_bytes()))
}

/// Writes and flushes an OSC 52 clipboard sequence for `text` to `writer`.
pub fn write_osc52(writer: &mut impl Write, text: &str) -> std::io::Result<()> {
    let seq = encode_osc52(text);
    writer.write_all(seq.as_bytes())?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_test_vectors() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, want) in cases {
            assert_eq!(encode_base64(input.as_bytes()), want, "{input:?}");
        }
    }

    #[test]
    fn osc52_encodes_https_url_with_query_and_terminator() {
        let url = "https://claude.ai/oauth?code=true&state=123";
        let seq = encode_osc52(url);
        assert_eq!(
            seq,
            "\x1b]52;c;aHR0cHM6Ly9jbGF1ZGUuYWkvb2F1dGg/Y29kZT10cnVlJnN0YXRlPTEyMw==\x07"
        );
    }

    #[test]
    fn write_osc52_writes_exact_sequence_to_writer() {
        let mut buf = Vec::new();
        write_osc52(&mut buf, "https://example.com").unwrap();
        assert_eq!(buf, encode_osc52("https://example.com").as_bytes());
    }
}
