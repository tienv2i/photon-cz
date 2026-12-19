use crate::dimensions::{
    LORA_768_PRESETS, LORA_1024_PRESETS, MAX_DPI, PAPER_PRESETS, RATIO_PRESETS, STANDARD_SIZE_PRESETS, SizeBinding,
    SizeField, SizeUnit, find_size_preset, fit_ratio_to_grid, format_ratio, parse_ratio_text,
};
use crate::doc::MAX_CANVAS_SIDE;

#[test]
fn unit_and_dpi_conversions_round_trip() {
    let dpi = 300.0;
    // 1 inch = 300 px = 72 pt = 2.54 cm = 25.4 mm
    assert!((SizeUnit::In.to_pixels(1.0, dpi) - 300.0).abs() < 1e-9);
    assert!((SizeUnit::Pt.to_pixels(72.0, dpi) - 300.0).abs() < 1e-9);
    assert!((SizeUnit::Cm.to_pixels(2.54, dpi) - 300.0).abs() < 1e-9);
    assert!((SizeUnit::Mm.to_pixels(25.4, dpi) - 300.0).abs() < 1e-9);

    for unit in SizeUnit::ALL {
        let converted = unit.from_pixels(300.0, dpi);
        let back = unit.to_pixels(converted, dpi);
        assert!((back - 300.0).abs() < 1e-6, "round trip failed for {unit:?}");
    }

    // At 72 DPI, 1 pt == 1 px
    assert!((SizeUnit::Pt.pixels_per_unit(72.0) - 1.0).abs() < 1e-9);
    // Clamped minimum DPI prevents divide-by-zero
    assert!((SizeUnit::In.pixels_per_unit(0.0) - 1.0).abs() < 1e-9);
    assert!((SizeUnit::In.pixels_per_unit(-120.0) - 1.0).abs() < 1e-9);
}

#[test]
fn size_unit_from_key_and_formatting() {
    assert_eq!(SizeUnit::from_key("px"), Some(SizeUnit::Px));
    assert_eq!(SizeUnit::from_key("POINT"), Some(SizeUnit::Pt));
    assert_eq!(SizeUnit::from_key(" inches "), Some(SizeUnit::In));
    assert_eq!(SizeUnit::from_key("cm"), Some(SizeUnit::Cm));
    assert_eq!(SizeUnit::from_key("mm"), Some(SizeUnit::Mm));
    assert_eq!(SizeUnit::from_key("em"), None);

    assert_eq!(SizeUnit::Px.format_value(1920.4), "1920");
    assert_eq!(SizeUnit::Px.format_value(1920.6), "1921");
    assert_eq!(SizeUnit::In.format_value(8.5), "8.50");
    assert_eq!(SizeUnit::Cm.format_value(21.0), "21.00");
    assert_eq!(SizeUnit::Mm.format_value(297.0), "297.00");
    assert_eq!(SizeUnit::Pt.format_value(72.25), "72.25");
}

#[test]
fn parse_and_format_ratios_handle_valid_and_invalid_inputs() {
    assert_eq!(parse_ratio_text("16:9").map(format_ratio).as_deref(), Some("16:9"));
    assert_eq!(parse_ratio_text("1/2").map(format_ratio).as_deref(), Some("1:2"));
    assert_eq!(parse_ratio_text("4 ÷ 3").map(format_ratio).as_deref(), Some("4:3"));
    assert_eq!(parse_ratio_text("1920x1080").map(format_ratio).as_deref(), Some("16:9"));
    assert_eq!(parse_ratio_text("1920×1080").map(format_ratio).as_deref(), Some("16:9"));
    assert_eq!(parse_ratio_text("3：2").map(format_ratio).as_deref(), Some("3:2"));
    assert_eq!(parse_ratio_text("1.5").map(format_ratio).as_deref(), Some("3:2"));
    assert_eq!(parse_ratio_text("1.2345").map(format_ratio).as_deref(), Some("1.234"));
    assert_eq!(parse_ratio_text("1.2346").map(format_ratio).as_deref(), Some("1.235"));

    for bad in ["", "   ", "0", "-1", "16:0", "0:9", "-4:3", "NaN", "inf", "1:2:3", "abc"] {
        assert_eq!(parse_ratio_text(bad), None, "expected None for {bad:?}");
    }
    assert_eq!(format_ratio(f64::NAN), "1:1");
    assert_eq!(format_ratio(-2.0), "1:1");
}

