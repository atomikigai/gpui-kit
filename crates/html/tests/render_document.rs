use std::io::Cursor;

use gpui_kit_html::{RemoteImages, Renderer};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

#[test]
fn renders_email_with_local_images_remote_consent_and_hidpi() {
    let html = r#"<!doctype html>
        <style>td { background: #2468ac } .banner { background-image: url(//example.test/background.png) }</style>
        <div class="banner">Resumen</div>
        <table cellpadding="8" cellspacing="0" border>
            <tr><td>Banco General</td><td>6,75 %</td></tr>
        </table>
        <img width="40" height="40" src="cid:chart">
        <img width="40" height="40" src="HTTPS://example.test/pixel.png">
        <script>document.write('invisible')</script>
    "#;
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, Rgba([255, 0, 255, 255])))
        .write_to(&mut png, ImageFormat::Png)
        .expect("encode the inline chart");

    let mut sources = Vec::new();
    let mut loader = |uri: &str| {
        sources.push(uri.to_owned());
        Some(png.get_ref().clone())
    };
    let mut renderer = Renderer::new();
    let document = renderer.layout(html, 360, RemoteImages::Blocked, &mut loader);
    assert_eq!(document.blocked_images(), 2);
    assert!(document.text().contains("Banco General"));
    assert!(document.text().contains("6,75 %"));
    assert!(!document.text().contains("invisible"));

    let mut rows = 0;
    let mut chart = false;
    let mut cell = false;
    let mut border = false;
    renderer.paint(&document, 2., |top, strip| {
        assert_eq!(strip.width(), 720);
        assert_eq!(top, rows);
        rows += strip.height();
        let bgra = strip.into_bgra();
        for px in bgra.chunks_exact(4) {
            chart |= px == [255, 0, 255, 255];
            cell |= px == [0xac, 0x68, 0x24, 255];
            border |= px == [128, 128, 128, 255];
        }
    });
    assert_eq!(rows, 2 * document.height());
    assert!(chart && cell && border);

    let allowed = renderer.layout(html, 360, RemoteImages::Allowed, &mut loader);
    assert_eq!(allowed.blocked_images(), 0);
    assert_eq!(
        sources,
        [
            "cid:chart",
            "cid:chart",
            "HTTPS://example.test/pixel.png",
            "https://example.test/background.png",
        ]
    );
}

#[test]
fn paints_table_row_layers_through_the_cells() {
    let html = r##"
        <!doctype html>
        <style>
            table { background: #ff0000; border-spacing: 4px; }
            tbody { background: #00ff00; }
            td { width: 20px; height: 20px; padding: 0; }
        </style>
        <table>
            <tbody>
                <tr bgcolor="#0000ff">
                    <td rowspan="2"></td><td style="background: #ffff00"></td>
                </tr>
                <tr><td></td></tr>
            </tbody>
        </table>
    "##;
    let mut renderer = Renderer::new();
    let document = renderer.layout(html, 100, RemoteImages::Blocked, &mut |_| None);
    let mut pixels = Vec::new();
    renderer.paint(&document, 1., |_, strip| {
        pixels.extend(strip.into_bgra());
    });
    let pixel = |x: usize, y: usize| {
        let offset = (y * document.width() as usize + x) * 4;
        &pixels[offset..offset + 4]
    };

    assert_eq!(pixel(10, 10), [255, 0, 0, 255], "row bgcolor");
    assert_eq!(pixel(10, 34), [255, 0, 0, 255], "originating row spans");
    assert_eq!(pixel(34, 10), [0, 255, 255, 255], "cell above row");
    assert_eq!(pixel(34, 34), [0, 255, 0, 255], "group below the cell");
    assert_eq!(pixel(26, 10), [0, 0, 255, 255], "gap shows table");
}

#[test]
fn lays_out_nested_tables_with_legacy_alignment_and_floats() {
    let html = r##"
        <!doctype html>
        <style>
            table { border-spacing: 0; }
            td { padding: 0; }
            .column { display: inline; width: 60px; }
            .column td, .button td { height: 16px; }
            .button { width: 60px; background: #0000ff; }
        </style>
        <table width="160">
            <tr><td align="center"><table class="button"><tr><td></td></tr></table></td></tr>
            <tr><td style="text-align: center"><table class="button"><tr><td></td></tr></table></td></tr>
            <tr><td>
                <table class="column" align="left" bgcolor="#00ff00"><tr><td></td></tr></table>
                <table class="column" align="right" bgcolor="#ff0000"><tr><td></td></tr></table>
            </td></tr>
        </table>
    "##;
    let mut renderer = Renderer::new();
    let document = renderer.layout(html, 160, RemoteImages::Blocked, &mut |_| None);
    renderer.paint(&document, 1., |_, strip| {
        let pixels = strip.into_bgra();
        let pixel = |x: usize, y: usize| {
            let offset = (y * document.width() as usize + x) * 4;
            &pixels[offset..offset + 4]
        };
        let white = [255, 255, 255, 255];
        assert_eq!(pixel(30, 8), white, "HTML align centers the table");
        assert_eq!(pixel(80, 8), [255, 0, 0, 255]);
        assert_eq!(pixel(30, 24), [255, 0, 0, 255], "CSS only aligns text");
        assert_eq!(pixel(80, 24), white);
        assert_eq!(pixel(30, 40), [0, 255, 0, 255], "left column");
        assert_eq!(pixel(80, 40), white);
        assert_eq!(
            pixel(130, 40),
            [0, 0, 255, 255],
            "right column on the same row"
        );
    });
}
