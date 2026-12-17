//! Static EN/VI translations for the full Color Picker dialog (`L2`, zero IO).

pub const COLOR_PICKER_TRANSLATIONS: &[(&str, &str, &str)] = &[
    ("painter.colorPicker.title_fg", "Color Picker (Foreground)", "Bảng chọn màu (Màu chính)"),
    ("painter.colorPicker.title_bg", "Color Picker (Background)", "Bảng chọn màu (Màu nền)"),
    ("painter.colorPicker.title_text", "Color Picker (Text)", "Bảng chọn màu (Văn bản)"),
    ("painter.colorPicker.title_stop", "Color Picker (Gradient Stop)", "Bảng chọn màu (Điểm dừng)"),
    ("painter.colorPicker.hex", "Hex", "Hex"),
    ("painter.colorPicker.model", "Model", "Mô hình màu"),
    ("painter.colorPicker.model.hsb", "HSB", "HSB"),
    ("painter.colorPicker.model.rgb", "RGB", "RGB"),
    ("painter.colorPicker.model.cmyk", "CMYK", "CMYK"),
    ("painter.colorPicker.model.lab", "Lab", "Lab"),
    ("painter.colorPicker.model.oklch", "OKLCH", "OKLCH"),
    ("painter.colorPicker.hsb.h", "H", "H"),
    ("painter.colorPicker.hsb.s", "S", "S"),
    ("painter.colorPicker.hsb.b", "B", "B"),
    ("painter.colorPicker.rgb.r", "R", "R"),
    ("painter.colorPicker.rgb.g", "G", "G"),
    ("painter.colorPicker.rgb.b", "B", "B"),
    ("painter.colorPicker.cmyk.c", "C", "C"),
    ("painter.colorPicker.cmyk.m", "M", "M"),
    ("painter.colorPicker.cmyk.y", "Y", "Y"),
    ("painter.colorPicker.cmyk.k", "K", "K"),
    ("painter.colorPicker.lab.l", "L", "L"),
    ("painter.colorPicker.lab.a", "a", "a"),
    ("painter.colorPicker.lab.b", "b", "b"),
    ("painter.colorPicker.oklch.l", "L", "L"),
    ("painter.colorPicker.oklch.c", "C", "C"),
    ("painter.colorPicker.oklch.h", "H", "H"),
    ("painter.colorPicker.alpha", "Alpha", "Độ đục"),
    ("painter.colorPicker.only_web", "Only Web Colors", "Chỉ dùng màu web"),
    ("painter.colorPicker.old", "Old", "Màu cũ"),
    ("painter.colorPicker.new", "New", "Màu mới"),
    ("painter.colorPicker.eyedropper", "Eyedropper", "Ống hút màu"),
    ("painter.colorPicker.add_swatch", "Add to Swatches", "Thêm vào bảng mẫu"),
    ("painter.colorPicker.recent", "Recently Used", "Dùng gần đây"),
    ("painter.colorPicker.out_of_gamut", "Out of Gamut", "Ngoài dải màu"),
    ("painter.colorPicker.not_web_safe", "Not Web Safe", "Không phải màu web"),
    ("painter.colorPicker.swatch_name", "Color Swatch Name", "Tên mẫu màu"),
    ("painter.colorPicker.swatch_default", "Swatch {n}", "Mẫu {n}"),
    ("painter.colorPicker.reset", "Reset", "Đặt lại"),
    ("painter.colorPicker.ok", "OK", "Đồng ý"),
    ("painter.colorPicker.cancel", "Cancel", "Hủy"),
    ("painter.colorPicker.open_fg", "Foreground Color…", "Màu chính…"),
    ("painter.colorPicker.open_bg", "Background Color…", "Màu nền…"),
    ("painter.colorPicker.open_text", "Text Color…", "Màu văn bản…"),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use photon_painter_engine_ui::{I18nCatalog, Locale};

    use super::COLOR_PICKER_TRANSLATIONS;

    #[test]
    fn color_picker_translations_are_unique_and_complete() {
        let mut cat = I18nCatalog::default();
        cat.insert_batch(COLOR_PICKER_TRANSLATIONS);
        let mut keys = HashSet::new();
        for &(key, _, _) in COLOR_PICKER_TRANSLATIONS {
            assert!(keys.insert(key), "duplicate color picker key {key}");
            let en = cat.get(Locale::En, key).unwrap_or("");
            let vi = cat.get(Locale::Vi, key).unwrap_or("");
            assert!(!en.trim().is_empty(), "missing En translation for {key}");
            assert!(!vi.trim().is_empty(), "missing Vi translation for {key}");
        }
    }
}