#[test]
fn size_binding_ratio_lock_and_2_of_3_invariant() {
    let mut b = SizeBinding::new(1920, 1080, 300, true);
    assert_eq!(b.pixel_size(), [1920, 1080]);
    assert!(b.is_locked(SizeField::Ratio));
    assert_eq!(b.ratio_text, "16:9");

    // Changing width with locked ratio updates height proportionally
    assert!(b.set_field_value(SizeField::Width, 1280.0));
    assert_eq!(b.pixel_size(), [1280, 720]);
    assert_eq!(b.height_text, "720");

    // Changing height with locked ratio updates width proportionally
    assert!(b.set_field_value(SizeField::Height, 1080.0));
    assert_eq!(b.pixel_size(), [1920, 1080]);

    // Locking a 3rd field unlocks the oldest one (Ratio)
    b.toggle_lock(SizeField::Width);
    assert_eq!(b.locked, vec![SizeField::Ratio, SizeField::Width]);
    assert!(!b.is_editable(SizeField::Height));
    assert!(!b.set_field_value(SizeField::Height, 500.0));

    b.toggle_lock(SizeField::Height);
    assert_eq!(b.locked, vec![SizeField::Width, SizeField::Height]);
    assert!(!b.is_locked(SizeField::Ratio));

    // Unlocking Height leaves Width locked; editing Ratio derives Height
    b.toggle_lock(SizeField::Height);
    assert!(b.apply_ratio_text("4:3"));
    assert_eq!(b.pixel_size(), [1920, 1440]);
}

#[test]
fn size_binding_rounding_clamping_and_invalid_input() {
    let mut b = SizeBinding::new(1000, 1000, 300, false);
    b.set_unit(SizeField::Width, SizeUnit::In);
    assert!((b.display_value(SizeField::Width).unwrap_or(0.0) - (1000.0 / 300.0)).abs() < 1e-9);

    // Changing DPI keeps pixel size and refreshes physical unit text
    b.set_dpi(100);
    assert_eq!(b.pixel_size(), [1000, 1000]);
    assert_eq!(b.width_text, "10.00");

    // Setting physical width rounds to integer pixels
    assert!(b.apply_width_text("2.505"));
    assert_eq!(b.pixel_size()[0], 251);

    // Invalid inputs leave pixel dimensions untouched and flag invalid ratio text
    let before = b.pixel_size();
    assert!(!b.set_field_value(SizeField::Width, 0.0));
    assert!(!b.set_field_value(SizeField::Width, -5.0));
    assert!(!b.set_field_value(SizeField::Width, f64::NAN));
    assert!(!b.set_field_value(SizeField::Width, f64::INFINITY));
    assert!(!b.apply_width_text("abc"));
    assert!(!b.apply_height_text("-10"));
    assert_eq!(b.pixel_size(), before);

    assert!(!b.apply_ratio_text("16:0"));
    assert!(b.ratio_invalid);
    assert!(!b.apply_ratio_text(""));
    assert!(!b.ratio_invalid);

    // Clamping to 1..=MAX_CANVAS_SIDE and 1..=MAX_DPI
    let clamped = SizeBinding::new(0, MAX_CANVAS_SIDE + 100, 0, false);
    assert_eq!(clamped.pixel_size(), [1, MAX_CANVAS_SIDE]);
    assert_eq!(clamped.dpi, 1.0);
    let max_dpi = SizeBinding::new(100, 100, MAX_DPI + 500, false);
    assert_eq!(max_dpi.dpi, f64::from(MAX_DPI));
}

#[test]
fn presets_and_grid_fit_are_valid() {
    for list in [PAPER_PRESETS, STANDARD_SIZE_PRESETS, LORA_1024_PRESETS, LORA_768_PRESETS] {
        assert!(!list.is_empty());
        for p in list {
            assert!((1..=MAX_CANVAS_SIDE).contains(&p.width));
            assert!((1..=MAX_CANVAS_SIDE).contains(&p.height));
            assert_eq!(find_size_preset(p.id), Some(p));
        }
    }
    assert!(!RATIO_PRESETS.is_empty());
    assert_eq!(find_size_preset("missing"), None);

    // LoRA presets align to 64 px grid
    for p in LORA_1024_PRESETS.iter().chain(LORA_768_PRESETS) {
        assert_eq!(p.width % 64, 0, "{} width", p.id);
        assert_eq!(p.height % 64, 0, "{} height", p.id);
    }

    assert_eq!(fit_ratio_to_grid(16.0 / 9.0, [1920, 1080]), [1920, 1024]);
    assert_eq!(fit_ratio_to_grid(1.0, [1000, 800]), [768, 768]);
    assert_eq!(fit_ratio_to_grid(0.0, [100, 200]), [100, 200]);

    let mut b = SizeBinding::new(100, 100, 300, false);
    if let Some(a4) = find_size_preset("paper_a4") {
        b.apply_preset(a4);
        assert_eq!(b.pixel_size(), [2480, 3508]);
    }
}
