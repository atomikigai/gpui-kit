#![cfg(any(target_os = "linux", target_os = "freebsd"))]

use std::time::Instant;

use gpui::{FontRun, GlyphId, PlatformTextSystem as _, px};
use gpui_wgpu::CosmicTextSystem;

#[test]
fn lazy_system_fonts_start_fast_and_resolve_families_and_fallbacks_on_demand() {
    let start = Instant::now();
    let text_system = CosmicTextSystem::new("IBM Plex Sans");
    let init_elapsed = start.elapsed();
    assert!(
        init_elapsed.as_millis() < 100,
        "lazy CosmicTextSystem::new should not scan system fonts eagerly (took {init_elapsed:?})"
    );

    let names = text_system.all_font_names();
    assert!(
        !names.is_empty(),
        "all_font_names should return installed system font families via fontconfig"
    );

    // Pick a common installed Latin sans-serif family.
    let family = ["Noto Sans", "DejaVu Sans", "Liberation Sans", "Ubuntu"]
        .into_iter()
        .find(|candidate| names.iter().any(|name| name == candidate))
        .unwrap_or_else(|| names[0].as_str());

    let primary_id = text_system
        .font_id(&gpui::font(family.to_owned()))
        .expect("requested installed family should load lazily");

    // Shape Latin + symbol + emoji + CJK to exercise on-demand fallback loading by codepoint.
    let sample = "Hello ✓ 🚀 日本語";
    let layout = text_system.layout_line(
        sample,
        px(14.),
        &[FontRun {
            len: sample.len(),
            font_id: primary_id,
        }],
    );

    assert!(
        !layout.runs.is_empty(),
        "layout_line should produce shaped runs"
    );
    assert!(
        f32::from(layout.width) > 0.0,
        "layout_line should produce positive advance width"
    );
    let missing: Vec<_> = layout
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter())
        .filter(|glyph| glyph.id == GlyphId(0))
        .map(|glyph| (glyph.index, sample[glyph.index..].chars().next()))
        .collect();
    assert!(
        missing.is_empty(),
        "lazy fallback should resolve symbols, emoji, and CJK without .notdef glyphs: {missing:?}"
    );
}
