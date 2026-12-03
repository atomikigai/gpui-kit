use gpui_component_story::{Gallery, create_new_window_with_size, init};
use gpui_kit::assets::AllAssets;
use gpui_kit::{px, size};

fn main() {
    let app = gpui_kit::application().with_assets(AllAssets);

    // Parse `cargo run -- <story_name>`
    let name = std::env::args().nth(1);
    // `GPUI_STORY_WINDOW_SIZE=1600x1100` opens the window at that size, as the
    // E2E cases do so every story fits on their display.
    let window_size = std::env::var("GPUI_STORY_WINDOW_SIZE")
        .ok()
        .and_then(|value| {
            let (width, height) = value.split_once('x')?;
            Some(size(
                px(width.trim().parse().ok()?),
                px(height.trim().parse().ok()?),
            ))
        });

    app.run(move |cx| {
        init(cx);
        // Required for system notifications on Windows; macOS only shows them
        // when running from a bundled .app.
        cx.set_app_identity("com.longbridge.gpui-component.story", "GPUI Component");
        cx.activate(true);

        create_new_window_with_size(
            "GPUI Component",
            window_size,
            move |window, cx| Gallery::view(name.as_deref(), window, cx),
            cx,
        );
    });
}
