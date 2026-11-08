/// Decodes a Content-Transfer-Encoding body. Unknown or identity encodings pass through.
pub fn decode_transfer(encoding: Option<&str>, data: &[u8]) -> Vec<u8> {
    match encoding.map(|e| e.trim().to_ascii_lowercase()).as_deref() {
        Some("base64") => decode_base64(data),
        Some("quoted-printable") => decode_qp(data),
        _ => data.to_vec(),
    }
}

/// Skips anything outside the alphabet (whitespace, padding, junk) and ignores leftover bits,
/// so missing padding and sloppy encoders still decode.
fn decode_base64(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 4 * 3 + 2);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in data {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

fn decode_qp(data: &[u8]) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] != b'=' {
            out.push(data[i]);
            i += 1;
            continue;
        }
        match (data.get(i + 1).copied(), data.get(i + 2).copied()) {
            (Some(b'\r'), Some(b'\n')) => i += 3,
            (Some(b'\n'), _) => i += 2,
            (Some(h), Some(l)) if hex(h).is_some() && hex(l).is_some() => {
                out.push(hex(h).unwrap() << 4 | hex(l).unwrap());
                i += 3;
            }
            _ => {
                out.push(b'=');
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_basic_and_whitespace() {
        assert_eq!(decode_transfer(Some("base64"), b"aGVsbG8gd29ybGQ="), b"hello world");
        assert_eq!(decode_transfer(Some("base64"), b"aGVsbG8g\r\nd29y\nbGQ=\r\n"), b"hello world");
        assert_eq!(decode_transfer(Some("base64"), b"  aGVs bG8g\td29ybGQ=  "), b"hello world");
    }

    #[test]
    fn base64_missing_padding_and_garbage() {
        assert_eq!(decode_transfer(Some("base64"), b"aGVsbG8gd29ybGQ"), b"hello world");
        assert_eq!(decode_transfer(Some("base64"), b"aGk"), b"hi");
        assert_eq!(decode_transfer(Some("base64"), b"aG!k@=="), b"hi");
        assert_eq!(decode_transfer(Some("base64"), b""), b"");
        assert_eq!(decode_transfer(Some("base64"), b"!!!!"), b"");
        assert_eq!(decode_transfer(Some("base64"), b"A"), b"");
        assert_eq!(decode_transfer(Some("base64"), &[0xff, 0x00, 0xfe, b'Q', b'Q']), b"A");
        assert_eq!(decode_transfer(Some("base64"), &[0xff; 64]), b"");
    }

    #[test]
    fn base64_nonzero_trailing_bits_tolerated() {
        // aGk is "hi"; aGl has nonzero leftover bits
        assert_eq!(decode_transfer(Some("base64"), b"aGl="), b"hi");
    }

    #[test]
    fn base64_binary_round_trip() {
        let bytes: Vec<u8> = (0..=255u8).collect();
        let enc = {
            use base64::{Engine, engine::general_purpose::STANDARD};
            STANDARD.encode(&bytes)
        };
        let wrapped: String =
            enc.as_bytes().chunks(76).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("\r\n");
        assert_eq!(decode_transfer(Some("base64"), wrapped.as_bytes()), bytes);
    }

    #[test]
    fn qp_hex_either_case() {
        assert_eq!(decode_transfer(Some("quoted-printable"), b"caf=C3=A9 =c3=a9"), "café é".as_bytes());
        assert_eq!(decode_transfer(Some("quoted-printable"), b"a=3Db"), b"a=b");
    }

    #[test]
    fn qp_soft_breaks_crlf_and_lf() {
        assert_eq!(decode_transfer(Some("quoted-printable"), b"foo=\r\nbar"), b"foobar");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"foo=\nbar"), b"foobar");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"line1\r\nline2=\r\n"), b"line1\r\nline2");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"line1\nline2\n"), b"line1\nline2\n");
    }

    #[test]
    fn qp_malformed_left_alone() {
        assert_eq!(decode_transfer(Some("quoted-printable"), b"a=ZZb"), b"a=ZZb");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"a=4"), b"a=4");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"a="), b"a=");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"="), b"=");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"a=\rb"), b"a=\rb");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"a=4Z"), b"a=4Z");
        assert_eq!(decode_transfer(Some("quoted-printable"), b"=="), b"==");
        assert_eq!(decode_transfer(Some("quoted-printable"), &[0xff, b'=', 0x00]), &[0xff, b'=', 0x00]);
    }

    #[test]
    fn case_insensitive_names() {
        assert_eq!(decode_transfer(Some("BASE64"), b"aGk="), b"hi");
        assert_eq!(decode_transfer(Some(" Base64 "), b"aGk="), b"hi");
        assert_eq!(decode_transfer(Some("Quoted-Printable"), b"a=3Db"), b"a=b");
    }

    #[test]
    fn identity_and_unknown_pass_through() {
        let raw = b"a=3D\r\naGk= \xff";
        for e in [None, Some("7bit"), Some("8bit"), Some("binary"), Some("x-uuencode"), Some("")] {
            assert_eq!(decode_transfer(e, raw), raw);
        }
    }
}
