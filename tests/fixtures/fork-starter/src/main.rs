use gpui_kit::component::{ActiveTheme as _, button::Button, v_flex};
use gpui_kit::*;

actions!(starter, [Increment, Quit]);

struct Counter {
    count: u32,
}

impl Counter {
    fn increment(&mut self, cx: &mut Context<Self>) {
        self.count += 1;
        cx.notify();
    }
}

impl Render for Counter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context("Counter")
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &Increment, _, cx| this.increment(cx)))
            .child(format!("Count: {}", self.count))
            .child(
                Button::new("increment")
                    .label("Increment")
                    .on_click(cx.listener(|this, _, _, cx| this.increment(cx))),
            )
    }
}

fn main() {
    application().run(|cx| {
        init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([
            KeyBinding::new("secondary-k", Increment, Some("Counter")),
            KeyBinding::new("secondary-q", Quit, None),
        ]);

        let (window, _) = open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("GPUI Kit Starter".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            cx,
            |_, cx| cx.new(|_| Counter { count: 0 }),
        )
        .expect("open counter window");
        window.update(cx, |_, window, _| window.activate_window()).ok();
    });
}
