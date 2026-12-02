//! Fidelity check: renders an HTML mail with `gpui-kit-html`, compares it with a
//! reference PNG of the same HTML from Chrome, and writes both side by side.
//!
//! Usage: fidelity <mail.html> <reference.png> <out-dir> [width]
//! `scripts/fidelity.sh` produces the reference and runs this.

use std::path::Path;

use gpui_kit_html::{MAIL_DEFAULTS, RemoteImages, Renderer};
use image::{Rgba, RgbaImage};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--print-defaults") {
        print!("{}", MAIL_DEFAULTS);
        return;
    }
    let (html, reference, out) = (&args[1], &args[2], Path::new(&args[3]));
    let width: u32 = args.get(4).and_then(|w| w.parse().ok()).unwrap_or(860);
    let html = std::fs::read_to_string(html).expect("read html");
    let mut renderer = Renderer::new();
    let started = std::time::Instant::now();
    // Remote images load, as after «Mostrar imágenes» and as in the reference.
    let mut load = |url: &str| -> Option<Vec<u8>> {
        if !url.split_once(':').is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
        }) {
            return None;
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(10)))
            .build()
            .into();
        let mut response = agent.get(url).call().ok()?;
        response
            .body_mut()
            .with_config()
            .limit(8 << 20)
            .read_to_vec()
            .ok()
    };
    let doc = renderer.layout(&html, width, RemoteImages::Allowed, &mut load);
    let layout_ms = started.elapsed().as_secs_f64() * 1000.;
    let mut strips = Vec::new();
    renderer.paint(&doc, 1., |top, strip| strips.push((top, strip)));
    let total_ms = started.elapsed().as_secs_f64() * 1000.;
    let mut ours = RgbaImage::new(width, doc.height().max(1));
    for (top, strip) in strips {
        let width = strip.width();
        for (i, px) in strip.into_bgra().chunks_exact(4).enumerate() {
            let (x, y) = (i as u32 % width, top + i as u32 / width);
            ours.put_pixel(x, y, Rgba([px[2], px[1], px[0], 255]));
        }
    }
    let reference = image::open(reference).expect("read reference").to_rgba8();
    // Compare both over the taller of the two; what one lacks counts as white.
    let white = Rgba([255, 255, 255, 255]);
    // The reference is exactly as tall as Chrome's document (scripts/fidelity.sh).
    let reference_height = reference.height();
    let height = ours.height().max(reference_height);
    let mut differing = 0u64;
    for y in 0..height {
        for x in 0..width.min(reference.width()) {
            let a = if y < ours.height() {
                *ours.get_pixel(x, y)
            } else {
                white
            };
            let b = if y < reference_height {
                *reference.get_pixel(x, y)
            } else {
                white
            };
            let delta: i32 = (0..3).map(|c| (a[c] as i32 - b[c] as i32).abs()).sum();
            if delta > 60 {
                differing += 1;
            }
        }
    }
    let total = (height as u64 * width as u64).max(1);
    let side = {
        let h = ours.height().max(reference_height).min(6000);
        let mut side = RgbaImage::from_pixel(width * 2 + 16, h, Rgba([200, 60, 60, 255]));
        let cropped =
            image::imageops::crop_imm(&reference, 0, 0, reference.width(), reference_height)
                .to_image();
        image::imageops::replace(&mut side, &cropped, 0, 0);
        image::imageops::replace(&mut side, &ours, (width + 16) as i64, 0);
        side
    };
    std::fs::create_dir_all(out).expect("out dir");
    ours.save(out.join("ours.png")).expect("save ours");
    side.save(out.join("side.png")).expect("save side");
    println!(
        "diff {:.2}% · alto nuestro {} · referencia {} · layout {:.0} ms · total {:.2} ms · imágenes bloqueadas {}",
        differing as f64 * 100. / total as f64,
        doc.height(),
        reference_height,
        layout_ms,
        total_ms,
        doc.blocked_images()
    );
}
