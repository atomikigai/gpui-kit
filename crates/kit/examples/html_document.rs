//! Native exercise for opening one message while another loads remote images.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use gpui_kit::component::{ActiveTheme as _, button::Button, h_flex, v_flex};
use gpui_kit::html::{HtmlDocument, HtmlDocumentEvent, RemoteImages};
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq)]
enum ImageStatus {
    Blocked,
    Loading,
    Loaded,
    Hiding,
}

struct Messages {
    first: Entity<HtmlDocument>,
    second: Option<Entity<HtmlDocument>>,
    images: ImageStatus,
    second_opened: Option<Instant>,
    second_status: &'static str,
}

impl Messages {
    fn new(url: &str, cx: &mut Context<Self>) -> Self {
        let agent = ureq::Agent::new_with_defaults();
        let first = cx.new(|cx| {
            HtmlDocument::new(
                format!("<h1>Order confirmation</h1><img src='{url}' alt='Product image'>"),
                cx,
            )
            .with_label("Order confirmation")
            .with_image_source(move |url| {
                agent
                    .get(url)
                    .call()
                    .ok()?
                    .body_mut()
                    .read_to_vec()
                    .ok()
            })
        });
        cx.subscribe(&first, |this, first, event, cx| {
            if matches!(event, HtmlDocumentEvent::Rendered) {
                this.images = if first.read(cx).blocked_images() == 0 {
                    ImageStatus::Loaded
                } else {
                    ImageStatus::Blocked
                };
                cx.notify();
            }
        })
        .detach();
        Self {
            first,
            second: None,
            images: ImageStatus::Hiding,
            second_opened: None,
            second_status: "",
        }
    }

    fn toggle_images(&mut self, cx: &mut Context<Self>) {
        let policy = match self.images {
            ImageStatus::Blocked => {
                self.images = ImageStatus::Loading;
                RemoteImages::Allowed
            }
            ImageStatus::Loaded | ImageStatus::Loading => {
                self.images = ImageStatus::Hiding;
                RemoteImages::Blocked
            }
            ImageStatus::Hiding => return,
        };
        self.first
            .update(cx, |document, cx| document.set_remote_images(policy, cx));
        if policy == RemoteImages::Blocked && self.first.read(cx).is_rendered() {
            self.images = ImageStatus::Loaded;
        }
        cx.notify();
    }

    fn open_second(&mut self, cx: &mut Context<Self>) {
        let second = cx.new(|cx| {
            HtmlDocument::new("<h1>Delivery update</h1><p>Your order has shipped.</p>", cx)
                .with_label("Delivery update")
        });
        self.second_opened = Some(Instant::now());
        self.second_status = "Opening delivery update…";
        cx.subscribe(&second, |this, _, event, cx| {
            if matches!(event, HtmlDocumentEvent::Rendered)
                && let Some(opened) = this.second_opened.take()
            {
                let milliseconds = opened.elapsed().as_secs_f64() * 1000.;
                println!("PERF_METRIC second_message_ms={milliseconds:.3}");
                this.second_status = if this.images == ImageStatus::Loading {
                    "Delivery update ready while image loads"
                } else {
                    "Delivery update ready"
                };
                cx.notify();
            }
        })
        .detach();
        self.second = Some(second);
        cx.notify();
    }
}

impl Render for Messages {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (image_status, image_command) = match self.images {
            ImageStatus::Blocked => ("Remote image blocked", "Load image"),
            ImageStatus::Loading => ("Loading remote image…", "Block image"),
            ImageStatus::Loaded => ("Remote image loaded", "Block image"),
            ImageStatus::Hiding => ("Opening order confirmation…", "Load image"),
        };
        v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        Button::new("toggle-image")
                            .label(image_command)
                            .disabled(self.images == ImageStatus::Hiding)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_images(cx))),
                    )
                    .child(
                        Button::new("open-update")
                            .label("Open delivery update")
                            .disabled(self.second.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.open_second(cx))),
                    ),
            )
            .child(image_status)
            .child(self.first.clone())
            .when_some(self.second.as_ref(), |view, second| {
                view.child(self.second_status).child(second.clone())
            })
    }
}

fn serve_slow_image() -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/product.svg", listener.local_addr()?);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
            let mut request = [0; 4096];
            if stream.read(&mut request).is_err() {
                continue;
            }
            std::thread::sleep(Duration::from_secs(2));
            let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='48' height='32'><rect width='48' height='32' fill='steelblue'/></svg>";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{svg}",
                svg.len()
            )
            .ok();
        }
    });
    Ok(url)
}

fn main() {
    let url = serve_slow_image().expect("serve product image on loopback");
    application().run(move |cx| {
        init(cx);
        let (window, _) = open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("HTML Documents".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            cx,
            |_, cx| cx.new(|cx| Messages::new(&url, cx)),
        )
        .expect("open message window");
        window.update(cx, |_, window, _| window.activate_window()).ok();
    });
}
