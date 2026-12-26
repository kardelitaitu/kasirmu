//! WebP dimension-header parsing and the product-image size ceiling.
//!
//! The shared gate every image door applies before a WebP body is
//! stored or cached: the cloud upload doors (`kasirmu-api`) and the
//! tablet download cache (`kasirmu-mobile`) both refuse a body whose
//! declared canvas exceeds [`MAX_IMAGE_DIMENSION`] on either side.
//! The parser lives in `foundation` (pure computation, no IO) so every
//! door can share it, and the doors can never drift apart — a body
//! the cloud would refuse to store must also be refused by a tablet
//! offered it by a legacy store or a misconfigured server, because
//! the tablet decoder is where the allocation cost lands.

/// Maximum declared width/height of a product/avatar image, in pixels.
///
/// The client transcode pipeline resizes every product/avatar image to a
/// 512 px longest edge before upload (`TARGET_DIMENSION` in
/// kasirmu-bridge), so no legitimate image declares more than 512 on
/// either side. A byte cap alone does not bound decode cost: a few
/// dozen bytes of VP8/VP8L/VP8X header can declare a 16383×16383 (or,
/// via VP8X, far larger) canvas that a tablet decoder would try to
/// allocate on display — a decompression bomb no door may store,
/// redistribute, or cache. Aligning the ceiling with the pipeline
/// target means a future target change must move both, deliberately.
pub const MAX_IMAGE_DIMENSION: u32 = 512;

/// Check the WebP RIFF magic bytes (`RIFF....WEBP`).
pub fn is_webp_magic(data: &[u8]) -> bool {
    data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP"
}

/// One RIFF chunk header at `offset`: (FourCC, payload range), with the
/// payload proven to lie inside the RIFF container (`riff_end`). Chunk
/// payloads are padded to even sizes; the NEXT chunk starts after the
/// pad, which the caller accounts for.
fn webp_chunk(
    data: &[u8],
    offset: usize,
    riff_end: usize,
) -> Option<(&[u8], std::ops::Range<usize>)> {
    let header_end = offset.checked_add(8)?;
    if header_end > riff_end {
        return None;
    }
    let tag = &data[offset..offset + 4];
    let size = u32::from_le_bytes(data[offset + 4..header_end].try_into().ok()?) as usize;
    let payload_end = header_end.checked_add(size)?;
    if payload_end > riff_end {
        return None;
    }
    Some((tag, header_end..payload_end))
}

/// Declared dimensions of a VP8 (lossy) payload: a keyframe frame tag,
/// the `9d 01 2a` start code, then width and height as 14-bit fields
/// (2 scale bits above each, ignored). A non-keyframe first frame
/// carries no dimensions and is not a standalone image.
fn vp8_dimensions(payload: &[u8]) -> Option<(u32, u32)> {
    if payload.len() < 10 || payload[0] & 1 != 0 || payload[3..6] != [0x9d, 0x01, 0x2a] {
        return None;
    }
    let width = u32::from(u16::from_le_bytes([payload[6], payload[7]]) & 0x3fff);
    let height = u32::from(u16::from_le_bytes([payload[8], payload[9]]) & 0x3fff);
    (width > 0 && height > 0).then_some((width, height))
}

/// Declared dimensions of a VP8L (lossless) payload: the `0x2f`
/// signature, then width-1 and height-1 as 14-bit fields, an alpha bit,
/// and a 3-bit version that must be zero.
fn vp8l_dimensions(payload: &[u8]) -> Option<(u32, u32)> {
    if payload.len() < 5 || payload[0] != 0x2f {
        return None;
    }
    let packed = u32::from_le_bytes(payload[1..5].try_into().ok()?);
    if packed >> 29 != 0 {
        return None;
    }
    Some(((packed & 0x3fff) + 1, ((packed >> 14) & 0x3fff) + 1))
}

/// The canvas dimensions a WebP body declares, parsed from its header
/// chunks without decoding — or `None` when the header is malformed,
/// truncated, animated, or carries no image chunk.
///
/// - Simple lossy/lossless files declare dimensions in the first
///   `VP8 `/`VP8L` chunk.
/// - Extended (`VP8X`) files declare a canvas, and the image chunk that
///   follows (after any `ALPH`/`ICCP`/`EXIF`/`XMP ` chunks) declares its
///   own frame size. Both are read and must agree: bounding only the
///   canvas would let a small canvas wrap a huge inner frame, which is
///   the allocation a decoder actually makes. Animated files (`ANIM`/
///   `ANMF`, or the VP8X animation flag) are refused outright — the
///   pipeline emits stills, and frame compositing is decode cost no
///   image door agreed to store or cache.
pub fn webp_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if !is_webp_magic(data) || data.len() < 20 {
        return None;
    }
    // The RIFF size covers everything after its own 8-byte header; a
    // container claiming more than the body carries is truncated.
    let riff_size = u32::from_le_bytes(data[4..8].try_into().ok()?) as usize;
    let riff_end = 8usize.checked_add(riff_size)?;
    if riff_end > data.len() || riff_end < 20 {
        return None;
    }
    let (tag, payload) = webp_chunk(data, 12, riff_end)?;
    match tag {
        b"VP8 " => vp8_dimensions(&data[payload]),
        b"VP8L" => vp8l_dimensions(&data[payload]),
        b"VP8X" => {
            let header = &data[payload.clone()];
            // VP8X payload is exactly 10 bytes: flags, 3 reserved, then
            // canvas width-1 and height-1 as 24-bit little-endian.
            if header.len() != 10 {
                return None;
            }
            let flags = header[0];
            // Reserved bits (0xc1) must be zero; the animation bit (0x02)
            // is refused per the doc comment above.
            if flags & 0xc3 != 0 || header[1..4] != [0, 0, 0] {
                return None;
            }
            let canvas = (
                u32::from_le_bytes([header[4], header[5], header[6], 0]) + 1,
                u32::from_le_bytes([header[7], header[8], header[9], 0]) + 1,
            );
            // Walk the remaining chunks for the image chunk. Every step
            // advances by at least the 8-byte header inside the caller's
            // byte-capped body, so the walk is bounded by construction.
            let mut offset = payload.end + (payload.len() % 2);
            loop {
                let (tag, payload) = webp_chunk(data, offset, riff_end)?;
                let frame = match tag {
                    b"VP8 " => vp8_dimensions(&data[payload.clone()]),
                    b"VP8L" => vp8l_dimensions(&data[payload.clone()]),
                    b"ANIM" | b"ANMF" => return None,
                    _ => None,
                };
                if let Some(frame) = frame {
                    return (frame == canvas).then_some(canvas);
                }
                if matches!(tag, b"VP8 " | b"VP8L") {
                    return None; // image chunk present but malformed
                }
                offset = payload.end + (payload.len() % 2);
            }
        }
        _ => None,
    }
}

/// Whether `data` is a WebP whose declared canvas fits the product-image
/// ceiling ([`MAX_IMAGE_DIMENSION`] on each side). Fail-closed: a header
/// that cannot be parsed is refused, never waved through on magic alone.
pub fn is_bounded_webp(data: &[u8]) -> bool {
    matches!(
        webp_dimensions(data),
        Some((width, height))
            if width <= MAX_IMAGE_DIMENSION && height <= MAX_IMAGE_DIMENSION
    )
}

#[cfg(test)]
#[path = "webp_tests.rs"]
mod tests;
