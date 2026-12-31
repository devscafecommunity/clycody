//! Themes shipped with clycody (the JSON files double as examples).

/// `(id, JSON)` of every built-in theme.
pub(crate) const THEMES: &[(&str, &str)] = &[
    (
        "colorblind-achromatopsia",
        include_str!("../themes/colorblind-achromatopsia.json"),
    ),
    (
        "colorblind-deuteranomaly",
        include_str!("../themes/colorblind-deuteranomaly.json"),
    ),
    (
        "colorblind-deuteranopia",
        include_str!("../themes/colorblind-deuteranopia.json"),
    ),
    (
        "colorblind-monochromacy",
        include_str!("../themes/colorblind-monochromacy.json"),
    ),
    (
        "colorblind-protanomaly",
        include_str!("../themes/colorblind-protanomaly.json"),
    ),
    (
        "colorblind-protanopia",
        include_str!("../themes/colorblind-protanopia.json"),
    ),
    (
        "colorblind-tritanomaly",
        include_str!("../themes/colorblind-tritanomaly.json"),
    ),
    (
        "colorblind-tritanopia",
        include_str!("../themes/colorblind-tritanopia.json"),
    ),
    ("cyberpunk", include_str!("../themes/cyberpunk.json")),
    ("dark", include_str!("../themes/dark.json")),
    ("dracula", include_str!("../themes/dracula.json")),
    ("flashbang", include_str!("../themes/flashbang.json")),
    ("hacking", include_str!("../themes/hacking.json")),
    ("light", include_str!("../themes/light.json")),
    ("midnight", include_str!("../themes/midnight.json")),
    ("nightsqueeze", include_str!("../themes/nightsqueeze.json")),
    ("prismarine", include_str!("../themes/prismarine.json")),
];

/// Icons inherited by every theme.
pub(crate) const ICONS: &str = include_str!("../themes/base/icons.json");
