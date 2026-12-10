#![cfg_attr(not(feature = "full"), allow(dead_code))]

#[cfg(feature = "gpui-fast")]
extern crate gpui_fast as gpui;

use gpui::App;
use std::ops::Deref;
use std::sync::LazyLock;

mod component_traits;
mod element_ext;
pub mod global_state;
mod icon;
mod index_path;
#[cfg(all(feature = "full", any(feature = "inspector", debug_assertions)))]
mod inspector;
mod lazy_style;
mod root;
mod sizing;
mod styled;
#[cfg(feature = "full")]
mod time;
mod title_bar;
mod touch_selection;
mod virtual_list;
mod window_border;
mod window_ext;

pub(crate) mod actions {
    pub use gpui_base::actions::*;
}

#[cfg(feature = "full")]
pub mod accordion;
#[cfg(feature = "full")]
pub mod alert;
#[cfg(feature = "full")]
pub mod attachment;
#[cfg(feature = "full")]
pub mod avatar;
#[cfg(feature = "full")]
pub mod badge;
#[cfg(feature = "full")]
pub mod breadcrumb;
#[cfg(feature = "full")]
pub mod bubble;
pub mod button;
#[cfg(feature = "full")]
pub mod carousel;
#[cfg(feature = "full")]
pub mod chart;
#[cfg(feature = "full")]
pub mod checkbox;
#[cfg(feature = "full")]
pub mod clipboard;
#[cfg(feature = "full")]
pub mod collapsible;
#[cfg(feature = "full")]
pub mod color_picker;
#[cfg(feature = "full")]
pub mod combobox;
#[cfg(feature = "full")]
pub mod command;
pub mod description_list;
pub mod desktop_shell;
pub mod dialog;
#[cfg(feature = "full")]
pub mod diff;
#[cfg(feature = "full")]
pub mod dock;
#[cfg(feature = "full")]
pub mod empty;
#[cfg(feature = "full")]
pub mod form;
#[cfg(feature = "full")]
pub mod grid_layout;
#[cfg(feature = "full")]
pub mod group_box;
pub mod highlighter;
#[cfg(feature = "full")]
pub mod history;
#[cfg(feature = "full")]
pub mod hover_card;
pub mod input;
pub mod kbd;
pub mod label;
#[cfg(feature = "full")]
pub mod link;
pub mod list;
#[cfg(feature = "full")]
pub mod live_region;
#[cfg(feature = "full")]
pub mod marker;
pub mod menu;
#[cfg(feature = "full")]
pub mod message;
#[cfg(feature = "full")]
pub mod message_scroller;
pub mod meter;
pub mod native_menu;
pub mod notification;
#[cfg(feature = "full")]
pub mod pagination;
#[cfg(feature = "full")]
pub mod plot;
pub mod popover;
pub mod progress;
#[cfg(feature = "full")]
pub mod questionnaire;
#[cfg(feature = "full")]
pub mod radio;
#[cfg(feature = "full")]
pub mod rating;
#[cfg(feature = "full")]
pub mod resizable;
pub mod scroll;
#[cfg(feature = "full")]
pub mod searchable_list;
#[cfg(feature = "full")]
pub mod select;
pub mod separator;
#[cfg(feature = "full")]
pub mod setting;
pub mod sheet;
#[cfg(feature = "full")]
pub mod shimmer;
#[cfg(feature = "full")]
pub mod sidebar;
pub mod skeleton;
pub mod slider;
pub mod sparkline;
#[cfg(feature = "full")]
pub mod speech;
pub mod spinner;
#[cfg(feature = "full")]
pub mod status_bar;
#[cfg(feature = "full")]
pub mod stepper;
#[cfg(feature = "full")]
pub mod switch;
#[cfg(feature = "full")]
pub mod tab;
#[cfg(feature = "full")]
pub mod table;
#[cfg(feature = "full")]
pub mod tag;
pub mod text;
pub mod theme;
pub mod timeline;
#[cfg(feature = "full")]
pub mod toolbar;
pub mod tooltip;
#[cfg(feature = "full")]
pub mod tree;

pub use crate::Disableable;
pub use element_ext::*;
pub use global_state::GlobalState;
pub use gpui_base::Root;
pub use gpui_base::animation;
pub use gpui_base::{
    AxisExt, Edges, FocusTrapElement, InlineRow, InlineRowBadge, InlineRowText,
    InteractiveElementExt, LengthExt, Measure, OngoingScrollExt, Placement, Side, inline_row,
    measure, measure_if,
};
pub use gpui_component_macros::icon_named;
pub use icon::*;
pub use index_path::IndexPath;
pub use input::{Rope, RopeExt, RopeLines};
#[cfg(all(feature = "full", any(feature = "inspector", debug_assertions)))]
pub use inspector::*;
#[cfg(feature = "full")]
pub use resizable::{
    ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState, h_resizable,
    resizable_panel, resize_handle, resize_handle_appearance, v_resizable,
};
pub use styled::*;
pub use theme::*;
#[cfg(feature = "full")]
pub use time::{calendar, date_picker, time_field};
pub use title_bar::*;
pub use virtual_list::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};
pub use window_border::{WindowBorder, window_border, window_corner_radii, window_paddings};
pub use window_ext::WindowExt;

rust_i18n::i18n!("locales", fallback = "en");

/// Initialize the components.
///
/// You must initialize the components at your application's entry point.
pub fn init(cx: &mut App) {
    theme::init(cx);
    global_state::init(cx);
    #[cfg(all(feature = "full", any(feature = "inspector", debug_assertions)))]
    inspector::init(cx);
    root::init(cx);
    gpui_base::init(cx);
    input::init(cx);
    #[cfg(feature = "full")]
    {
        diff::init(cx);
        date_picker::init(cx);
        dock::init(cx);
        command::init(cx);
        carousel::init(cx);
        questionnaire::init(cx);
        table::init(cx);
    }
    sheet::init(cx);
    list::init(cx);
    notification::init(cx);
    popover::init(cx);
    menu::init(cx);
    tooltip::init(cx);
}

#[inline]
pub fn locale() -> impl Deref<Target = str> {
    rust_i18n::locale()
}

#[inline]
pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale)
}

/// Whether measurement logging is enabled, read once per process.
///
/// Measurement is a startup debug flag, and the table queries it for every
/// rendered cell, so cache it instead of reading the environment each call.
#[inline]
pub(crate) fn measure_enable() -> bool {
    static MEASURE_ENABLED: LazyLock<bool> = LazyLock::new(gpui_base::measurement_enabled);
    *MEASURE_ENABLED
}

/// Draws a frame that re-renders every view. GPUI Fast replays retained
/// subtrees when nothing was invalidated, so a bare `window.draw` in a test
/// would skip `render`/`paint` and any side-channel recording they do.
#[cfg(test)]
pub(crate) fn test_redraw(window: &mut gpui::Window, cx: &mut gpui::App) {
    window.refresh();
    window.draw(cx).clear(cx);
}
