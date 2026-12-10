//! Behavior and infrastructure foundations for GPUI applications.
//!
//! Primitives deliberately avoid presentation styles. Layout, positioning,
//! colors, sizing, and motion belong to applications or the
//! `gpui-component` façade.

#![cfg_attr(not(feature = "full"), allow(dead_code))]

#[cfg(not(any(feature = "gpui-pre", feature = "gpui-fast")))]
compile_error!(
    "gpui-base needs a GPUI engine: enable the `gpui-pre` feature (the default) or `gpui-fast`"
);
#[cfg(feature = "gpui-fast")]
extern crate gpui_fast as gpui;
#[cfg(all(feature = "gpui-fast", test))]
extern crate gpui_fast_platform as gpui_platform;

mod a11y_disabled;
#[cfg(feature = "full")]
mod accordion;
pub mod actions;
mod alert_dialog;
pub mod animation;
#[doc(hidden)]
pub mod async_util;
mod auto_scroll;
#[cfg(feature = "full")]
mod avatar;
mod button;
#[cfg(feature = "full")]
mod calendar;
#[cfg(feature = "full")]
mod checkbox;
#[cfg(feature = "full")]
mod collapsible;
#[cfg(feature = "full")]
mod color_picker;
#[cfg(feature = "full")]
mod combobox;
pub mod component_traits;
#[cfg(feature = "full")]
mod date_picker;
mod dialog;
#[cfg(feature = "full")]
pub mod dock;
mod element_ext;
mod event;
mod focus_trap;
mod geometry;
mod global_state;
#[cfg(feature = "full")]
pub mod grid_layout;
#[cfg(feature = "full")]
mod history;
#[cfg(feature = "full")]
mod hover_card;
mod index_path;
mod inline_row;
pub mod input;
mod layout_direction;
mod lazy_style;
#[cfg(feature = "full")]
mod link;
mod list_settings;
#[cfg(all(target_os = "macos", not(test)))]
mod macos_accessibility;
mod measure;
pub mod motion;
#[cfg(feature = "full")]
mod nav_stack;
mod number_input;
mod observe;
mod otp_input;
mod overscroll;
#[cfg(feature = "full")]
mod pagination;
pub mod plot;
mod popover;
mod popup;
mod positioner;
mod progress;
#[cfg(feature = "full")]
pub mod questionnaire;
#[cfg(feature = "full")]
mod radio;
#[cfg(feature = "full")]
mod radio_group;
mod reduce_motion;
#[cfg(feature = "full")]
mod resizable;
mod root;
mod scroll_bounce;
mod scrollable_mask;
mod scrollbar;
#[cfg(feature = "full")]
mod select;
mod selectable_text;
mod sheet;
pub mod slider;
mod state_style;
mod styled;
#[cfg(feature = "full")]
mod switch;
#[cfg(feature = "full")]
mod table;
#[cfg(feature = "full")]
mod tabs;
pub mod text;
mod text_boundary;
mod text_selection;
mod theme;
pub mod theme_tokens;
#[cfg(feature = "full")]
mod time_field;
mod toast;
mod toggle;
mod toggle_group;
#[cfg(feature = "full")]
mod toolbar;
mod tooltip;
mod touch_selection;
#[cfg(feature = "full")]
mod tree;
mod undo_history;
mod value_mapping;
mod virtual_list;

