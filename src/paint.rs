//! Shared look of the menu, its submenus and the hover hint, plus the tray icon image.
//! Sizes are given in pixels at 120 DPI (125%), where the design was made.

use crate::wide;
use windows_sys::Win32::Foundation::{HWND, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

const fn gray(level: u32) -> u32 {
    level | level << 8 | level << 16
}
pub const BACKGROUND: u32 = gray(43);
pub const LINE: u32 = gray(62);
pub const TEXT: u32 = gray(235);
/// Submenu lines are drawn in two passes, which comes closest to the original text weight.
pub const TEXT_DISABLED: [u32; 2] = [gray(160), gray(199)];
pub const ARROW: u32 = gray(215);

#[derive(Clone, Copy)]
pub struct Scale(pub u32);

impl Scale {
    pub fn of(window: HWND) -> Self {
        #[cfg(feature = "preview")]
        if let Some(dpi) = std::env::var("REF_DPI").ok().and_then(|dpi| dpi.parse().ok()) {
            return Self(dpi);
        }
        Self(unsafe { GetDpiForWindow(window) })
    }

    pub fn px(self, value: i32) -> i32 {
        (value as f64 * self.0 as f64 / 120.0).round() as i32
    }
}

pub struct Font(HFONT);

impl Font {
    /// Segoe UI 10.5 pt.
    pub fn new(scale: Scale) -> Self {
        let height = -(10.5 * scale.0 as f64 / 72.0).round() as i32;
        Self(unsafe {
            CreateFontW(
                height, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, 0, wide("Segoe UI").as_ptr(),
            )
        })
    }

    /// Text width and line height.
    pub fn measure(&self, text: &str) -> SIZE {
        unsafe {
            let dc = GetDC(std::ptr::null_mut());
            let previous = SelectObject(dc, self.0);
            let text = wide(text);
            let mut size = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32 - 1, &mut size);
            SelectObject(dc, previous);
            ReleaseDC(std::ptr::null_mut(), dc);
            size
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

/// Off-screen canvas that is copied to the window in one step.
pub struct Canvas(HDC);

impl Canvas {
    /// Paints `window` in response to `WM_PAINT`.
    pub fn paint(window: HWND, width: i32, height: i32, draw: impl FnOnce(&Canvas)) {
        unsafe {
            let mut paint: PAINTSTRUCT = std::mem::zeroed();
            let screen = BeginPaint(window, &mut paint);
            let dc = CreateCompatibleDC(screen);
            // An 8-bit-per-channel section keeps ClearType also on 10-bit displays.
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..info.bmiHeader
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            let previous = SelectObject(dc, bitmap);
            let canvas = Canvas(dc);
            canvas.fill(0, 0, width, height, LINE);
            canvas.fill(1, 1, width - 2, height - 2, BACKGROUND);
            draw(&canvas);
            BitBlt(screen, 0, 0, width, height, dc, 0, 0, SRCCOPY);
            SelectObject(dc, previous);
            DeleteObject(bitmap);
            DeleteDC(dc);
            EndPaint(window, &paint);
        }
    }

    pub fn fill(&self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        unsafe {
            SetDCBrushColor(self.0, color);
            FillRect(self.0, &RECT { left: x, top: y, right: x + width, bottom: y + height }, GetStockObject(DC_BRUSH));
        }
    }

    /// Single centred line. `margins` are the side margins left and right of the text.
    /// With a known `behind` colour the text is smoothed with ClearType: Windows may fall
    /// back to gray smoothing when the text background is transparent.
    pub fn text(&self, font: &Font, text: &str, mut area: RECT, color: u32, behind: Option<u32>, margins: (i32, i32)) {
        area.left += margins.0;
        area.right -= margins.1;
        let text = wide(text);
        unsafe {
            let previous = SelectObject(self.0, font.0);
            SetTextColor(self.0, color);
            SetBkMode(self.0, if behind.is_some() { OPAQUE } else { TRANSPARENT } as i32);
            SetBkColor(self.0, behind.unwrap_or(BACKGROUND));
            DrawTextW(
                self.0, text.as_ptr(), text.len() as i32 - 1, &mut area,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(self.0, previous);
        }
    }
}

/// Pixels `[from, to)` of row `y` in a rounded rectangle.
fn rounded_row(width: i32, height: i32, diameter: i32, y: i32) -> (i32, i32) {
    let radius = diameter as f64 / 2.0;
    let distance = (radius - y as f64).max(y as f64 - (height as f64 - radius)).max(0.0);
    let reach = (radius * radius - distance * distance).max(0.0).sqrt();
    let inset = if distance > 0.0 && distance < radius { 1e-3 } else { 0.0 };
    ((radius - reach + inset).ceil() as i32, (width as f64 - radius + reach - inset).ceil() as i32)
}

pub fn rounded_region(width: i32, height: i32, diameter: i32) -> HRGN {
    unsafe {
        let region = CreateRectRgn(0, diameter, width, height - diameter);
        for y in (0..diameter).chain(height - diameter..height) {
            let (from, to) = rounded_row(width, height, diameter, y);
            let row = CreateRectRgn(from, y, to, y + 1);
            CombineRgn(region, region, row, RGN_OR);
            DeleteObject(row);
        }
        region
    }
}

// ----------------------------------------------------------------- tray icon

const ICON: usize = 64;
const CLAUDE: [u8; 3] = [255, 165, 115];
const CODEX: [u8; 3] = [93, 221, 187];
const UNKNOWN: [u8; 3] = [90, 94, 104];

/// Premultiplied RGBA image: one rounded tile made of two level bars.
fn icon_pixels(claude: Option<f64>, codex: Option<f64>) -> Vec<[f64; 4]> {
    let mut pixels = vec![[0.0; 4]; ICON * ICON];
    for (left, value, color) in [(5.0, claude, CLAUDE), (32.0, codex, CODEX)] {
        let muted = if value.is_some() { color.map(|channel| channel / 3) } else { UNKNOWN };
        bar(&mut pixels, left, 5.0, muted);
        if let Some(remaining) = value.filter(|remaining| *remaining > 0.0) {
            bar(&mut pixels, left, 59.0 - remaining * 54.0 / 100.0, color);
        }
    }
    pixels
}

/// Blends a 27 pixel wide rectangle from `top` to row 59, clipped to the tile.
fn bar(pixels: &mut [[f64; 4]], left: f64, top: f64, color: [u8; 3]) {
    // Pixel centres lie on whole coordinates, so a pixel covers half a unit to each side.
    // Rows are sampled four times, like in the original drawing library.
    let columns = |x: f64| ((left + 27.0).min(x + 0.5) - left.max(x - 0.5)).clamp(0.0, 1.0);
    let rows = |y: f64| (0..4).filter(|part| (top..59.0).contains(&(y - 0.5 + *part as f64 / 4.0))).count() as f64 / 4.0;
    for y in 5..59 {
        let (from, to) = rounded_row(54, 54, 24, y as i32 - 5);
        for x in (from + 5) as usize..(to + 5) as usize {
            let alpha = columns(x as f64) * rows(y as f64);
            let pixel = &mut pixels[y * ICON + x];
            for (channel, source) in pixel.iter_mut().zip([color[0], color[1], color[2], 255]) {
                *channel = source as f64 * alpha + *channel * (1.0 - alpha);
            }
        }
    }
}

pub fn tray_icon(claude: Option<f64>, codex: Option<f64>) -> HICON {
    let pixels: Vec<[u8; 4]> = icon_pixels(claude, codex)
        .into_iter()
        .map(|[red, green, blue, alpha]| [blue, green, red, alpha].map(|channel| channel.round() as u8))
        .collect();
    unsafe {
        let color = CreateBitmap(ICON as i32, ICON as i32, 1, 32, pixels.as_ptr().cast());
        let mask = CreateBitmap(ICON as i32, ICON as i32, 1, 1, [0u8; ICON * ICON / 8].as_ptr().cast());
        let icon = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color });
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

/// Raw premultiplied RGBA pixels for comparison with the original image.
#[cfg(feature = "preview")]
pub fn icon_bytes(claude: Option<f64>, codex: Option<f64>) -> Vec<u8> {
    icon_pixels(claude, codex).into_iter().flatten().map(|channel| channel.round() as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows measured in the original menu and hint at 120 and 96 DPI.
    #[test]
    fn corners_match_the_original() {
        let rows = |w, h, d, range: std::ops::Range<i32>| range.map(|y| rounded_row(w, h, d, y)).collect::<Vec<_>>();
        assert_eq!(rows(210, 212, 10, 0..6), [(5, 205), (3, 208), (2, 209), (1, 210), (1, 210), (0, 210)]);
        assert_eq!(rows(210, 212, 10, 207..212), [(0, 210), (1, 210), (1, 210), (2, 209), (3, 208)]);
        assert_eq!(rows(321, 28, 5, 0..4), [(3, 319), (1, 321), (1, 321), (0, 321)]);
        assert_eq!(rows(178, 212, 8, 0..5), [(4, 174), (2, 177), (1, 178), (1, 178), (0, 178)]);
        assert_eq!(rows(255, 28, 4, 25..28), [(0, 255), (0, 255), (1, 255)]);
    }
}
