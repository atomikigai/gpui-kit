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

#[test]
#[ignore]
fn bench_layout_line_scenarios() {
    let text_system = CosmicTextSystem::new("IBM Plex Sans");
    let names = text_system.all_font_names();
    let family = ["Noto Sans", "DejaVu Sans", "Liberation Sans", "Ubuntu"]
        .into_iter()
        .find(|candidate| names.iter().any(|name| name == candidate))
        .unwrap_or_else(|| names[0].as_str());
    let font_id = text_system.font_id(&gpui::font(family.to_owned())).unwrap();

    let short = "DataTable · 2,000 rows";
    let medium = "fn compute_run_spans(text: &str, run_offset: usize, primary: FontId) -> SmallVec<[RunSpan; 4]>";
    let long = medium.repeat(20);
    let unicode = "Hello ✓ 🚀 日本語 — café";
    let bidi = "Hello שלום world 123";

    let cases: &[(&str, &str, usize)] = &[
        ("short_ui_24B", short, 2000),
        ("medium_code_94B", medium, 1000),
        ("long_code_1880B", &long, 150),
        ("unicode_fallback", unicode, 500),
        ("mixed_bidi", bidi, 1000),
    ];

    for &(label, text, iters) in cases {
        let runs = [FontRun {
            len: text.len(),
            font_id,
        }];
        // Warmup
        for _ in 0..10 {
            std::hint::black_box(text_system.layout_line(text, px(14.), &runs));
        }
        let start = Instant::now();
        for _ in 0..iters {
            std::hint::black_box(text_system.layout_line(text, px(14.), &runs));
        }
        let elapsed = start.elapsed();
        let per_call_us = elapsed.as_secs_f64() * 1e6 / iters as f64;
        eprintln!("{label:20} {per_call_us:8.2} us/call ({iters} iters)");
    }
}
