//! Safe, bounded parser for Adobe Photoshop `.abr` brush files (v1/v2 and v6+ `8BIMsamp`).
//!
//! Grayscale brush samples (`255` = full ink, `0` = empty) are converted to
//! `photon-painter`'s stamp convention (`black` = full ink, `white` = empty, opaque alpha).

const MAX_SIDE_PX: u32 = 4096;

fn read_be_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let s = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn read_be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let s = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_be_i32(bytes: &[u8], offset: usize) -> Option<i32> {
    let s = bytes.get(offset..offset.checked_add(4)?)?;
    Some(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn decode_packbits_row(src: &[u8], expected_len: usize, dst: &mut Vec<u8>) -> Option<()> {
    let start = dst.len();
    let mut i = 0usize;
    while i < src.len() && dst.len() - start < expected_len {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let count = (n as usize + 1).min(expected_len - (dst.len() - start));
            dst.extend_from_slice(src.get(i..i.checked_add(count)?)?);
            i = i.checked_add(n as usize + 1)?;
        } else if n != -128 {
            let repeat = (1 - i32::from(n)) as usize;
            let val = *src.get(i)?;
            i += 1;
            let count = repeat.min(expected_len - (dst.len() - start));
            dst.resize(dst.len() + count, val);
        }
    }
    while dst.len() - start < expected_len {
        dst.push(0);
    }
    Some(())
}

fn decode_sample_bitmap(body: &[u8], offset: usize) -> Option<(u32, u32, Vec<u8>)> {
    let top = read_be_i32(body, offset)?;
    let left = read_be_i32(body, offset.checked_add(4)?)?;
    let bottom = read_be_i32(body, offset.checked_add(8)?)?;
    let right = read_be_i32(body, offset.checked_add(12)?)?;
    let depth = read_be_u16(body, offset.checked_add(16)?)?;
    let compression = *body.get(offset.checked_add(18)?)?;
    let h_i = bottom.checked_sub(top)?;
    let w_i = right.checked_sub(left)?;
    if w_i <= 0 || h_i <= 0 || w_i as u32 > MAX_SIDE_PX || h_i as u32 > MAX_SIDE_PX {
        return None;
    }
    let (w, h) = (w_i as u32, h_i as u32);
    let bpp = match depth {
        8 => 1usize,
        16 => 2usize,
        _ => return None,
    };
    let row_bytes = usize::try_from(w).ok()?.checked_mul(bpp)?;
    let rows = usize::try_from(h).ok()?;
    let total_bytes = row_bytes.checked_mul(rows)?;
    let payload = body.get(offset.checked_add(19)?..)?;
    let raw_bytes: Vec<u8> = match compression {
        0 => payload.get(..total_bytes)?.to_vec(),
        1 => {
            let table_len = rows.checked_mul(2)?;
            let mut pos = table_len;
            let mut out = Vec::with_capacity(total_bytes);
            for r in 0..rows {
                let row_len = usize::from(read_be_u16(payload, r * 2)?);
                let row_src = payload.get(pos..pos.checked_add(row_len)?)?;
                pos = pos.checked_add(row_len)?;
                decode_packbits_row(row_src, row_bytes, &mut out)?;
            }
            out
        }
        _ => return None,
    };
    let pixel_count = usize::try_from(w.checked_mul(h)?).ok()?;
    let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
    if bpp == 1 {
        for &ink in &raw_bytes {
            let v = 255 - ink;
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    } else {
        for pair in raw_bytes.as_chunks::<2>().0 {
            let v = 255 - pair[0];
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    Some((w, h, rgba))
}

fn parse_abr_v1_v2(data: &[u8], version: u16, target_index: usize) -> Option<(u32, u32, Vec<u8>)> {
    let count = usize::from(read_be_u16(data, 2)?);
    let mut pos = 4usize;
    let mut seen_sampled = 0usize;
    for _ in 0..count {
        let brush_type = read_be_u16(data, pos)?;
        let size = usize::try_from(read_be_u32(data, pos.checked_add(2)?)?).ok()?;
        let body_start = pos.checked_add(6)?;
        let body_end = body_start.checked_add(size)?;
        let body = data.get(body_start..body_end)?;
        pos = body_end;
        if brush_type != 2 {
            continue;
        }
        // misc (4) + spacing (2) + optional v2 UTF-16BE string + antialias (1) + short bounds (8)
        let mut off = 6usize;
        if version == 2 {
            let chars = usize::try_from(read_be_u32(body, off)?).ok()?;
            off = off.checked_add(4)?.checked_add(chars.checked_mul(2)?)?;
        }
        off = off.checked_add(9)?;
        let decoded = decode_sample_bitmap(body, off)?;
        if seen_sampled == target_index {
            return Some(decoded);
        }
        seen_sampled += 1;
    }
    None
}

fn parse_abr_v6(data: &[u8], subversion: u16, target_index: usize) -> Option<(u32, u32, Vec<u8>)> {
    let extra_skip = match subversion {
        1 => 10usize,
        2 => 264usize,
        _ => return None,
    };
    let mut pos = 4usize;
    let mut seen = 0usize;
    while pos.checked_add(12).is_some_and(|e| e <= data.len()) {
        let sig = data.get(pos..pos + 4)?;
        let tag = data.get(pos + 4..pos + 8)?;
        if sig != b"8BIM" && sig != b"8B64" {
            return None;
        }
        let chunk_len = usize::try_from(read_be_u32(data, pos + 8)?).ok()?;
        let chunk_start = pos.checked_add(12)?;
        let chunk_end = chunk_start.checked_add(chunk_len)?;
        let chunk = data.get(chunk_start..chunk_end)?;
        let chunk_pad = chunk_len % 2;
        pos = chunk_end.checked_add(chunk_pad)?;
        if tag != b"samp" {
            continue;
        }
        let mut cpos = 0usize;
        while cpos.checked_add(4).is_some_and(|e| e <= chunk.len()) {
            let brush_size = usize::try_from(read_be_u32(chunk, cpos)?).ok()?;
            let bstart = cpos.checked_add(4)?;
            let bend = bstart.checked_add(brush_size)?;
            let body = chunk.get(bstart..bend)?;
            let pad = (4 - (brush_size % 4)) % 4;
            cpos = bend.checked_add(pad).unwrap_or(chunk.len());
            let id_len = usize::from(*body.first()?);
            let off = 1usize.checked_add(id_len)?.checked_add(extra_skip)?;
            if let Some(decoded) = decode_sample_bitmap(body, off) {
                if seen == target_index {
                    return Some(decoded);
                }
                seen += 1;
            }
        }
    }
    None
}

/// Decodes the `index`-th (0-based) sampled brush bitmap from a Photoshop `.abr` file.
pub fn parse_abr_sample(data: &[u8], index: usize) -> Option<(u32, u32, Vec<u8>)> {
    let version = read_be_u16(data, 0)?;
    match version {
        1 | 2 => parse_abr_v1_v2(data, version, index),
        6..=10 => {
            let subversion = read_be_u16(data, 2)?;
            parse_abr_v6(data, subversion, index)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::parse_abr_sample;

    fn push_bitmap(out: &mut Vec<u8>, w: i32, h: i32, compression: u8, payload: &[u8]) {
        out.extend_from_slice(&0i32.to_be_bytes());
        out.extend_from_slice(&0i32.to_be_bytes());
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&w.to_be_bytes());
        out.extend_from_slice(&8u16.to_be_bytes());
        out.push(compression);
        out.extend_from_slice(payload);
    }

    #[test]
    fn parses_abr_v1_raw_and_v2_packbits() {
        // v1 with 1 raw 2x1 sampled brush
        let mut v1 = Vec::new();
        v1.extend_from_slice(&1u16.to_be_bytes());
        v1.extend_from_slice(&1u16.to_be_bytes());
        let mut body = vec![0u8; 6 + 9];
        push_bitmap(&mut body, 2, 1, 0, &[255, 0]);
        v1.extend_from_slice(&2u16.to_be_bytes());
        v1.extend_from_slice(&(body.len() as u32).to_be_bytes());
        v1.extend_from_slice(&body);
        assert_eq!(parse_abr_sample(&v1, 0), Some((2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255])));

        // v2 with 1 computed brush (skipped) + 1 PackBits RLE 3x1 brush
        let mut v2 = Vec::new();
        v2.extend_from_slice(&2u16.to_be_bytes());
        v2.extend_from_slice(&2u16.to_be_bytes());
        v2.extend_from_slice(&1u16.to_be_bytes()); // computed
        v2.extend_from_slice(&4u32.to_be_bytes());
        v2.extend_from_slice(&[0u8; 4]);
        let mut b2 = vec![0u8; 6];
        b2.extend_from_slice(&2u32.to_be_bytes()); // 2 UTF-16BE chars
        b2.extend_from_slice(&[0, b'A', 0, 0]);
        b2.extend_from_slice(&[0u8; 9]); // antialias + short bounds
        // row count = 2 bytes; PackBits: -2 (repeat 3x) of 100
        let rle = [0u8, 2, (-2i8) as u8, 100];
        push_bitmap(&mut b2, 3, 1, 1, &rle);
        v2.extend_from_slice(&2u16.to_be_bytes());
        v2.extend_from_slice(&(b2.len() as u32).to_be_bytes());
        v2.extend_from_slice(&b2);
        assert_eq!(
            parse_abr_sample(&v2, 0),
            Some((3, 1, vec![155, 155, 155, 255, 155, 155, 155, 255, 155, 155, 155, 255]))
        );
    }

    #[test]
    fn parses_abr_v6_sub2_samp_and_rejects_bad() {
        let mut b = Vec::new();
        b.push(36);
        b.extend_from_slice(&[b'x'; 36]);
        b.extend_from_slice(&[0u8; 264]);
        push_bitmap(&mut b, 1, 1, 0, &[200]);
        let mut samp = Vec::new();
        samp.extend_from_slice(&(b.len() as u32).to_be_bytes());
        samp.extend_from_slice(&b);
        let pad = (4 - (b.len() % 4)) % 4;
        samp.resize(samp.len() + pad, 0);

        let mut abr = Vec::new();
        abr.extend_from_slice(&6u16.to_be_bytes());
        abr.extend_from_slice(&2u16.to_be_bytes());
        abr.extend_from_slice(b"8BIMsamp");
        abr.extend_from_slice(&(samp.len() as u32).to_be_bytes());
        abr.extend_from_slice(&samp);
        assert_eq!(parse_abr_sample(&abr, 0), Some((1, 1, vec![55, 55, 55, 255])));
        assert_eq!(parse_abr_sample(&abr, 1), None);
        assert_eq!(parse_abr_sample(b"bad", 0), None);
    }
}