#[cfg(feature = "full")]
pub use accordion::{Accordion, AccordionHeader, AccordionItem, AccordionPanel, AccordionTrigger};
pub use alert_dialog::{
    AlertDialog, AlertDialogAction, AlertDialogBackdrop, AlertDialogCancel, AlertDialogClose,
    AlertDialogDescription, AlertDialogPopup, AlertDialogTitle, AlertDialogTrigger,
};
pub use auto_scroll::AutoScroll;
#[cfg(feature = "full")]
pub use avatar::{Avatar, AvatarFallback, AvatarImage};
pub use button::{Button, ButtonStyles};
#[cfg(feature = "full")]
pub use calendar::{
    Calendar, CalendarEvent, CalendarItem, CalendarItemKind, CalendarItemState, CalendarState,
    CalendarView, Date, IntervalMatcher, Matcher, RangeMatcher,
};
#[cfg(feature = "full")]
pub use checkbox::{
    Checkbox, CheckboxIndicator, CheckboxIndicatorStyles, CheckboxState, CheckboxStyles,
};
#[cfg(feature = "full")]
pub use collapsible::Collapsible;
#[cfg(feature = "full")]
pub use color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState, ColorSwatch, HslaSliders};
#[cfg(feature = "full")]
pub use combobox::Combobox;
pub use component_traits::FocusableExt;
pub use component_traits::{Disableable, Selectable};
#[cfg(feature = "full")]
pub use date_picker::DatePicker;
pub use dialog::{
    Dialog, DialogBackdrop, DialogChangeReason, DialogClose, DialogDescription, DialogHandle,
    DialogPopup, DialogTitle, DialogTrigger,
};
pub use element_ext::ElementExt;
// Shared with `gpui-component`'s rows (menu items, command palette); not a
// public API.
#[doc(hidden)]
pub use a11y_disabled::A11yDisabledExt;
pub use event::{InteractiveElementExt, OngoingScrollExt};
pub use focus_trap::FocusTrapElement;
#[doc(hidden)]
pub use focus_trap::active_focus_trap;
pub use geometry::*;
pub use global_state::{DeferredPopover, GlobalState};
#[cfg(feature = "full")]
pub use grid_layout::{
    GridArea, GridItem, GridLayout, GridLayoutEvent, GridLayoutState, grid_drag_handle,
};
#[cfg(feature = "full")]
pub use history::History;
#[cfg(feature = "full")]
pub use hover_card::{HoverCard, HoverCardState};
pub use index_path::IndexPath;
pub use inline_row::{InlineRow, InlineRowBadge, InlineRowText, inline_row};
pub use input::{Editor, Input, InputBase, InputStyles, Textarea};
pub use layout_direction::{LayoutDirection, LogicalStyledExt};
#[cfg(feature = "full")]
pub use link::{Link, LinkStyles};
pub use list_settings::ListSettings;
#[cfg(all(target_os = "macos", not(test)))]
#[doc(hidden)]
pub use macos_accessibility::install_window_hit_test_forwarder;
#[doc(hidden)]
pub use measure::measurement_enabled;
pub use measure::{Measure, measure, measure_if};
pub use motion::{
    Discrete, DiscreteError, Easing, EasingError, Interpolate, IterationCount, Keyframe,
    KeyframeError, Keyframes, LinearStop, MotionPhase, MotionReveal, MotionStatus, MotionTransform,
    MotionValue, PlaybackDirection, Presence, PresencePhase, PresenceSample, ReducedMotion,
    Sequence, SequenceSample, SequenceStep, SignedDuration, Spring, SpringError, Stagger,
    StaggerOrigin, StepPosition, Timing, TimingSample, Transition, TransitionId, TransitionState,
    animate_keyframes, spring, transition, transition_with_status,
};
#[cfg(feature = "full")]
pub use nav_stack::{NavMotion, NavOperation, NavPage, NavStack, NavStackEvent, NavStackState};
pub use number_input::{
    Decrement, Increment, NumberInput, NumberInputEvent, NumberInputText, NumberStep, StepAction,
    step_value,
};
pub use observe::{ObservedElement, ObservedTextElement, TestSupportExt, TestTextExt};
pub use otp_input::{OtpEvent, OtpInput, OtpState};
#[cfg(feature = "full")]
pub use pagination::{Pagination, PaginationItem, PaginationState};
pub use plot::PlotMotion;
pub use popover::{Popover, PopoverState};
pub use popup::{POPUP_PRIORITY, Popup, logical_anchor};
pub use positioner::{Align, Positioner, ResolvedPosition};
pub use progress::{Progress, ProgressIndicator, ProgressTrack};
#[cfg(feature = "full")]
pub use radio::{Radio, RadioStyles};
#[cfg(feature = "full")]
pub use radio_group::RadioGroup;
pub use reduce_motion::{
    ReduceMotionPreference, apply_system_reduce_motion, set_reduce_motion_preference,
};
#[cfg(feature = "full")]
#[doc(hidden)]
pub use resizable::PANEL_MIN_SIZE;
#[cfg(feature = "full")]
pub use resizable::{
    HandleEdge, ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState,
    ResizeHandle, ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, h_resizable,
    resizable_panel, resize_handle, v_resizable,
};
pub use root::{Root, RootPlugin};
pub use scroll_bounce::{ScrollBounce, ScrollBounceMotion};
pub use scrollable_mask::{
    HorizontalScrollClaim, RoundedFrameCover, ScrollableMask, last_horizontal_scroll_claim,
};
pub use scrollbar::{
    Scrollbar, ScrollbarAxis, ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ScrollbarMotion,
    ScrollbarPlacement, ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle,
};
#[cfg(feature = "full")]
pub use select::Select;
pub use selectable_text::SelectableText;
pub use sheet::Sheet;
pub use slider::{Slider, SliderIndicator, SliderThumb, SliderTrack};
pub use state_style::StateStyle;
#[cfg(any(feature = "inspector", debug_assertions))]
pub use styled::styled_ext_reflection_methods;
pub use styled::{RoleOverride, StyledExt, box_shadow, h_flex, v_flex};
#[cfg(feature = "full")]
pub use switch::{
    Switch, SwitchStyles, SwitchThumb, SwitchThumbStyles, SwitchTrack, SwitchTrackStyles,
};
#[cfg(feature = "full")]
pub use table::{Table, TableBody, TableCaption, TableCell, TableHead, TableHeader, TableRow};
#[cfg(feature = "full")]
pub use tabs::{Tab, TabStyles, Tabs};
pub use text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, RangeHighlight, RangeHighlightError, RenderedText, SelectionFormat, TableData,
    TaskToggleEvent, Text, TextView, TextViewDefaults, TextViewMotion, TextViewPlugin,
    TextViewState, TextViewStyle, html, markdown, markdown_ast,
};
pub use text_selection::{
    TextSelection, TextSelectionContentKey, TextSelectionCoverage, TextSelectionEndpoint,
    TextSelectionEvent, TextSelectionHandle, TextSelectionLayer, TextSelectionProjection,
    TextSelectionRegistration, TextSelectionRun, TextSelectionScopeId, TextSelectionSnapshot,
    TextSelectionWindowPoints, TouchHandleLayout,
};
pub use theme::{PlotTheme, ResizableTheme, ScrollbarTheme, Theme, ThemeAppearance};
pub use theme_tokens::{
    ColorTokens, RadiusTokens, SemanticThemeTokens, ShadowTokens, SpacingTokens, TextStyleToken,
    TypographyTokens,
};
#[cfg(feature = "full")]
pub use time_field::{
    HourCycle, TimeField, TimeFieldEvent, TimeFieldSegment, TimeFieldSegmentState, TimeFieldState,
    TimePrecision, TimeSegment,
};
pub use toast::{
    Toast, ToastAdvance, ToastManager, ToastMotion, ToastOptions, ToastStack, ToastStackState,
    ToastTransitionStatus,
};
pub use toggle::{Toggle, ToggleStyles};
pub use toggle_group::ToggleGroup;
#[cfg(feature = "full")]
pub use toolbar::{Toolbar, ToolbarGroup};
pub use tooltip::{
    Tooltip, TooltipDefaults, TooltipOverlay, TooltipPositioner, TooltipRequest, TooltipTransition,
};
pub use touch_selection::{SelectionEdge, TouchHandle, TouchSelectionSnapshot};
#[cfg(feature = "full")]
pub use tree::{Tree, TreeEntry, TreeEntryState, TreeEvent, TreeItem, TreeState};
#[cfg(feature = "full")]
#[doc(hidden)]
pub use tree::{init as init_tree, key_context as tree_key_context};
pub use undo_history::UndoHistory;
pub use value_mapping::ValueMapping;
#[doc(hidden)]
pub use virtual_list::virtual_list;
pub use virtual_list::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};

use gpui::App;

/// Returns whether the application is compiled for iOS or Android.
///
/// This is a compile-time platform check, not a screen-size or input-device check.
#[inline]
pub const fn is_mobile() -> bool {
    cfg!(any(target_os = "ios", target_os = "android"))
}

/// Initializes global infrastructure owned by the base layer.
pub fn init(cx: &mut App) {
    let _ = Theme::global_mut(cx);
    GlobalState::init(cx);
    reduce_motion::init(cx);
    layout_direction::init(cx);
    dialog::init(cx);
    focus_trap::init(cx);
    popover::init(cx);
    sheet::init(cx);
    #[cfg(feature = "full")]
    {
        combobox::init(cx);
        color_picker::init(cx);
        select::init(cx);
        time_field::init(cx);
        tree::init(cx);
        grid_layout::init(cx);
    }
    number_input::init(cx);
    input::init(cx);
    text::init(cx);
    root::init(cx);
}

#[cfg(feature = "test-support")]
pub mod test_support;
