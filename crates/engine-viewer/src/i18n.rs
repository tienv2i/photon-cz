use photon_cz_engine_ui::I18nCatalog;

pub const VIEWER_TRANSLATIONS: &[(&str, &str, &str)] = &[
    ("viewer.ctrl.open", "Open", "Mở"),
    ("viewer.ctrl.open.tip", "Open an image file", "Mở tệp ảnh"),
    ("viewer.ctrl.export", "Export", "Xuất ảnh"),
    (
        "viewer.ctrl.export.tip",
        "Export active image to PNG/JPEG/WebP/BMP/TIFF",
        "Xuất ảnh hiện tại ra PNG/JPEG/WebP/BMP/TIFF",
    ),
    ("viewer.ctrl.print", "Print", "In"),
    ("viewer.ctrl.print.tip", "Open print setup for the active image", "Mở hộp thoại thiết lập in cho ảnh hiện tại"),
    ("viewer.ctrl.help", "Help", "Trợ giúp"),
    ("viewer.ctrl.help.tip", "Show controls and CLI quick reference", "Xem hướng dẫn thao tác và lệnh CLI"),
    ("viewer.ctrl.settings", "Settings", "Cài đặt"),
    (
        "viewer.ctrl.settings.tip",
        "Configure renderer backend, theme, and language",
        "Tuỳ chỉnh bộ kết xuất, giao diện và ngôn ngữ",
    ),
    ("viewer.ctrl.zoom.in", "Zoom +", "Phóng +"),
    ("viewer.ctrl.zoom.in.tip", "Zoom in by 1.25x", "Phóng to 1.25x"),
    ("viewer.ctrl.zoom.out", "Zoom -", "Thu -"),
    ("viewer.ctrl.zoom.out.tip", "Zoom out by 0.8x", "Thu nhỏ 0.8x"),
    ("viewer.ctrl.zoom.actual", "100%", "100%"),
    ("viewer.ctrl.zoom.actual.tip", "Actual pixel size (1:1)", "Kích thước thật 1:1"),
    ("viewer.ctrl.zoom.fit", "Fit", "Vừa khung"),
    ("viewer.ctrl.zoom.fit.tip", "Fit image inside viewport", "Vừa khung hiển thị"),
    ("viewer.ctrl.nav.prev", "Prev", "Trước"),
    ("viewer.ctrl.nav.prev.tip", "Previous image in folder", "Ảnh trước trong thư mục"),
    ("viewer.ctrl.slideshow.play", "Play", "Phát"),
    ("viewer.ctrl.slideshow.pause", "Pause", "Tạm dừng"),
    ("viewer.ctrl.slideshow.tip", "Toggle folder slideshow", "Bật/tắt trình chiếu thư mục"),
    ("viewer.ctrl.nav.next", "Next", "Sau"),
    ("viewer.ctrl.nav.next.tip", "Next image in folder", "Ảnh tiếp trong thư mục"),
    ("viewer.ctrl.rotate.right", "Rotate R", "Xoay phải"),
    ("viewer.ctrl.rotate.right.tip", "Rotate 90° clockwise", "Xoay 90° theo chiều kim đồng hồ"),
    ("viewer.ctrl.rotate.left", "Rotate L", "Xoay trái"),
    ("viewer.ctrl.rotate.left.tip", "Rotate 90° counter-clockwise", "Xoay 90° ngược chiều kim đồng hồ"),
    ("viewer.ctrl.rotate.reset", "0°", "0°"),
    ("viewer.ctrl.rotate.reset.tip", "Reset rotation to 0°", "Đặt lại góc xoay về 0°"),
    ("viewer.ctrl.filmstrip", "Film Strip", "Dải ảnh"),
    ("viewer.ctrl.filmstrip.tip", "Toggle folder film strip", "Hiện/ẩn dải ảnh thư mục"),
    ("viewer.ctrl.fullscreen", "Full Screen", "Toàn màn hình"),
    ("viewer.ctrl.fullscreen.tip", "Toggle full screen mode", "Bật/tắt toàn màn hình"),
    ("viewer.ctrl.trash", "Move to Trash", "Chuyển vào thùng rác"),
    ("viewer.ctrl.trash.tip", "Move current image to Trash (Del)", "Chuyển ảnh hiện tại vào Thùng rác (Del)"),
    ("viewer.trash.moved", "Moved {file} to Trash", "Đã chuyển {file} vào Thùng rác"),
    ("viewer.status.empty", "No image loaded", "Chưa mở ảnh"),
    ("viewer.status.bar_idle", "Idle — Click Open to load an image", "Chưa mở ảnh — Bấm Mở để xem ảnh"),
    ("viewer.canvas.empty_title", "Click Open to view an image", "Bấm Mở để xem ảnh"),
    (
        "viewer.canvas.empty_hint",
        "Scroll wheel: Zoom   |   Mouse drag: Pan",
        "Cuộn chuột: Phóng/Thu   |   Kéo chuột: Di chuyển",
    ),
    ("viewer.canvas.decoding", "Decoding...", "Đang giải mã..."),
    ("viewer.canvas.error_title", "Cannot display image", "Không thể hiển thị ảnh"),
    ("viewer.nav.prev_edge", "Previous image (Left edge)", "Ảnh trước (Cạnh trái)"),
    ("viewer.nav.next_edge", "Next image (Right edge)", "Ảnh tiếp theo (Cạnh phải)"),
    (
        "viewer.filmstrip.empty",
        "Film Strip: (open an image to list folder)",
        "Dải ảnh: (mở một ảnh để liệt kê thư mục)",
    ),
    ("viewer.dialog.print.title", "Print Image", "In ảnh"),
    ("viewer.dialog.print.action", "Print", "In"),
    ("viewer.dialog.export.title", "Export Image", "Xuất ảnh"),
    ("viewer.dialog.export.action", "Export", "Xuất ảnh"),
    ("viewer.export.format", "Format", "Định dạng"),
    ("viewer.export.output", "Output File", "Tệp đầu ra"),
    ("viewer.export.quality", "JPEG Quality (1-100)", "Chất lượng JPEG (1-100)"),
    ("viewer.export.bake_rotation", "Apply View Rotation", "Gộp góc xoay hiện tại"),
    ("viewer.export.saved", "Exported image to {file}", "Đã xuất ảnh ra {file}"),
    ("viewer.print.printer", "Printer Queue", "Máy in"),
    ("viewer.print.paper", "Paper Size", "Khổ giấy"),
    ("viewer.print.fit", "Page Fit", "Tỉ lệ trang"),
    ("viewer.print.fit.contain", "Contain", "Vừa trang"),
    ("viewer.print.fit.cover", "Cover", "Lấp đầy trang"),
    ("viewer.print.fit.actual", "Actual Size", "Kích thước thật"),
    ("viewer.print.copies", "Copies", "Số bản"),
    (
        "viewer.print.sent",
        "Sent {file} to {printer} ({paper}, {copies}x)",
        "Đã gửi {file} tới {printer} ({paper}, {copies}x)",
    ),
    (
        "viewer.print.queued",
        "Print ready ({printer}, {paper}, {copies}x): {file}",
        "Sẵn sàng in ({printer}, {paper}, {copies}x): {file}",
    ),
    ("viewer.copy_path.done", "Copied path: {path}", "Đã chép đường dẫn: {path}"),
    ("viewer.ctx.open", "Open…", "Mở tệp…"),
    ("viewer.ctx.export", "Export…", "Xuất ảnh…"),
    ("viewer.ctx.print", "Print…", "In…"),
    ("viewer.ctx.zoom_in", "Zoom In", "Phóng to"),
    ("viewer.ctx.zoom_out", "Zoom Out", "Thu nhỏ"),
    ("viewer.ctx.zoom_actual", "Actual Size (100%)", "Kích thước thật (100%)"),
    ("viewer.ctx.zoom_fit", "Fit to Window", "Vừa cửa sổ"),
    ("viewer.ctx.prev", "Previous Image", "Ảnh trước"),
    ("viewer.ctx.next", "Next Image", "Ảnh tiếp theo"),
    ("viewer.ctx.rotate_right", "Rotate 90° Right", "Xoay phải 90°"),
    ("viewer.ctx.rotate_left", "Rotate 90° Left", "Xoay trái 90°"),
    ("viewer.ctx.rotate_reset", "Reset Rotation (0°)", "Đặt lại góc xoay (0°)"),
    ("viewer.ctx.copy_path", "Copy File Path", "Sao chép đường dẫn"),
    ("viewer.ctx.filmstrip", "Toggle Film Strip", "Bật/tắt Dải ảnh"),
    ("viewer.ctx.fullscreen", "Toggle Full Screen", "Bật/tắt Toàn màn hình"),
    ("viewer.ctx.settings", "Settings…", "Cài đặt…"),
    ("viewer.ctx.trash", "Move to Trash", "Chuyển vào thùng rác"),
    ("viewer.dialog.help.title", "Help — Controls & CLI", "Trợ giúp — Điều khiển & CLI"),
    ("viewer.field.file", "File", "Tệp"),
    ("viewer.field.mime_type", "MIME Type", "Loại MIME"),
    ("viewer.field.dimensions", "Dimensions", "Kích thước"),
    ("viewer.field.message", "Summary", "Tóm tắt"),
    ("viewer.field.mouse", "Mouse", "Chuột"),
    ("viewer.field.toolbar", "Toolbar", "Thanh công cụ"),
    ("viewer.field.cli", "CLI", "CLI"),
    ("viewer.help.mouse", "Scroll wheel: Zoom | Left-drag: Pan", "Cuộn chuột: Phóng/Thu | Kéo chuột trái: Di chuyển"),
    (
        "viewer.help.toolbar",
        "Open, Export, Print, Settings, Zoom +/-/100%/Fit, Prev/Play/Next, Rotate L/R/0°, Film Strip, Full Screen",
        "Mở, Xuất ảnh, In, Cài đặt, Phóng +/Thu -/100%/Vừa khung, Trước/Phát/Sau, Xoay Trái/Phải/0°, Dải ảnh, Toàn màn hình",
    ),
];

pub fn install_translations(catalog: &mut I18nCatalog) {
    catalog.insert_batch(VIEWER_TRANSLATIONS);
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_cz_engine_ui::Locale;

    #[test]
    fn viewer_translations_have_complete_en_and_vi_parity() {
        let mut cat = I18nCatalog::default();
        install_translations(&mut cat);
        for &(key, _, _) in VIEWER_TRANSLATIONS {
            for &loc in Locale::ALL {
                let text = cat.get(loc, key);
                assert!(text.is_some_and(|s| !s.trim().is_empty()), "missing `{key}` for {loc:?}");
            }
        }
    }
}
