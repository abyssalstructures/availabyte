use availabyte_core::{FileCategory, ThemeMode};
use gpui::{Hsla, Rgba, rgb, rgba};

#[derive(Clone, Copy)]
pub struct ThemePalette {
    pub light_factor: f32,
    pub canvas: Rgba,
    pub sidebar: Rgba,
    pub card: Rgba,
    pub card_alt: Rgba,
    pub hover: Rgba,
    pub active_item: Rgba,
    pub border: Rgba,
    pub border_subtle: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    pub danger: Rgba,
    pub danger_soft: Rgba,
    pub success: Rgba,
    pub success_soft: Rgba,
    pub warning: Rgba,
    pub warning_soft: Rgba,
    pub primary_btn_bg: Rgba,
    pub primary_btn_hover_bg: Rgba,
    pub primary_btn_border: Rgba,
    pub primary_btn_fg: Rgba,
}

impl ThemePalette {
    pub fn dark() -> Self {
        Self {
            light_factor: 0.0,
            canvas: rgb(0x0C0E13),
            sidebar: rgb(0x11141B),
            card: rgb(0x151923),
            card_alt: rgb(0x1B202C),
            hover: rgb(0x1F2533),
            active_item: rgb(0x232B3E),
            border: rgb(0x242A38),
            border_subtle: rgb(0x1C212D),
            text_primary: rgb(0xF3F4F6),
            text_secondary: rgb(0x9CA3AF),
            text_muted: rgb(0x6B7280),
            accent: rgb(0x4F8BFF),
            accent_soft: rgba(0x4F8BFF26),
            danger: rgb(0xF26D6D),
            danger_soft: rgba(0xF26D6D24),
            success: rgb(0x34D399),
            success_soft: rgba(0x34D39924),
            warning: rgb(0xF5B74F),
            warning_soft: rgba(0xF5B74F24),
            primary_btn_bg: rgba(0x4F8BFF29),
            primary_btn_hover_bg: rgba(0x4F8BFF40),
            primary_btn_border: rgba(0x4F8BFF6B),
            primary_btn_fg: rgb(0x7AA8FF),
        }
    }

    pub fn light() -> Self {
        Self {
            light_factor: 1.0,
            canvas: rgb(0xF6F7F9),
            sidebar: rgb(0xF9FAFB),
            card: rgb(0xFFFFFF),
            card_alt: rgb(0xF3F4F6),
            hover: rgb(0xF1F5F9),
            active_item: rgb(0xEEF2FF),
            border: rgb(0xE5E7EB),
            border_subtle: rgb(0xF0F1F4),
            text_primary: rgb(0x111827),
            text_secondary: rgb(0x4B5563),
            text_muted: rgb(0x6B7280),
            accent: rgb(0x3B82F6),
            accent_soft: rgba(0x3B82F61A),
            danger: rgb(0xEF4444),
            danger_soft: rgba(0xEF44441A),
            success: rgb(0x10B981),
            success_soft: rgba(0x10B9811A),
            warning: rgb(0xF59E0B),
            warning_soft: rgba(0xF59E0B1A),
            primary_btn_bg: rgba(0x3B82F61C),
            primary_btn_hover_bg: rgba(0x3B82F62E),
            primary_btn_border: rgba(0x3B82F65C),
            primary_btn_fg: rgb(0x2563EB),
        }
    }

    pub fn for_blend(light_factor: f32) -> Self {
        let t = light_factor.clamp(0.0, 1.0);
        if t <= 0.001 {
            return Self::dark();
        }
        if t >= 0.999 {
            return Self::light();
        }
        let d = Self::dark();
        let l = Self::light();
        Self {
            light_factor: t,
            canvas: lerp_rgba(d.canvas, l.canvas, t),
            sidebar: lerp_rgba(d.sidebar, l.sidebar, t),
            card: lerp_rgba(d.card, l.card, t),
            card_alt: lerp_rgba(d.card_alt, l.card_alt, t),
            hover: lerp_rgba(d.hover, l.hover, t),
            active_item: lerp_rgba(d.active_item, l.active_item, t),
            border: lerp_rgba(d.border, l.border, t),
            border_subtle: lerp_rgba(d.border_subtle, l.border_subtle, t),
            text_primary: lerp_rgba(d.text_primary, l.text_primary, t),
            text_secondary: lerp_rgba(d.text_secondary, l.text_secondary, t),
            text_muted: lerp_rgba(d.text_muted, l.text_muted, t),
            accent: lerp_rgba(d.accent, l.accent, t),
            accent_soft: lerp_rgba(d.accent_soft, l.accent_soft, t),
            danger: lerp_rgba(d.danger, l.danger, t),
            danger_soft: lerp_rgba(d.danger_soft, l.danger_soft, t),
            success: lerp_rgba(d.success, l.success, t),
            success_soft: lerp_rgba(d.success_soft, l.success_soft, t),
            warning: lerp_rgba(d.warning, l.warning, t),
            warning_soft: lerp_rgba(d.warning_soft, l.warning_soft, t),
            primary_btn_bg: lerp_rgba(d.primary_btn_bg, l.primary_btn_bg, t),
            primary_btn_hover_bg: lerp_rgba(d.primary_btn_hover_bg, l.primary_btn_hover_bg, t),
            primary_btn_border: lerp_rgba(d.primary_btn_border, l.primary_btn_border, t),
            primary_btn_fg: lerp_rgba(d.primary_btn_fg, l.primary_btn_fg, t),
        }
    }

    #[allow(dead_code)]
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::for_blend(0.0),
            ThemeMode::Light => Self::for_blend(1.0),
        }
    }

    pub fn category_color(&self, cat: FileCategory) -> Hsla {
        let dark = match cat {
            FileCategory::Apps => rgb(0x4F8BFF),
            FileCategory::Media => rgb(0xF2746B),
            FileCategory::Games => rgb(0x9D7BFF),
            FileCategory::Dev => rgb(0x34D399),
            FileCategory::Documents => rgb(0xF5B74F),
            FileCategory::Archives => rgb(0x38BDF8),
            FileCategory::System => rgb(0x7C8BA1),
            FileCategory::Other => rgb(0x5B6475),
        };
        let light = match cat {
            FileCategory::Apps => rgb(0x3B82F6),
            FileCategory::Media => rgb(0xF0655B),
            FileCategory::Games => rgb(0x8B5CF6),
            FileCategory::Dev => rgb(0x10B981),
            FileCategory::Documents => rgb(0xF59E0B),
            FileCategory::Archives => rgb(0x0EA5E9),
            FileCategory::System => rgb(0x64748B),
            FileCategory::Other => rgb(0x94A3B8),
        };
        lerp_rgba(dark, light, self.light_factor).into()
    }
}

pub fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}
