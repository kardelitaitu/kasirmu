//! Tests for the shared WebP dimension-header parser.
//!
//! Moved with the parser from the cloud image routes when the tablet
//! download cache became the second door applying the same bound:
//! these pin the header grammar itself, while each door's own tests
//! pin that the door refuses what the parser rejects.

use super::*;

/// Wrap `chunks` (FourCC, payload) in a RIFF/WEBP container with correct
/// RIFF and chunk sizes and even-alignment padding.
fn webp_container(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&0u32.to_le_bytes()); // patched below
    data.extend_from_slice(b"WEBP");
    for (tag, payload) in chunks {
        data.extend_from_slice(*tag);
        data.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
        data.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            data.push(0);
        }
    }
    let riff_size = u32::try_from(data.len() - 8).unwrap();
    data[4..8].copy_from_slice(&riff_size.to_le_bytes());
    data
}

/// A VP8 (lossy) header declaring `width`x`height`: 3-byte frame tag
/// (keyframe, show_frame), the 9d 01 2a start code, then the two 14-bit
/// dimension fields (scale bits zero).
fn webp_vp8(width: u32, height: u32) -> Vec<u8> {
    let mut payload = vec![0x10, 0x00, 0x00, 0x9d, 0x01, 0x2a];
    payload.extend_from_slice(&((width & 0x3fff) as u16).to_le_bytes());
    payload.extend_from_slice(&((height & 0x3fff) as u16).to_le_bytes());
    webp_container(&[(b"VP8 ", payload)])
}

/// A VP8L (lossless) header declaring `width`x`height` (stored minus one
/// in 14-bit fields after the 0x2f signature).
fn webp_vp8l(width: u32, height: u32) -> Vec<u8> {
    let packed = (width - 1) | ((height - 1) << 14);
    let mut payload = vec![0x2f];
    payload.extend_from_slice(&packed.to_le_bytes());
    webp_container(&[(b"VP8L", payload)])
}

/// A VP8X (extended) header declaring a `width`x`height` canvas (stored
/// minus one in 24-bit fields), followed by `inner` as the image chunk.
fn webp_vp8x(width: u32, height: u32, inner: Vec<u8>) -> Vec<u8> {
    let mut payload = vec![0x00, 0x00, 0x00, 0x00]; // flags + reserved
    payload.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    payload.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    // `inner` is a whole container; lift its chunks (everything past the
    // 12-byte RIFF/WEBP header) in after the VP8X chunk.
    let mut data = webp_container(&[(b"VP8X", payload)]);
    data.extend_from_slice(&inner[12..]);
    let riff_size = u32::try_from(data.len() - 8).unwrap();
    data[4..8].copy_from_slice(&riff_size.to_le_bytes());
    data
}

#[test]
fn is_webp_magic_detects_valid_webp_and_rejects_non_webp() {
    assert!(is_webp_magic(&webp_vp8l(1, 1)));
    assert!(!is_webp_magic(b""));
    assert!(!is_webp_magic(b"not webp"));
    assert!(!is_webp_magic(b"RIFF....XXXX"));
}

#[test]
fn webp_dimensions_parses_each_header_kind() {
    assert_eq!(webp_dimensions(&webp_vp8(512, 256)), Some((512, 256)));
    assert_eq!(webp_dimensions(&webp_vp8l(1, 1)), Some((1, 1)));
    assert_eq!(
        webp_dimensions(&webp_vp8x(512, 256, webp_vp8l(512, 256))),
        Some((512, 256))
    );
    // An ALPH chunk between VP8X and the image chunk is skipped, not
    // mistaken for the frame.
    let mut with_alph = webp_container(&[
        (b"VP8X", {
            let mut v = vec![0x10, 0, 0, 0]; // alpha flag
            v.extend_from_slice(&511u32.to_le_bytes()[..3]);
            v.extend_from_slice(&255u32.to_le_bytes()[..3]);
            v
        }),
        (b"ALPH", vec![0u8; 3]),
    ]);
    with_alph.extend_from_slice(&webp_vp8(512, 256)[12..]);
    let riff_size = u32::try_from(with_alph.len() - 8).unwrap();
    with_alph[4..8].copy_from_slice(&riff_size.to_le_bytes());
    assert_eq!(webp_dimensions(&with_alph), Some((512, 256)));
    assert!(is_bounded_webp(&with_alph));
    assert!(!is_bounded_webp(&webp_vp8l(513, 512)));
}

#[test]
fn is_bounded_webp_enforces_the_512_ceiling_on_each_side() {
    assert_eq!(MAX_IMAGE_DIMENSION, 512);
    // The boundary itself passes for every header kind: 512x512 is
    // exactly what the transcode pipeline emits for a square source.
    assert!(is_bounded_webp(&webp_vp8(512, 512)));
    assert!(is_bounded_webp(&webp_vp8l(512, 512)));
    assert!(is_bounded_webp(&webp_vp8x(512, 512, webp_vp8(512, 512))));
    // One pixel past it, on either side, in any header kind, fails —
    // including a small VP8X canvas wrapping a huge inner frame.
    assert!(!is_bounded_webp(&webp_vp8(513, 1)));
    assert!(!is_bounded_webp(&webp_vp8l(1, 513)));
    assert!(!is_bounded_webp(&webp_vp8l(16384, 16384)));
    assert!(!is_bounded_webp(&webp_vp8x(
        1_000_000,
        1_000_000,
        webp_vp8l(1, 1)
    )));
    assert!(!is_bounded_webp(&webp_vp8x(
        512,
        512,
        webp_vp8(16383, 16383)
    )));
    // Fail-closed: magic alone, with no parseable header, is refused.
    assert!(!is_bounded_webp(b"RIFFxxxxWEBP"));
    assert!(!is_bounded_webp(b""));
}

