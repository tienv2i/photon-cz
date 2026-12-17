//! Home / welcome screen and new-document dialog snapshot builders.

use std::path::Path;

use photon_painter_engine::{
    ColorMode, DocBgMode, DocBgPreset, DocUnit, PainterDocumentSlot, PainterState, PresetCategory, built_in_presets,
    format_bytes_human, format_size_label, preset_matches_search, px_to_unit,
};
use photon_painter_ui_kit::{
    NewDocumentDialogSpec, PresetCardSpec, PresetCategoryChipSpec, RecentFileItem, SplashSpec, StudioChoiceSpec,
};

pub(crate) fn build_splash_spec(
    docs: &PainterDocumentSlot,
    _ws: &PainterState,
    tr: &dyn Fn(&str) -> String,
) -> SplashSpec {
    let recent = docs
        .recent_files
        .iter()
        .map(|r| RecentFileItem {
            exists: Path::new(&r.path).exists(),
            path: r.path.clone(),
            file_name: r.file_name.clone(),
        })
        .collect();

    let app_tooltip = format!("{} · {}", tr("painter.splash.subtitle"), tr("painter.splash.font_startup"));

    SplashSpec {
        app_title: tr("painter.app.title"),
        version_label: format!("v{}", env!("CARGO_PKG_VERSION")),
        app_tooltip,
        new_doc_label: tr("painter.splash.new_doc"),
        new_doc_tooltip: tr("painter.splash.new_doc_tip"),
        from_clipboard_label: tr("painter.splash.from_clipboard"),
        from_clipboard_tooltip: tr("painter.splash.from_clipboard_tip"),
        has_clipboard: true,
        open_file_label: tr("painter.splash.open"),
        open_file_tooltip: tr("painter.splash.open_tip"),
        recent_heading: tr("painter.splash.recent"),
        clear_recent_label: tr("painter.splash.clear_recent"),
        empty_recent_label: tr("painter.splash.empty_recent"),
        missing_label: tr("painter.splash.recent_missing"),
        remove_recent_tooltip: tr("painter.splash.remove_recent"),
        recent,
    }
}

pub(crate) fn build_new_doc_dialog_spec(
    docs: &PainterDocumentSlot,
    clipboard_dims: Option<(u32, u32)>,
    tr: &dyn Fn(&str) -> String,
) -> Option<NewDocumentDialogSpec> {
    let modal = docs.new_doc_modal.as_ref()?;
    let searching = !modal.search.trim().is_empty();

    let mut categories: Vec<PresetCategoryChipSpec> = PresetCategory::BUILTIN
        .iter()
        .map(|&cat| PresetCategoryChipSpec {
            key: cat.key().to_string(),
            label: tr(cat.i18n_key()),
            active: !searching && modal.category == cat,
        })
        .collect();
    if !docs.user_presets.is_empty() {
        categories.push(PresetCategoryChipSpec {
            key: PresetCategory::Saved.key().to_string(),
            label: tr(PresetCategory::Saved.i18n_key()),
            active: !searching && modal.category == PresetCategory::Saved,
        });
    }

    let mut recent_cards: Vec<PresetCardSpec> = Vec::new();
    if let Some((cw, ch)) = clipboard_dims
        && cw > 0
        && ch > 0
    {
        recent_cards.push(PresetCardSpec {
            selected: modal.selected_preset_id == "clipboard",
            id: "clipboard".to_string(),
            name: tr("painter.new_doc.clipboard"),
            size_label: format_size_label(cw, ch, 72, DocUnit::Pixels),
            ppi_label: "72 PPI".to_string(),
            width_px: cw,
            height_px: ch,
        });
    }
    let recent_limit = if recent_cards.is_empty() { 4 } else { 3 };
    recent_cards.extend(docs.recent_presets.iter().enumerate().take(recent_limit).map(|(idx, rec)| {
        let cid = format!("recent-{idx}");
        PresetCardSpec {
            selected: modal.selected_preset_id == cid,
            id: cid,
            name: rec.name.clone(),
            size_label: format_size_label(rec.width_px, rec.height_px, rec.ppi, rec.unit),
            ppi_label: format!("{} PPI", rec.ppi),
            width_px: rec.width_px,
            height_px: rec.height_px,
        }
    }));

    let grid_cards = collect_preset_grid_cards(docs, modal, clipboard_dims, searching, tr);
    let grid_heading = if searching { tr("painter.new_doc.search_results") } else { tr(modal.category.i18n_key()) };

    let d = &modal.draft;
    let print_in_w = px_to_unit(d.width_px, d.ppi, DocUnit::Inches);
    let print_in_h = px_to_unit(d.height_px, d.ppi, DocUnit::Inches);
    let ram = format_bytes_human(d.estimated_layer_bytes());
    let summary_label = format!(
        "{} × {} px · {:.1} × {:.1} in · {}{}",
        d.width_px,
        d.height_px,
        print_in_w,
        print_in_h,
        ram,
        tr("painter.new_doc.per_layer"),
    );

    Some(NewDocumentDialogSpec {
        title: tr("painter.new_doc.title"),
        create_label: tr("painter.new_doc.create"),
        cancel_label: tr("painter.new_doc.cancel"),
        reset_label: tr("painter.new_doc.reset"),
        from_clipboard_label: tr("painter.new_doc.from_clipboard"),
        from_clipboard_tooltip: tr("painter.new_doc.from_clipboard_tip"),
        has_clipboard: clipboard_dims.is_some_and(|(w, h)| w > 0 && h > 0),
        search_query: modal.search.clone(),
        search_hint: tr("painter.new_doc.search_hint"),
        recent_heading: tr("painter.new_doc.recent"),
        grid_heading,
        empty_grid_label: tr("painter.new_doc.no_match"),
        categories,
        recent_cards,
        grid_cards,
        name_label: tr("painter.new_doc.name"),
        width_label: tr("painter.new_doc.width"),
        height_label: tr("painter.new_doc.height"),
        swap_orientation_tooltip: tr("painter.new_doc.swap_orientation"),
        resolution_label: tr("painter.new_doc.resolution"),
        color_model_label: tr("painter.new_doc.color_model"),
        background_label: tr("painter.new_doc.background"),
        bg_mode_label: tr("painter.new_doc.bg_mode"),
        add_empty_layer_label: tr("painter.new_doc.add_empty_layer"),
        save_preset_label: tr("painter.new_doc.save_preset"),
        delete_preset_label: tr("painter.new_doc.delete_preset"),
        can_delete_preset: modal.selected_preset_id.starts_with("user-"),
        doc_name: d.name.clone(),
        unit_key: d.unit.key().to_string(),
        unit_choices: DocUnit::ALL
            .iter()
            .map(|u| StudioChoiceSpec { key: u.key().to_string(), label: u.suffix().to_string() })
            .collect(),
        color_model_key: d.color_mode.key().to_string(),
        color_model_choices: [
            (ColorMode::Rgb8, "RGB 8"),
            (ColorMode::Rgb16, "RGB 16"),
            (ColorMode::Cmyk8, "CMYK"),
            (ColorMode::Grayscale8, "Gray"),
        ]
        .iter()
        .map(|(m, lbl)| StudioChoiceSpec { key: m.key().to_string(), label: (*lbl).to_string() })
        .collect(),
        bg_preset_key: d.bg_preset.key().to_string(),
        bg_preset_choices: DocBgPreset::ALL
            .iter()
            .map(|b| StudioChoiceSpec { key: b.key().to_string(), label: tr(b.i18n_key()) })
            .collect(),
        bg_mode_key: d.bg_mode.key().to_string(),
        bg_mode_choices: DocBgMode::ALL
            .iter()
            .map(|m| StudioChoiceSpec { key: m.key().to_string(), label: tr(m.i18n_key()) })
            .collect(),
        show_add_empty_layer: d.bg_mode == DocBgMode::AsFirstLayer,
        add_empty_layer: d.add_empty_layer,
        summary_label,
        sync_nonce: modal.sync_nonce,
    })
}

