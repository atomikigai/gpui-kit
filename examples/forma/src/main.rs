#![forbid(unsafe_code)]

mod artwork;

use std::sync::Arc;

use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    label::Label,
    *,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

// Use the reference's fixed light palette and physical dimensions at scale 1.
fn forma_theme(cx: &mut App) {
    Theme::change(ThemeMode::Light, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = "Adwaita Sans".into();
        theme.foreground = rgb(0x1b1b30).into();
        theme.muted_foreground = rgb(0x65657b).into();
        theme.background = rgb(0xffffff).into();
        theme.muted = rgb(0xf2f2fa).into();
        theme.primary = rgb(0x5643eb).into();
        theme.button_primary = theme.primary;
        theme.primary_foreground = theme.background;
        theme.button_primary_foreground = theme.background;
        theme.button_primary_hover = rgb(0x4835d7).into();
        theme.button_primary_active = rgb(0x36249c).into();
        theme.ring = theme.primary;
        theme.accent = rgb(0xefecff).into();
        theme.input = rgb(0xd8d9ed).into();
        theme.border = rgb(0xe6e5ef).into();
        theme.radius = px(10.);
        theme.radius_lg = px(22.);
    });
}

#[track_caller]
fn text(value: impl Into<SharedString>, size: f32, height: f32) -> Label {
    Label::new(value)
        .text_size(px(size))
        .line_height(px(height))
        .truncate()
}

#[track_caller]
fn bold(value: impl Into<SharedString>, size: f32, height: f32) -> Label {
    text(value, size, height)
        .font_family("Open Sans")
        .font_weight(FontWeight::BOLD)
}

fn panel(cx: &App) -> Div {
    v_flex()
        .h_full()
        .bg(cx.theme().background)
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().border)
}

struct Forma {
    name: Entity<InputState>,
    job: Entity<InputState>,
    show_job: bool,
    issued: bool,
    logo: Arc<RenderImage>,
    ribbons: Arc<RenderImage>,
    _subscriptions: [Subscription; 2],
}

