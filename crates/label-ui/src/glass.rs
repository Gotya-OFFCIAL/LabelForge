//! Windows glass support: system backdrop detection and the CPU frost used
//! behind overlay surfaces.
//!
//! The canvas is rendered on the CPU already (`label_render::render_rgba`), so
//! blurring it for a dialog or toast costs one downsample + three box passes
//! per canvas edit, not per frame.

use eframe::egui;

/// How much glass the user asked for, independent of what Windows allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassMode {
    /// Follow the Windows transparency and contrast settings.
    #[default]
    FollowSystem,
    /// Use glass even when Windows transparency is off (high contrast still
    /// wins).
    Always,
    /// Always paint opaque surfaces.
    Never,
}

impl GlassMode {
    /// `LABELFORGE_GLASS=always|never` overrides the system setting; used for
    /// screenshots and for testing the fallback tiers.
    pub fn from_env() -> Self {
        match std::env::var("LABELFORGE_GLASS").as_deref() {
            Ok("always") => Self::Always,
            Ok("never") => Self::Never,
            _ => Self::FollowSystem,
        }
    }
}

/// The Windows signals that decide whether backdrop acrylic and translucent
/// fills are allowed.
#[derive(Clone, Copy, Debug)]
pub struct GlassPrefs {
    pub system_transparency: bool,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    pub dark: bool,
    pub windows_build: u32,
}

impl Default for GlassPrefs {
    fn default() -> Self {
        Self {
            system_transparency: true,
            high_contrast: false,
            reduced_motion: false,
            dark: false,
            windows_build: 0,
        }
    }
}

impl GlassPrefs {
    /// Reads the Windows personalization signals once at startup.
    pub fn load() -> Self {
        #[cfg(windows)]
        {
            Self::load_windows()
        }
        #[cfg(not(windows))]
        {
            Self::default()
        }
    }

    /// Whether DWM can composite the acrylic system backdrop behind the
    /// window. Requires Windows 11 22621+ and a transparent window surface.
    pub fn os_backdrop(&self, mode: GlassMode) -> bool {
        match mode {
            GlassMode::Never => false,
            GlassMode::Always => self.windows_build >= 22_621 && !self.high_contrast,
            GlassMode::FollowSystem => {
                self.windows_build >= 22_621 && self.system_transparency && !self.high_contrast
            }
        }
    }

    /// Whether glass fills must be replaced by opaque role colours.
    pub fn opaque(&self, mode: GlassMode) -> bool {
        self.high_contrast
            || mode == GlassMode::Never
            || (mode == GlassMode::FollowSystem && !self.system_transparency)
    }

    #[cfg(windows)]
    fn load_windows() -> Self {
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
        };
        use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
        };

        fn wide(text: &str) -> Vec<u16> {
            text.encode_utf16().chain(std::iter::once(0)).collect()
        }

        fn read_dword(root: *mut core::ffi::c_void, key: &str, value: &str) -> Option<u32> {
            let key = wide(key);
            let value = wide(value);
            let mut data = 0u32;
            let mut size = std::mem::size_of::<u32>() as u32;
            let status = unsafe {
                RegGetValueW(
                    root,
                    key.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_REG_DWORD,
                    std::ptr::null_mut(),
                    &mut data as *mut u32 as *mut core::ffi::c_void,
                    &mut size,
                )
            };
            (status == 0).then_some(data)
        }

        fn read_string(root: *mut core::ffi::c_void, key: &str, value: &str) -> Option<String> {
            let key = wide(key);
            let value = wide(value);
            let mut buffer = [0u16; 64];
            let mut size = (buffer.len() * 2) as u32;
            let status = unsafe {
                RegGetValueW(
                    root,
                    key.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    buffer.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            if status != 0 {
                return None;
            }
            let len = (size as usize / 2).saturating_sub(1);
            Some(String::from_utf16_lossy(&buffer[..len.min(buffer.len())]))
        }

        let personalize = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
        // Default to transparency on / light theme when the keys are absent.
        let system_transparency = read_dword(HKEY_CURRENT_USER, personalize, "EnableTransparency")
            .is_none_or(|value| value != 0);
        let light = read_dword(HKEY_CURRENT_USER, personalize, "AppsUseLightTheme")
            .is_none_or(|value| value != 0);
        let dark = !light;

        let mut contrast = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                0,
                &mut contrast as *mut HIGHCONTRASTW as *mut core::ffi::c_void,
                0,
            );
        }
        let high_contrast = contrast.dwFlags & HCF_HIGHCONTRASTON != 0;

        let mut animation = 1i32;
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                &mut animation as *mut i32 as *mut core::ffi::c_void,
                0,
            );
        }
        let reduced_motion = animation == 0;

        let build = read_string(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
        )
        .and_then(|text| text.trim().parse::<u32>().ok())
        .unwrap_or(0);

        Self {
            system_transparency,
            high_contrast,
            reduced_motion,
            dark,
            windows_build: build,
        }
    }
}

/// A CPU copy of the rendered label canvas. Kept next to the egui texture so
/// frost passes never have to read back the GPU surface.
pub struct CanvasData {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    /// Bumped on every rebuild; frost textures are cached per epoch.
    pub epoch: u64,
}

