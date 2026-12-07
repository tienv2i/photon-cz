//! Static zero-IO EN/VI translations for `photoncz-painter` chrome, menus, tools & sidebar (`L2`).

pub const PAINTER_TRANSLATIONS: &[(&str, &str, &str)] = &[
    // Splash / Start Screen
    ("painter.app.title", "PhotonCZ Painter", "PhotonCZ Painter"),
    (
        "painter.splash.subtitle",
        "Non-destructive layer editor built on Engine Core (iced + wgpu)",
        "Trình chỉnh sửa ảnh theo lớp trên nền Engine Core (iced + wgpu)",
    ),
    ("painter.splash.new", "New Document…", "Tạo tài liệu mới…"),
    ("painter.splash.open", "Open File…", "Mở tệp…"),
    ("painter.splash.presets", "Start from Preset", "Khởi tạo nhanh từ mẫu"),
    ("painter.splash.recent", "Recent Files", "Tệp mở gần đây"),
    ("painter.splash.empty_recent", "No recent documents yet.", "Chưa có tài liệu gần đây."),
    (
        "painter.splash.font_startup",
        "Font policy: 1 embedded font loaded (Noto Sans) — System fonts lazy-load when Text tool is used",
        "Chính sách font: chỉ nạp 1 font khi khởi động (Noto Sans) — Font hệ thống sẽ lazy-load khi dùng Text tool",
    ),
    // Top Menu Bar (PhotoCraft 10-menu parity)
    ("painter.menu.file", "File", "Tệp"),
    ("painter.menu.edit", "Edit", "Chỉnh sửa"),
    ("painter.menu.image", "Image", "Hình ảnh"),
    ("painter.menu.layer", "Layer", "Lớp"),
    ("painter.menu.type", "Type", "Văn bản"),
    ("painter.menu.select", "Select", "Vùng chọn"),
    ("painter.menu.filter", "Filter", "Bộ lọc"),
    ("painter.menu.view", "View", "Hiển thị"),
    ("painter.menu.window", "Window", "Cửa sổ"),
    ("painter.menu.help", "Help", "Trợ giúp"),
    // Menu Items
    ("painter.cmd.new", "New…", "Tạo mới…"),
    ("painter.cmd.open", "Open…", "Mở…"),
    ("painter.cmd.close", "Close", "Đóng tài liệu"),
    ("painter.cmd.export", "Export As…", "Xuất ra tệp…"),
    ("painter.cmd.exit", "Exit", "Thoát"),
    ("painter.cmd.undo", "Undo", "Hoàn tác"),
    ("painter.cmd.redo", "Redo", "Làm lại"),
    ("painter.cmd.fill", "Fill…", "Tô màu…"),
    ("painter.cmd.free_transform", "Free Transform", "Biến hình tự do"),
    ("painter.cmd.image_size", "Image Size…", "Kích thước ảnh…"),
    ("painter.cmd.canvas_size", "Canvas Size…", "Kích thước Canvas…"),
    ("painter.cmd.new_layer", "New Layer", "Tạo lớp mới"),
    ("painter.cmd.load_system_fonts", "Load System Font Catalog (Lazy)", "Nạp bộ font hệ thống (Lazy)"),
    ("painter.cmd.select_all", "All", "Chọn tất cả"),
    ("painter.cmd.deselect", "Deselect", "Bỏ chọn"),
    ("painter.cmd.quick_mask", "Edit in Quick Mask Mode", "Chế độ Quick Mask"),
    ("painter.cmd.blur_gaussian", "Gaussian Blur…", "Làm mờ Gaussian…"),
    ("painter.cmd.zoom_in", "Zoom In", "Phóng to"),
    ("painter.cmd.zoom_out", "Zoom Out", "Thu nhỏ"),
    ("painter.cmd.fit_screen", "Fit on Screen", "Vừa màn hình"),
    ("painter.cmd.rulers", "Rulers", "Thước đo"),
    ("painter.cmd.grid", "Grid", "Lưới"),
    ("painter.cmd.guides", "Guides", "Đường gióng"),
    ("painter.cmd.snap", "Snap", "Bắt dính"),
    ("painter.cmd.workspace", "Workspace", "Không gian làm việc"),
    ("painter.cmd.toggle_tools", "Tools", "Thanh công cụ"),
    ("painter.cmd.toggle_options", "Options", "Thanh tùy chọn"),
    ("painter.cmd.toggle_sidebar", "Right Dock Panels", "Bảng bên phải"),
    ("painter.cmd.about", "About PhotonCZ Painter", "Giới thiệu PhotonCZ Painter"),
    // Tools
    ("painter.tool.move", "Move Tool", "Công cụ Di chuyển"),
    ("painter.tool.marquee", "Rectangular Marquee", "Chọn vùng chữ nhật"),
    ("painter.tool.lasso", "Lasso Tool", "Chọn vùng tự do"),
    ("painter.tool.quick_select", "Quick Selection", "Chọn nhanh"),
    ("painter.tool.crop", "Crop Tool", "Cắt xén ảnh"),
    ("painter.tool.eyedropper", "Eyedropper", "Hút màu"),
    ("painter.tool.spot_healing", "Spot Healing Brush", "Chấm sửa khuyết điểm"),
    ("painter.tool.brush", "Brush Tool", "Cọ vẽ"),
    ("painter.tool.eraser", "Eraser Tool", "Tẩy"),
    ("painter.tool.fill", "Paint Bucket", "Đổ màu"),
    ("painter.tool.gradient", "Gradient Tool", "Tô chuyển sắc"),
    ("painter.tool.clone", "Clone Stamp", "Nhân bản vùng"),
    ("painter.tool.blur", "Blur Tool", "Làm mờ cục bộ"),
    ("painter.tool.dodge", "Dodge Tool", "Làm sáng vùng"),
    ("painter.tool.pen", "Pen Tool", "Bút Vector"),
    ("painter.tool.type", "Horizontal Type Tool", "Công cụ Chữ"),
    ("painter.tool.path_select", "Path Selection", "Chọn đường Path"),
    ("painter.tool.shape", "Rectangle Shape", "Vẽ hình Vector"),
    ("painter.tool.hand", "Hand Tool", "Bàn tay kéo khung"),
    ("painter.tool.rotate", "Rotate View", "Xoay góc nhìn"),
    ("painter.tool.zoom", "Zoom Tool", "Kính lúp"),
    // ToolRail / OptionsBar / RightSidebar labels
    ("painter.rail.toggle_cols", "Toggle 1 / 2 Tool Columns", "Đổi thanh công cụ 1 / 2 cột"),
    ("painter.rail.screen_mode", "Cycle Screen Mode", "Đổi chế độ màn hình"),
    ("painter.options.home", "Return to Splash / Home", "Về màn hình Splash / Home"),
    ("painter.options.size", "Size", "Cỡ"),
    ("painter.options.hardness", "Hard", "Cứng"),
    ("painter.options.opacity", "Opacity", "Độ đục"),
    ("painter.options.flow", "Flow", "Lưu lượng"),
    ("painter.colors.fg", "FG", "Chính"),
    ("painter.colors.bg", "BG", "Nền"),
    ("painter.colors.swap", "Swap", "Đảo"),
    ("painter.swatches.add", "Save FG", "Lưu màu"),
    ("painter.options.commit", "Commit", "Áp dụng"),
    ("painter.options.cancel", "Cancel", "Hủy"),
    ("painter.sidebar.color", "Color", "Màu sắc"),
    ("painter.sidebar.swatches", "Swatches", "Bảng mẫu"),
    ("painter.sidebar.properties", "Properties", "Thuộc tính"),
    ("painter.sidebar.adjustments", "Adjustments", "Điều chỉnh"),
    ("painter.sidebar.layers", "Layers", "Lớp"),
    ("painter.sidebar.channels", "Channels", "Kênh màu"),
    ("painter.sidebar.paths", "Paths", "Đường Path"),
    ("painter.sidebar.navigator", "Navigator", "Điều hướng"),
    ("painter.sidebar.histogram", "Histogram", "Biểu đồ sáng"),
    ("painter.sidebar.history", "History", "Lịch sử"),
    ("painter.sidebar.brushes", "Brushes", "Đầu cọ"),
];

#[cfg(test)]
mod tests {
    use photon_cz_engine_ui::{I18nCatalog, Locale};

    use super::PAINTER_TRANSLATIONS;

    #[test]
    fn painter_translations_have_complete_non_empty_en_and_vi_parity() {
        let mut cat = I18nCatalog::default();
        cat.insert_batch(PAINTER_TRANSLATIONS);
        for &(key, _, _) in PAINTER_TRANSLATIONS {
            let en = cat.get(Locale::En, key).unwrap_or("");
            let vi = cat.get(Locale::Vi, key).unwrap_or("");
            assert!(!en.trim().is_empty(), "missing En translation for {key}");
            assert!(!vi.trim().is_empty(), "missing Vi translation for {key}");
        }
    }
}