#[test]
fn webp_dimensions_refuses_malformed_headers() {
    // Truncated RIFF container: size claims more than the body carries.
    let mut truncated = webp_vp8l(1, 1);
    truncated[4..8].copy_from_slice(&10_000u32.to_le_bytes());
    assert_eq!(webp_dimensions(&truncated), None);

    // Chunk payload overrunning the container.
    let mut overrun = webp_vp8l(1, 1);
    overrun[16..20].copy_from_slice(&10_000u32.to_le_bytes());
    assert_eq!(webp_dimensions(&overrun), None);

    // Unknown first chunk.
    assert_eq!(
        webp_dimensions(&webp_container(&[(b"XXXX", vec![0u8; 10])])),
        None
    );

    // VP8: non-keyframe, bad start code, zero dimension.
    let mut payload = vec![0x11, 0, 0, 0x9d, 0x01, 0x2a];
    payload.extend_from_slice(&512u16.to_le_bytes());
    payload.extend_from_slice(&512u16.to_le_bytes());
    assert_eq!(
        webp_dimensions(&webp_container(&[(b"VP8 ", payload.clone())])),
        None,
        "non-keyframe carries no dimensions"
    );
    payload[0] = 0x10;
    payload[3] = 0x00;
    assert_eq!(
        webp_dimensions(&webp_container(&[(b"VP8 ", payload.clone())])),
        None,
        "bad VP8 start code"
    );
    assert_eq!(webp_dimensions(&webp_vp8(0, 512)), None, "zero width");

    // VP8L: bad signature, nonzero version.
    assert_eq!(
        webp_dimensions(&webp_container(&[(b"VP8L", vec![0x2e, 0, 0, 0, 0])])),
        None,
        "bad VP8L signature"
    );
    let mut payload = vec![0x2f];
    payload.extend_from_slice(&(1u32 << 29).to_le_bytes());
    assert_eq!(
        webp_dimensions(&webp_container(&[(b"VP8L", payload)])),
        None,
        "VP8L version must be zero"
    );

    // VP8X: animation flag, reserved bits, wrong payload size, canvas /
    // frame mismatch, and no image chunk at all.
    let vp8x_payload = |flags: u8| {
        let mut v = vec![flags, 0, 0, 0];
        v.extend_from_slice(&511u32.to_le_bytes()[..3]);
        v.extend_from_slice(&511u32.to_le_bytes()[..3]);
        v
    };
    for flags in [0x02u8, 0x01, 0x40, 0x80] {
        let mut body = webp_container(&[(b"VP8X", vp8x_payload(flags))]);
        body.extend_from_slice(&webp_vp8(512, 512)[12..]);
        let riff_size = u32::try_from(body.len() - 8).unwrap();
        body[4..8].copy_from_slice(&riff_size.to_le_bytes());
        assert_eq!(webp_dimensions(&body), None, "VP8X flags {flags:#04x}");
    }
    assert_eq!(
        webp_dimensions(&webp_container(&[(b"VP8X", vec![0u8; 9])])),
        None,
        "VP8X payload must be exactly 10 bytes"
    );
    assert_eq!(
        webp_dimensions(&webp_vp8x(512, 512, webp_vp8(256, 512))),
        None,
        "inner frame must match the canvas"
    );
    assert_eq!(
        webp_dimensions(&webp_container(&[(b"VP8X", vp8x_payload(0))])),
        None,
        "VP8X with no image chunk"
    );
    // VP8X wrapping a malformed image chunk: the canvas alone must not
    // wave the file through — a present-but-unparsable VP8/VP8L frame is
    // refused, not skipped in favour of the declared canvas.
    assert_eq!(
        webp_dimensions(&webp_vp8x(
            512,
            512,
            webp_container(&[(b"VP8 ", vec![0u8; 10])])
        )),
        None,
        "malformed inner VP8 frame"
    );
    assert_eq!(
        webp_dimensions(&webp_vp8x(
            512,
            512,
            webp_container(&[(b"VP8L", vec![0u8; 5])])
        )),
        None,
        "malformed inner VP8L frame"
    );
    // An ANMF chunk after a still-looking canvas is animation, refused.
    let mut animated = webp_container(&[(b"VP8X", vp8x_payload(0)), (b"ANMF", vec![0u8; 16])]);
    animated.extend_from_slice(&webp_vp8(512, 512)[12..]);
    let riff_size = u32::try_from(animated.len() - 8).unwrap();
    animated[4..8].copy_from_slice(&riff_size.to_le_bytes());
    assert_eq!(webp_dimensions(&animated), None, "ANMF is refused");
}

#[test]
fn webp_dimensions_accepts_a_real_encoder_output() {
    // A real libwebp lossless encode of a 512x256 image (cwebp
    // -lossless), embedded so the header parser is pinned against an
    // actual encoder's bytes, not only hand-crafted headers.
    let body: Vec<u8> = (0..48)
        .map(|i| u8::from_str_radix(&"5249464628000000574542505650384c1b0000002fffc13f000750992257a6ff010045faff9f22fa9ffadffffef71f00"[i * 2..i * 2 + 2], 16).unwrap())
        .collect();
    assert_eq!(webp_dimensions(&body), Some((512, 256)));
    assert!(is_bounded_webp(&body));
}