/// One blurred copy of the whole canvas, enough for every overlay rectangle.
#[derive(Default)]
pub struct FrostCache {
    epoch: u64,
    texture: Option<egui::TextureHandle>,
}

impl FrostCache {
    /// Returns a blurred texture for `canvas`, rebuilding only when the canvas
    /// picture changed. The texture is the full page; callers draw it clipped
    /// to their surface and mapped onto the page rect.
    pub fn texture(&mut self, ctx: &egui::Context, canvas: &CanvasData) -> Option<egui::TextureId> {
        if let Some(texture) = &self.texture
            && self.epoch == canvas.epoch
        {
            return Some(texture.id());
        }
        let (width, height) = (canvas.width, canvas.height);
        if width < 8 || height < 8 || canvas.pixels.len() < width * height * 4 {
            return None;
        }
        // 4x downsample, then three box passes => a cheap gaussian-like frost.
        let factor = 4;
        let small_w = width.div_ceil(factor);
        let small_h = height.div_ceil(factor);
        let mut small = vec![0u8; small_w * small_h * 4];
        for y in 0..small_h {
            for x in 0..small_w {
                let mut sum = [0u32; 4];
                let mut count = 0u32;
                for sy in 0..factor {
                    let py = y * factor + sy;
                    if py >= height {
                        break;
                    }
                    for sx in 0..factor {
                        let px = x * factor + sx;
                        if px >= width {
                            break;
                        }
                        let index = (py * width + px) * 4;
                        for (channel, total) in sum.iter_mut().enumerate() {
                            *total += canvas.pixels[index + channel] as u32;
                        }
                        count += 1;
                    }
                }
                let index = (y * small_w + x) * 4;
                for channel in 0..4 {
                    small[index + channel] = (sum[channel] / count.max(1)) as u8;
                }
            }
        }
        for _ in 0..3 {
            box_blur(&mut small, small_w, small_h, 3);
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([small_w, small_h], &small);
        self.texture = Some(ctx.load_texture("canvas-frost", image, egui::TextureOptions::LINEAR));
        self.epoch = canvas.epoch;
        self.texture.as_ref().map(|texture| texture.id())
    }
}

/// One separable box blur pass over RGB channels (alpha stays 255).
fn box_blur(pixels: &mut [u8], width: usize, height: usize, radius: usize) {
    let mut scratch = vec![0u8; pixels.len()];
    // Horizontal.
    for y in 0..height {
        for channel in 0..3 {
            let mut sum = 0u32;
            for x in 0..radius.min(width) {
                sum += pixels[(y * width + x) * 4 + channel] as u32;
            }
            for x in 0..width {
                let add = x + radius;
                if add < width {
                    sum += pixels[(y * width + add) * 4 + channel] as u32;
                }
                let remove = x as isize - radius as isize - 1;
                if remove >= 0 {
                    sum -= pixels[(y * width + remove as usize) * 4 + channel] as u32;
                }
                let count = (x + radius + 1).min(width) - (x.saturating_sub(radius));
                scratch[(y * width + x) * 4 + channel] = (sum / count.max(1) as u32) as u8;
            }
        }
    }
    // Vertical.
    for x in 0..width {
        for channel in 0..3 {
            let mut sum = 0u32;
            for y in 0..radius.min(height) {
                sum += scratch[(y * width + x) * 4 + channel] as u32;
            }
            for y in 0..height {
                let add = y + radius;
                if add < height {
                    sum += scratch[(add * width + x) * 4 + channel] as u32;
                }
                let remove = y as isize - radius as isize - 1;
                if remove >= 0 {
                    sum -= scratch[(remove as usize * width + x) * 4 + channel] as u32;
                }
                let count = (y + radius + 1).min(height) - (y.saturating_sub(radius));
                pixels[(y * width + x) * 4 + channel] = (sum / count.max(1) as u32) as u8;
            }
        }
    }
}

/// Applies the acrylic system backdrop to the app window once it exists.
///
/// eframe 0.38 keeps its `winit` window private, so the window is found by
/// title. The lookup runs on a short-lived helper thread: `run_native` creates
/// the window before the first frame, but taking a message-loop turn here
/// would deadlock, and polling is cheaper than a platform handle shim.
#[cfg(windows)]
pub fn spawn_backdrop_thread(dark: bool, backdrop: bool) {
    std::thread::spawn(move || {
        use windows_sys::Win32::Graphics::Dwm::{
            DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;

        const DWMSBT_TRANSIENTWINDOW: u32 = 3;
        let title: Vec<u16> = "LabelForge\0".encode_utf16().collect();
        for _ in 0..200 {
            let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
            if !hwnd.is_null() {
                unsafe {
                    if backdrop {
                        let mode = DWMSBT_TRANSIENTWINDOW;
                        let _ = DwmSetWindowAttribute(
                            hwnd,
                            DWMWA_SYSTEMBACKDROP_TYPE as u32,
                            &mode as *const _ as *const core::ffi::c_void,
                            std::mem::size_of::<u32>() as u32,
                        );
                    }
                    let flag = i32::from(dark);
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                        &flag as *const _ as *const core::ffi::c_void,
                        std::mem::size_of::<i32>() as u32,
                    );
                }
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
}

#[cfg(not(windows))]
pub fn spawn_backdrop_thread(_dark: bool, _backdrop: bool) {}
