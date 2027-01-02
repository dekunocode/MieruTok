use gpui::{Hsla, rgb, rgba};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bg: Hsla,
    pub bar_bg: Hsla,
    pub card_bg: Hsla,
    pub card_elevated: Hsla,
    pub card_hover: Hsla,
    pub input_bg: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub accent_border: Hsla,
    pub accent_text: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub success: Hsla,
    pub success_bg: Hsla,
    pub warning: Hsla,
    pub warning_bg: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
    pub purple: Hsla,
    pub purple_bg: Hsla,
    pub overlay_bg: Hsla,
    pub track_bg: Hsla,
}

impl Theme {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn dark() -> Self {
        Self {
            bg: rgb(0x0d1117).into(),
            bar_bg: rgb(0x161b22).into(),
            card_bg: rgb(0x161b22).into(),
            card_elevated: rgb(0x1f2633).into(),
            card_hover: rgb(0x283142).into(),
            input_bg: rgb(0x0d1117).into(),
            border: rgb(0x30363d).into(),
            border_subtle: rgb(0x242b36).into(),
            accent: rgb(0x38bdf8).into(),
            accent_soft: rgba(0x38bdf824).into(),
            accent_border: rgba(0x38bdf888).into(),
            accent_text: rgb(0x07131d).into(),
            text_primary: rgb(0xe6edf3).into(),
            text_secondary: rgb(0xc9d1d9).into(),
            text_muted: rgb(0x8b949e).into(),
            success: rgb(0x3fb950).into(),
            success_bg: rgba(0x3fb95026).into(),
            warning: rgb(0xf0883e).into(),
            warning_bg: rgba(0xf0883e26).into(),
            danger: rgb(0xf85149).into(),
            danger_bg: rgba(0xf8514926).into(),
            purple: rgb(0xa371f7).into(),
            purple_bg: rgba(0xa371f726).into(),
            overlay_bg: rgba(0x05080ecc).into(),
            track_bg: rgb(0x21262d).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            bg: rgb(0xf4f6f9).into(),
            bar_bg: rgb(0xffffff).into(),
            card_bg: rgb(0xffffff).into(),
            card_elevated: rgb(0xeef2f7).into(),
            card_hover: rgb(0xe2e8f0).into(),
            input_bg: rgb(0xf8fafc).into(),
            border: rgb(0xd0d7de).into(),
            border_subtle: rgb(0xe2e8f0).into(),
            accent: rgb(0x0284c7).into(),
            accent_soft: rgba(0x0284c71a).into(),
            accent_border: rgba(0x0284c780).into(),
            accent_text: rgb(0xffffff).into(),
            text_primary: rgb(0x0f172a).into(),
            text_secondary: rgb(0x334155).into(),
            text_muted: rgb(0x64748b).into(),
            success: rgb(0x1a7f37).into(),
            success_bg: rgba(0x1a7f371c).into(),
            warning: rgb(0xc2410c).into(),
            warning_bg: rgba(0xc2410c1c).into(),
            danger: rgb(0xcf222e).into(),
            danger_bg: rgba(0xcf222e1c).into(),
            purple: rgb(0x7c3aed).into(),
            purple_bg: rgba(0x7c3aed1c).into(),
            overlay_bg: rgba(0x0f172a8c).into(),
            track_bg: rgb(0xe2e8f0).into(),
        }
    }
}
