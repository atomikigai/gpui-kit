//! The vector paths in GPUI-C++'s Forma example, rasterized once by GPUI.
use std::{fmt::Write, sync::Arc};

use gpui_kit::{App, RenderImage};

pub fn logo(cx: &App) -> Arc<RenderImage> {
    cx.svg_renderer()
        .render_single_frame(
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="36" height="36">
            <path fill="#5742eb" d="M2 31V13l8 -8v18z M12 31V13l8 -8v18z M22 31V13l8 -8v18z"/>
            </svg>"##,
            1.,
        )
        .expect("the embedded Forma logo is valid SVG")
}

pub fn ribbons(cx: &App) -> Arc<RenderImage> {
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="514" height="212"
            viewBox="0 0 460 188" preserveAspectRatio="none">
        <defs>
          <linearGradient id="sky" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="425" y2="172">
            <stop stop-color="#381fbd"/><stop offset=".58" stop-color="#6e4aff"/><stop offset="1" stop-color="#bdb0ff"/>
          </linearGradient>
          <linearGradient id="sun" gradientUnits="userSpaceOnUse" x1="300" y1="28" x2="350" y2="145">
            <stop stop-color="#ffe370"/><stop offset=".52" stop-color="#ff8c59"/><stop offset="1" stop-color="#ff4f85"/>
          </linearGradient>
        </defs>
        <rect width="460" height="188" fill="url(#sky)"/>
        <g fill="none" stroke-width="1.35" stroke="#f2e6ff" stroke-opacity=".68">"##,
    );
    for i in 0..96 {
        let t = f64::from(i) / 95.;
        write!(
            svg,
            r#"<path d="M-10 {}C103 {} {} {} {} 205"/>"#,
            140 + i,
            167. - 220. * t,
            152. + 90. * t,
            -140. + 420. * t,
            335. + 140. * t
        )
        .expect("writing to a String cannot fail");
    }
    svg.push_str(
        r##"</g><circle cx="332" cy="88" r="61" fill="url(#sun)"/>
        <g fill="none" stroke-width="1.35" stroke="#210f8f" stroke-opacity=".88">"##,
    );
    for i in 0..80 {
        write!(
            svg,
            r#"<path d="M{} 210C190 {} 410 {} 475 {}"/>"#,
            62 + i,
            218. - f64::from(i) * 1.8,
            222. - f64::from(i) * 1.5,
            38 - i
        )
        .expect("writing to a String cannot fail");
    }
    svg.push_str("</g></svg>");
    cx.svg_renderer()
        .render_single_frame(svg.as_bytes(), 1.)
        .expect("the generated Forma artwork is valid SVG")
}