impl Forma {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Ej. Ana Torres"));
        let job =
            cx.new(|cx| InputState::new(window, cx).placeholder("Ej. Diseñadora de producto"));
        let subscriptions = [&name, &job].map(|field| {
            cx.subscribe_in(field, window, |this, _, event, _, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.submit(cx),
                _ => {}
            })
        });
        Self {
            name,
            job,
            show_job: true,
            issued: false,
            logo: artwork::logo(cx),
            ribbons: artwork::ribbons(cx),
            _subscriptions: subscriptions,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.name.read(cx).value().trim().is_empty() {
            self.issued = true;
            cx.notify();
        }
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for field in [&self.name, &self.job] {
            field.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.show_job = true;
        self.issued = false;
        cx.notify();
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .h(px(80.))
            .flex_none()
            .px(px(38.))
            .gap(px(10.))
            .bg(cx.theme().background)
            .child(img(self.logo.clone()).size(px(36.)))
            .child(bold("Forma", 24., 30.))
            .child(text(" / ", 23., 28.).text_color(rgb(0xb5b5c6)))
            .child(text("Estudio de pases", 15., 19.).text_color(cx.theme().muted_foreground))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()),
            )
            .child(
                Button::new("reset")
                    .label("Restablecer")
                    .w(px(109.))
                    .h(px(38.))
                    .font_family("Open Sans")
                    .font_weight(FontWeight::BOLD)
                    .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))),
            )
            .child(
                Button::new("close")
                    .ghost()
                    .child(
                        div()
                            .text_size(px(23.))
                            .text_color(cx.theme().muted_foreground)
                            .child("×"),
                    )
                    .accessibility_label("Cerrar")
                    .tooltip("Cerrar")
                    .size(px(38.))
                    .rounded_full()
                    .bg(cx.theme().muted)
                    .on_click(|_, _, cx| cx.quit()),
            )
    }

    fn form(&self, valid: bool, cx: &Context<Self>) -> impl IntoElement {
        let field = |label: &'static str, state: &Entity<InputState>| {
            v_flex()
                .id(label)
                .gap(px(8.))
                .child(bold(label, 14., 18.))
                .child(
                    Input::new(state)
                        .aria_label(label)
                        .min_h(px(41.))
                        .px(px(13.))
                        .text_size(px(15.)),
                )
        };
        v_flex()
            .id("form")
            .role(Role::Group)
            .aria_label("Formulario")
            .size_full()
            .gap(px(12.))
            .child(bold("Datos del pase", 23., 29.))
            .child(
                text("Así aparecerás en el evento.", 15., 19.)
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().h(px(4.)))
            .child(field("Nombre completo", &self.name))
            .child(field("Cargo", &self.job))
            .child(
                Checkbox::new("show-job")
                    .label("Mostrar cargo")
                    .large()
                    .gap(px(12.))
                    .text_size(px(14.))
                    .checked(self.show_job)
                    .on_change(cx.listener(|this, checked, _, cx| {
                        this.show_job = *checked;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("create")
                    .primary()
                    .label("Crear pase")
                    .disabled(!valid)
                    .when(!valid, |button| {
                        button
                            .bg(cx.theme().primary.opacity(0.51))
                            .text_color(cx.theme().primary_foreground)
                    })
                    .h(px(46.))
                    .w_full()
                    .font_family("Open Sans")
                    .font_weight(FontWeight::BOLD)
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            )
    }

    fn success(&self, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .gap(px(12.))
            .items_center()
            .child(div().flex_1())
            .child(text("✓", 48., 60.).text_color(cx.theme().primary))
            .child(bold("Pase creado", 25., 31.))
            .child(
                text("Tu acreditación está lista.", 15., 19.)
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().flex_1())
            .child(
                Button::new("edit")
                    .primary()
                    .label("Editar datos")
                    .h(px(46.))
                    .w_full()
                    .font_family("Open Sans")
                    .font_weight(FontWeight::BOLD)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.issued = false;
                        cx.notify();
                    })),
            )
    }

    fn preview(&self, name: SharedString, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        panel(cx)
            .id("preview")
            .role(Role::Group)
            .aria_label("Vista previa")
            .min_w_0()
            .flex_1()
            .child(
                h_flex()
                    .flex_none()
                    .justify_between()
                    .h(px(67.))
                    .px(px(25.))
                    .child(bold("FORMA", 21., 26.))
                    .child(bold("DESIGN  /  2026", 13., 16.).text_color(theme.muted_foreground)),
            )
            .child(
                div().flex_1().min_h_0().mx(px(-1.)).relative().child(
                    img(self.ribbons.clone())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Fill),
                ),
            )
            .child(
                v_flex()
                    .flex_none()
                    .h(px(163.))
                    .gap(px(4.))
                    .px(px(25.))
                    .pt(px(22.))
                    .pb(px(21.))
                    .child(bold(name, 30., 37.))
                    .when(self.show_job, |view| {
                        let job = self.job.read(cx).value();
                        view.child(
                            text(
                                if job.is_empty() {
                                    "Tu cargo".into()
                                } else {
                                    job
                                },
                                16.,
                                20.,
                            )
                            .text_color(theme.muted_foreground),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                bold("ASISTENTE", 12., 16.)
                                    .text_color(theme.primary)
                                    .bg(theme.accent)
                                    .rounded_full()
                                    .px(px(12.))
                                    .py(px(6.)),
                            )
                            .child(
                                bold("PANAMÁ   •   18 OCT", 12., 16.)
                                    .text_color(theme.muted_foreground),
                            ),
                    ),
            )
    }
}

impl Render for Forma {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.name.read(cx).value();
        let valid = !name.trim().is_empty();
        let editor = if self.issued {
            self.success(cx).into_any_element()
        } else {
            self.form(valid, cx).into_any_element()
        };
        v_flex()
            .size_full()
            .bg(cx.theme().muted)
            .font_family(cx.theme().font_family.clone())
            .child(self.header(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .px(px(40.))
                    .py(px(32.))
                    .gap(px(23.))
                    .child(bold("Acreditación digital", 31., 39.))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .gap(px(28.))
                            .child(panel(cx).w(px(378.)).flex_none().p(px(29.)).child(editor))
                            .child(self.preview(if valid { name } else { "Tu nombre".into() }, cx)),
                    ),
            )
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            forma_theme(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            // Allow for GPUI's client frame (shadow and border) when windowed.
            let desired = size(px(1042.), px(692.));
            let bounds = Bounds::centered(None, desired, cx);
            let small_screen = cx.displays().iter().all(|display| {
                let screen = display.visible_bounds().size;
                screen.width < desired.width || screen.height < desired.height
            });
            let options = WindowOptions {
                window_bounds: Some(if small_screen {
                    WindowBounds::Maximized(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }),
                window_background: WindowBackgroundAppearance::Transparent,
                window_min_size: Some(size(px(850.), px(620.))),
                titlebar: None,
                window_decorations: Some(WindowDecorations::Client),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                window.set_window_title("Forma · Estudio de pases");
                cx.new(|cx| Forma::new(window, cx))
            })
            .expect("Forma requires a graphical desktop");
        });
}
