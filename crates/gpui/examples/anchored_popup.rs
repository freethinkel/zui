//! Right-click anywhere: the context menu is its own window, so it can hang past the window's
//! edges. It flips above or slides left when the screen runs out.

use gpui::{
    App, Bounds, Context, Entity, FocusHandle, MouseButton, MouseDownEvent, Pixels, Point,
    SharedString, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point,
    popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity, PopupOptions},
    prelude::*, px, rgb, size,
};
use gpui_platform::application;

const ITEMS: [&str; 10] = [
    "Cut", "Copy", "Paste", "Rename…", "Duplicate", "Move to…", "Share", "Pin", "Archive",
    "Delete",
];
const ROW: f32 = 28.;

struct Main {
    picked: SharedString,
    menu: Option<WindowHandle<Menu>>,
}

impl Main {
    fn open_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.take() {
            menu.update(cx, |_, window, _| window.remove_window()).ok();
        }
        // ANCHORED_POPUP_FIT=1: open as Commutator does, 1×1, without key, and fit to content.
        let fit = std::env::var_os("ANCHORED_POPUP_FIT").is_some();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                if fit {
                    size(px(1.), px(1.))
                } else {
                    size(px(220.), px(ROW * ITEMS.len() as f32 + 8.))
                },
            ))),
            focus: !fit,
            window_background: if fit {
                gpui::WindowBackgroundAppearance::Transparent
            } else {
                gpui::WindowBackgroundAppearance::Opaque
            },
            titlebar: None,
            is_movable: false,
            is_resizable: false,
            kind: WindowKind::AnchoredPopup(PopupOptions {
                parent: window.window_handle(),
                anchor_rect: Bounds::new(at, size(px(0.), px(0.))),
                anchor: PopupAnchor::TopLeft,
                gravity: PopupGravity::BottomRight,
                constraint_adjustment: PopupConstraintAdjustment::FLIP_X
                    | PopupConstraintAdjustment::FLIP_Y
                    | PopupConstraintAdjustment::SLIDE_X
                    | PopupConstraintAdjustment::SLIDE_Y,
                offset: point(px(0.), px(0.)),
                grab: !fit,
            }),
            ..Default::default()
        };
        let owner = cx.entity();
        let started = std::time::Instant::now();
        match cx.open_window(options, |window, cx| cx.new(|cx| Menu::new(owner, window, cx))) {
            Ok(menu) => {
                eprintln!("menu window opened in {:?}", started.elapsed());
                self.menu = Some(menu);
            }
            Err(error) => self.picked = format!("no native popup: {error}").into(),
        }
        cx.notify();
    }
}

impl Render for Main {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap_2()
            .bg(rgb(0x1e1e22))
            .text_color(rgb(0xe6e6e6))
            .child("Right-click anywhere")
            .child(format!("Picked: {}", self.picked))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.open_menu(event.position, window, cx)
                }),
            )
    }
}

struct Menu {
    owner: Entity<Main>,
    focus: FocusHandle,
}

impl Menu {
    fn new(owner: Entity<Main>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // A grabbing popup is key; losing key (a click in the parent or another app) closes it.
        let fit = std::env::var_os("ANCHORED_POPUP_FIT").is_some();
        cx.observe_window_activation(window, move |_, window, _| {
            if !fit && !window.is_window_active() {
                window.remove_window();
            }
        })
        .detach();
        Self { owner, focus }
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fit = std::env::var_os("ANCHORED_POPUP_FIT").is_some();
        let menu = self.render_menu(cx);
        if !fit {
            return menu.into_any_element();
        }
        // The root always fills the window; an absolute child sizes to its content.
        div().size_full().child(
        div()
            .absolute()
            .top_0()
            .left_0()
            .child(menu.w(px(220.)))
            .child(
                gpui::canvas(
                    |_, _, _| (),
                    |bounds, _, window, _| {
                        eprintln!("fit: card {:?}, viewport {:?}", bounds.size, window.viewport_size());
                        if bounds.size != window.viewport_size() {
                            window.resize(bounds.size);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            ))
            .into_any_element()
    }
}

impl Menu {
    fn render_menu(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .track_focus(&self.focus)
            .on_key_down(|event: &gpui::KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            })
            .size_full()
            .p_1()
            .bg(rgb(0x2b2b31))
            .text_color(rgb(0xe6e6e6))
            .text_sm()
            .children(ITEMS.iter().map(|item| {
                let owner = self.owner.clone();
                div()
                    .id(*item)
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded_sm()
                    .hover(|style| style.bg(rgb(0x3d6bd6)))
                    .child(*item)
                    .on_click(cx.listener(move |_, _, window, cx| {
                        owner.update(cx, |main, cx| {
                            main.picked = (*item).into();
                            cx.notify();
                        });
                        window.remove_window();
                    }))
            }))
    }
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(360.), px(240.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    // ANCHORED_POPUP_AT=x,y opens the menu there on launch, for checks without
                    // a mouse.
                    let at = std::env::var("ANCHORED_POPUP_AT").ok().and_then(|at| {
                        let (x, y) = at.split_once(',')?;
                        Some(point(px(x.parse().ok()?), px(y.parse().ok()?)))
                    });
                    if let Some(at) = at {
                        // After launch activation settles, or the main window takes key back.
                        cx.spawn_in(window, async move |main, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(1))
                                .await;
                            main.update_in(cx, |main: &mut Main, window, cx| main.open_menu(at, window, cx))
                        })
                        .detach();
                    }
                    Main {
                        picked: "nothing".into(),
                        menu: None,
                    }
                })
            },
        )
        .unwrap();
        cx.activate(true);
    });
}
