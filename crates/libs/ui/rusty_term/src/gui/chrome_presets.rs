//! Chrome legibility over this crate's own themes: the presets and the user
//! theme-file schema. The floors and colours live in `rusty_render::chrome`;
//! the presets and the theme-file parser live here.

use rusty_render::chrome::{Chrome, Marks, legibility_problems};

use crate::config::{PRESETS, preset, theme_file};
use crate::core::Theme;

fn assert_legible(theme: &Theme, name: &str) {
    assert_eq!(legibility_problems(theme), Vec::<String>::new(), "{name}");
}

#[test]
fn chrome_is_legible_on_every_preset() {
    for name in PRESETS {
        assert_legible(&preset(name).expect("a preset"), name);
    }
}

/// D35 over user theme files: the schema's extremes (all-black, all-white,
/// a lone bright accent on a dark and a light ground) keep chrome legible.
#[test]
fn chrome_is_legible_for_user_theme_files() {
    for (name, bg, cursor) in [
        ("black", "#000000", "#000000"),
        ("white", "#ffffff", "#ffffff"),
        ("neon-dark", "#101010", "#ff00ff"),
        ("neon-light", "#f0f0f0", "#ffff00"),
        ("mid", "#808080", "#808080"),
    ] {
        let text = format!("[colors]\nbackground = \"{bg}\"\ncursor = \"{cursor}\"\n");
        assert_legible(&theme_file::parse_file(&text).expect("a valid file"), name);
    }
}

/// Gutter marks stay pack tokens on the padding of every preset.
#[test]
fn gutter_marks_are_pack_tokens_on_every_preset() {
    let tokens: Vec<u32> = [0x000000, 0xFFFFFF]
        .into_iter()
        .flat_map(|bg| {
            let c = Chrome::from_theme(&Theme {
                bg,
                ..Theme::default()
            });
            [c.success, c.failure]
        })
        .collect();
    for name in PRESETS {
        let theme = preset(name).expect("a preset");
        let m = Marks::on(theme.bg, theme.cursor, &Chrome::from_theme(&theme));
        assert!(
            tokens.contains(&m.success) && tokens.contains(&m.failure),
            "{name}: pack tokens"
        );
    }
}
