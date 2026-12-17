//! PDF 1.4 document export with FlateDecode RGB + optional alpha SMask (`L2`, zero GUI).

use std::io::Write;
use std::path::Path;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use photon_painter_engine_core::{EngineError, Result};

use crate::compose::flatten_document;
use crate::doc::PainterDocument;
use crate::io::{ExportDocumentReport, write_bytes_atomic};

/// Exports `doc` as a standards-compliant PDF 1.4 document sized to `doc.dpi`.
pub fn write_pdf_file(doc: &PainterDocument, path: &Path) -> Result<ExportDocumentReport> {
    let w = doc.size.width.max(1);
    let h = doc.size.height.max(1);
    let dpi = f64::from(doc.dpi.max(1));
    let w_pt = f64::from(w) * 72.0 / dpi;
    let h_pt = f64::from(h) * 72.0 / dpi;

    let rgba = flatten_document(doc);
    let px_count = (w as usize).saturating_mul(h as usize);
    let mut rgb = Vec::with_capacity(px_count * 3);
    let mut alpha = Vec::with_capacity(px_count);
    let mut has_transparency = false;

    for px in rgba.as_chunks::<4>().0 {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
        alpha.push(px[3]);
        if px[3] < 255 {
            has_transparency = true;
        }
    }

    let rgb_zlib = compress_zlib(&rgb)?;
    let alpha_zlib = if has_transparency { Some(compress_zlib(&alpha)?) } else { None };

    let mut pdf = Vec::with_capacity(rgb_zlib.len() + 2048);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets = vec![0usize]; // object 0 (free)

    // 1: Catalog
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    // 2: Pages
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");

    // 3: Page
    offsets.push(pdf.len());
    let page_obj = format!(
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_pt:.3} {h_pt:.3}] /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n"
    );
    pdf.extend_from_slice(page_obj.as_bytes());

    // 4: Contents stream
    let stream_cmd = format!("q {w_pt:.3} 0 0 {h_pt:.3} 0 0 cm /Im0 Do Q\n");
    offsets.push(pdf.len());
    let contents_hdr = format!("4 0 obj\n<< /Length {} >>\nstream\n", stream_cmd.len());
    pdf.extend_from_slice(contents_hdr.as_bytes());
    pdf.extend_from_slice(stream_cmd.as_bytes());
    pdf.extend_from_slice(b"\nendstream\nendobj\n");

    // 5: Image XObject
    offsets.push(pdf.len());
    let smask_entry = if alpha_zlib.is_some() { " /SMask 6 0 R" } else { "" };
    let img_hdr = format!(
        "5 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode{smask_entry} /Length {} >>\nstream\n",
        rgb_zlib.len()
    );
    pdf.extend_from_slice(img_hdr.as_bytes());
    pdf.extend_from_slice(&rgb_zlib);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");

    // 6: Optional Alpha SMask
    if let Some(a_bytes) = alpha_zlib {
        offsets.push(pdf.len());
        let mask_hdr = format!(
            "6 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            a_bytes.len()
        );
        pdf.extend_from_slice(mask_hdr.as_bytes());
        pdf.extend_from_slice(&a_bytes);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    }

    // Info metadata object
    let info_id = offsets.len();
    offsets.push(pdf.len());
    let title_esc = pdf_escape_literal(&doc.title);
    let info_obj = format!("{info_id} 0 obj\n<< /Title ({title_esc}) /Producer (PhotonCZ Painter) >>\nendobj\n");
    pdf.extend_from_slice(info_obj.as_bytes());

    let xref_offset = pdf.len();
    let count = offsets.len();
    pdf.extend_from_slice(format!("xref\n0 {count}\n").as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for &off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {count} /Root 1 0 R /Info {info_id} 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
            .as_bytes(),
    );

    write_bytes_atomic(path, &pdf)?;
    Ok(ExportDocumentReport {
        path: path.to_string_lossy().into_owned(),
        format: "pdf".to_string(),
        width: w,
        height: h,
        bytes_written: pdf.len(),
        warnings: Vec::new(),
    })
}

fn pdf_escape_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

fn compress_zlib(raw: &[u8]) -> Result<Vec<u8>> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw).map_err(|e| EngineError::Failed(format!("PDF zlib compression error: {e}")))?;
    enc.finish().map_err(|e| EngineError::Failed(format!("PDF zlib finish error: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::PixelSize;
    use photon_painter_engine_ui::Rgba8;

    #[test]
    fn pdf_export_writes_valid_structure_and_smask_when_transparent() -> Result<()> {
        let doc = PainterDocument::new(
            1,
            "Transparent Poster",
            PixelSize { width: 16, height: 12 },
            144,
            Rgba8::rgba(20, 140, 220, 128),
        );
        let dir = std::env::temp_dir().join(format!("photon_painter_pdf_test_{}", std::process::id()));
        let pdf_path = dir.join("poster.pdf");
        let rep = write_pdf_file(&doc, &pdf_path)?;
        assert!(rep.bytes_written > 100);
        let raw = std::fs::read(&pdf_path).map_err(|e| EngineError::Failed(e.to_string()))?;
        let text = String::from_utf8_lossy(&raw);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("/SMask 6 0 R"));
        assert!(text.contains("/MediaBox [0 0 8.000 6.000]"));
        assert!(text.contains("%%EOF"));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