pub(crate) fn collect_preset_grid_cards(
    docs: &PainterDocumentSlot,
    modal: &photon_painter_engine::NewDocumentModalState,
    clipboard_dims: Option<(u32, u32)>,
    searching: bool,
    tr: &dyn Fn(&str) -> String,
) -> Vec<PresetCardSpec> {
    let mut cards = Vec::new();
    if searching {
        if let Some((cw, ch)) = clipboard_dims
            && cw > 0
            && ch > 0
        {
            let name = tr("painter.new_doc.clipboard");
            let sz = format_size_label(cw, ch, 72, DocUnit::Pixels);
            if preset_matches_search(&name, "Clipboard", cw, ch, &sz, &modal.search) {
                cards.push(PresetCardSpec {
                    id: "clipboard".to_string(),
                    name,
                    size_label: sz,
                    ppi_label: "72 PPI".to_string(),
                    width_px: cw,
                    height_px: ch,
                    selected: modal.selected_preset_id == "clipboard",
                });
            }
        }
        for bp in built_in_presets() {
            let sz = format_size_label(bp.size.width, bp.size.height, bp.dpi, bp.unit);
            if preset_matches_search(
                bp.title,
                &tr(bp.category.i18n_key()),
                bp.size.width,
                bp.size.height,
                &sz,
                &modal.search,
            ) {
                cards.push(PresetCardSpec {
                    id: bp.id.to_string(),
                    name: bp.title.to_string(),
                    size_label: sz,
                    ppi_label: format!("{} PPI", bp.dpi),
                    width_px: bp.size.width,
                    height_px: bp.size.height,
                    selected: modal.selected_preset_id == bp.id,
                });
            }
        }
        let saved_cat_lbl = tr(PresetCategory::Saved.i18n_key());
        for up in &docs.user_presets {
            let sz = format_size_label(up.width_px, up.height_px, up.ppi, up.unit);
            if preset_matches_search(&up.name, &saved_cat_lbl, up.width_px, up.height_px, &sz, &modal.search) {
                cards.push(PresetCardSpec {
                    id: up.id.clone(),
                    name: up.name.clone(),
                    size_label: sz,
                    ppi_label: format!("{} PPI", up.ppi),
                    width_px: up.width_px,
                    height_px: up.height_px,
                    selected: modal.selected_preset_id == up.id,
                });
            }
        }
    } else if modal.category == PresetCategory::Saved {
        for up in &docs.user_presets {
            cards.push(PresetCardSpec {
                id: up.id.clone(),
                name: up.name.clone(),
                size_label: format_size_label(up.width_px, up.height_px, up.ppi, up.unit),
                ppi_label: format!("{} PPI", up.ppi),
                width_px: up.width_px,
                height_px: up.height_px,
                selected: modal.selected_preset_id == up.id,
            });
        }
    } else {
        for bp in built_in_presets().iter().filter(|p| p.category == modal.category) {
            cards.push(PresetCardSpec {
                id: bp.id.to_string(),
                name: bp.title.to_string(),
                size_label: format_size_label(bp.size.width, bp.size.height, bp.dpi, bp.unit),
                ppi_label: format!("{} PPI", bp.dpi),
                width_px: bp.size.width,
                height_px: bp.size.height,
                selected: modal.selected_preset_id == bp.id,
            });
        }
    }
    cards
}
