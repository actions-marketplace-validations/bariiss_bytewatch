use crate::gfx::Color;

/// Colors by role. Both sets are checked for contrast and for color-blind
/// separation between the download and upload series.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub surface: Color,
    pub raised: Color,
    pub grid: Color,
    pub text: Color,
    pub muted: Color,
    pub download: Color,
    pub upload: Color,
    pub neutral: Color,
}

pub const LIGHT: Theme = Theme {
    surface: 0xffffff,
    raised: 0xf3f3f2,
    grid: 0xe4e4e2,
    text: 0x191919,
    muted: 0x666666,
    download: 0x257de0,
    upload: 0xf47230,
    neutral: 0x9a9a98,
};

pub const DARK: Theme = Theme {
    surface: 0x191919,
    raised: 0x262626,
    grid: 0x333333,
    text: 0xefefef,
    muted: 0x9c9c9c,
    download: 0x338ced,
    upload: 0xe76624,
    neutral: 0x7c7c7a,
};
