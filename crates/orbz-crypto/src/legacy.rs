//! The original `encrypt()` from orbz.exe (function at 0x432610), bug for bug.
//!
//! ```text
//! rb = Con::getReturnBuffer(strlen(argv[1]) + 1); strcpy(rb, argv[1]);
//! for (i = 0; i < len; i++) {
//!     char c = ~rb[i];                       // not al
//!     if ((int)c != 0xFF && c != '\n')       // movsx edx,al ; cmp edx,0xff ; cmp al,0x0a
//!         rb[i] = c;
//! }
//! ```
//!
//! Notes that matter for compatibility:
//! * `(int)c != 0xFF` is always true for a signed `char` (the compiler kept the
//!   dead comparison), so it never skips anything.
//! * A byte whose complement is `\n` (input `0xF5`) is left unchanged.
//! * Input `0x0A` becomes `0xF5`; applying the function again leaves `0xF5`
//!   untouched, so the transform is *not* a perfect involution for newlines.
//! * Input `0xFF` becomes `0x00`, which terminates the C string early.
//!
//! This is obfuscation only. Do not use it for anything that needs secrecy.

/// Apply the legacy transform to raw bytes (stops at the first NUL like the C string would).
pub fn transform(input: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = input.iter().copied().take_while(|b| *b != 0).collect();
    let mut i = 0;
    while i < out.len() {
        let c = !out[i];
        if c != b'\n' {
            out[i] = c;
        }
        i += 1;
    }
    // a produced NUL terminates the C string
    if let Some(p) = out.iter().position(|b| *b == 0) {
        out.truncate(p);
    }
    out
}

/// String convenience: invalid UTF-8 produced by the transform is mapped through Latin-1,
/// which is how the original treated bytes.
pub fn transform_str(s: &str) -> String {
    let bytes: Vec<u8> = s.chars().map(|c| c as u32).take_while(|c| *c < 256).map(|c| c as u8).collect();
    transform(&bytes).into_iter().map(|b| b as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flips_bits() {
        assert_eq!(transform(b"A"), vec![!b'A']);
        assert_eq!(transform(&[!b'a', !b'b']), b"ab".to_vec());
    }
    #[test]
    fn newline_quirks() {
        assert_eq!(transform(&[0x0A]), vec![0xF5]);
        assert_eq!(transform(&[0xF5]), vec![0xF5]); // complement is '\n': unchanged
        assert_eq!(transform(&transform(&[0x0A])), vec![0xF5]); // not an involution
    }
    #[test]
    fn ff_terminates() {
        assert_eq!(transform(&[b'a', 0xFF, b'b']), vec![!b'a']);
    }
    #[test]
    fn roundtrip_ascii() {
        let s = "create^name^password^me@example.com";
        assert_eq!(transform_str(&transform_str(s)), s);
    }
}
