//! Typed CSS value model and [`ComputedStyle`].

use std::sync::Arc;

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// `line_height_ratio` value meaning `line-height: normal`.
pub const LINE_HEIGHT_NORMAL: f32 = -1.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[inline]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    #[inline]
    pub const fn is_transparent(self) -> bool {
        self.a == 0
    }

    pub fn to_css_string(self) -> String {
        if self.a == 255 {
            format!("rgb({}, {}, {})", self.r, self.g, self.b)
        } else {
            format!(
                "rgba({}, {}, {}, {:.3})",
                self.r,
                self.g,
                self.b,
                f32::from(self.a) / 255.0
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Length {
    Px(f32),
    Percent(f32),
    Em(f32),
    Rem(f32),
    Vw(f32),
    Vh(f32),
    Vmin(f32),
    Vmax(f32),
}

impl Default for Length {
    fn default() -> Self {
        Self::Px(0.0)
    }
}

impl Length {
    pub fn resolve(self, base_px: f32, font_px: f32, root_font_px: f32, vw: f32, vh: f32) -> f32 {
        match self {
            Self::Px(v) => v,
            Self::Percent(p) => base_px * (p / 100.0),
            Self::Em(v) => v * font_px,
            Self::Rem(v) => v * root_font_px,
            Self::Vw(v) => vw * (v / 100.0),
            Self::Vh(v) => vh * (v / 100.0),
            Self::Vmin(v) => vw.min(vh) * (v / 100.0),
            Self::Vmax(v) => vw.max(vh) * (v / 100.0),
        }
    }

    pub fn to_px_no_percent(self, font_px: f32, root_font_px: f32, vw: f32, vh: f32) -> f32 {
        self.resolve(0.0, font_px, root_font_px, vw, vh)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Dimension {
    #[default]
    Auto,
    Length(Length),
    MinContent,
    MaxContent,
    FitContent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Edges<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Copy> Edges<T> {
    pub const fn all(v: T) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Display {
    #[default]
    Inline,
    Block,
    InlineBlock,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    Table,
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    TableCell,
    ListItem,
    Contents,
    None,
}

impl Display {
    #[inline]
    pub const fn is_none(self) -> bool {
        matches!(self, Self::None)
    }

    #[inline]
    pub const fn is_inline_level(self) -> bool {
        matches!(
            self,
            Self::Inline | Self::InlineBlock | Self::InlineFlex | Self::InlineGrid
        )
    }
}

/// CSS `float`, used by mail for side-by-side columns (`<table align="left">`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Float {
    #[default]
    None,
    Left,
    Right,
}

/// CSS `vertical-align` as table cells use it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VerticalAlign {
    #[default]
    Baseline,
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Position {
    #[default]
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Scroll,
    Auto,
    Clip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Visibility {
    #[default]
    Visible,
    Hidden,
    Collapse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BoxSizing {
    #[default]
    ContentBox,
    BorderBox,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlexDirection {
    #[default]
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlexWrap {
    #[default]
    NoWrap,
    Wrap,
    WrapReverse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JustifyContent {
    #[default]
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlignItems {
    #[default]
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    Baseline,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum GridTrack {
    Px(f32),
    Percent(f32),
    Fr(f32),
    Auto,
    MinMax(f32, f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextAlign {
    #[default]
    Start,
    Left,
    Center,
    Right,
    Justify,
    LegacyLeft,
    LegacyCenter,
    LegacyRight,
}

impl TextAlign {
    pub fn inline(self) -> Self {
        match self {
            Self::LegacyLeft => Self::Left,
            Self::LegacyCenter => Self::Center,
            Self::LegacyRight => Self::Right,
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextDecoration {
    #[default]
    None,
    Underline,
    LineThrough,
    Overline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextTransform {
    #[default]
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WhiteSpace {
    #[default]
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
    Oblique,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cursor {
    #[default]
    Auto,
    Default,
    Pointer,
    Text,
    Move,
    NotAllowed,
    Wait,
    Crosshair,
    Grab,
    Grabbing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjectFit {
    #[default]
    Fill,
    Contain,
    Cover,
    None,
    ScaleDown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BorderStyle {
    #[default]
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BorderSide {
    pub width: f32,
    pub style: BorderStyle,
    pub color: Option<Color>, // None = currentColor
}

impl Default for BorderSide {
    fn default() -> Self {
        Self {
            width: 0.0,
            style: BorderStyle::None,
            color: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoxShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    pub inset: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub color: Color,
    pub position: Option<f32>, // 0.0..=1.0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum BackgroundImage {
    #[default]
    None,
    LinearGradient {
        angle_deg: f32,
        stops: Vec<GradientStop>,
    },
    RadialGradient {
        stops: Vec<GradientStop>,
    },
    Url(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum BackgroundSize {
    #[default]
    Auto,
    Cover,
    Contain,
    Explicit(Dimension, Dimension),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BackgroundRepeat {
    #[default]
    Repeat,
    NoRepeat,
    RepeatX,
    RepeatY,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Transform2D {
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotate_deg: f32,
    /// Normalized transform-origin X fraction (`0.0` = left, `0.5` = center, `1.0` = right).
    pub origin_x: f32,
    /// Normalized transform-origin Y fraction (`0.0` = top, `0.5` = center, `1.0` = bottom).
    pub origin_y: f32,
}

impl Transform2D {
    pub const IDENTITY: Self = Self {
        translate_x: 0.0,
        translate_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotate_deg: 0.0,
        origin_x: 0.5,
        origin_y: 0.5,
    };

    #[inline]
    pub fn is_identity(self) -> bool {
        self.translate_x == 0.0
            && self.translate_y == 0.0
            && (self.scale_x - 1.0).abs() < 1e-4
            && (self.scale_y - 1.0).abs() < 1e-4
            && self.rotate_deg.abs() < 1e-4
    }
}

/// Complete resolved computed style for a DOM node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComputedStyle {
    // Box & positioning
    pub display: Display,
    pub position: Position,
    pub float: Float,
    pub vertical_align: VerticalAlign,
    /// `border-spacing` (inherited); only tables with separate borders use it.
    pub border_spacing: f32,
    /// `border-collapse: collapse` (inherited).
    pub border_collapse: bool,
    pub box_sizing: BoxSizing,
    pub visibility: Visibility,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    pub z_index: Option<i32>,
    pub opacity: f32,
    pub cursor: Cursor,

    // Sizing
    pub width: Dimension,
    pub height: Dimension,
    pub min_width: Dimension,
    pub min_height: Dimension,
    pub max_width: Dimension,
    pub max_height: Dimension,
    pub aspect_ratio: Option<f32>,

    // Spacing
    pub margin: Edges<Dimension>,
    pub padding: Edges<Length>,
    pub inset: Edges<Dimension>,

    // Borders & radii
    pub border: Edges<BorderSide>,
    pub border_radius: [f32; 4], // TL, TR, BR, BL in px
    pub outline_width: f32,
    pub outline_color: Option<Color>,

    // Colors, backgrounds, shadows, transform
    pub color: Color,
    pub background_color: Color,
    pub background_image: BackgroundImage,
    pub background_position: [Dimension; 2],
    pub background_size: BackgroundSize,
    pub background_repeat: BackgroundRepeat,
    pub box_shadows: Vec<BoxShadow>,
    pub transform: Transform2D,
    pub object_fit: ObjectFit,

    // Flexbox & Grid alignment
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub justify_content: JustifyContent,
    pub justify_items: Option<AlignItems>,
    pub justify_self: Option<AlignItems>,
    pub align_items: AlignItems,
    pub align_self: Option<AlignItems>,
    pub align_content: JustifyContent,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Dimension,
    pub row_gap: Length,
    pub column_gap: Length,
    pub order: i32,

    // CSS Grid
    pub grid_template_columns: Vec<GridTrack>,
    pub grid_template_rows: Vec<GridTrack>,
    pub grid_column_start: Option<i16>,
    pub grid_column_end: Option<i16>,
    pub grid_row_start: Option<i16>,
    pub grid_row_end: Option<i16>,

    // Typography (inherited)
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_style: FontStyle,
    pub line_height: f32, // multiplier if <= 4.0? Stored as resolved px!
    pub line_height_ratio: Option<f32>,
    pub letter_spacing: f32,
    pub text_indent: f32,
    pub text_align: TextAlign,
    pub text_decoration: TextDecoration,
    pub text_transform: TextTransform,
    pub white_space: WhiteSpace,
    pub list_style_none: bool,
    pub text_shadow: Option<BoxShadow>,
    pub content: Option<String>,

    // CSS Custom Properties (--var), inherited via Arc COW
    #[serde(skip)]
    pub custom_properties: Arc<FxHashMap<String, String>>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self {
            display: Display::Inline,
            position: Position::Static,
            float: Float::None,
            vertical_align: VerticalAlign::Baseline,
            border_spacing: 0.0,
            border_collapse: false,
            box_sizing: BoxSizing::ContentBox,
            visibility: Visibility::Visible,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            z_index: None,
            opacity: 1.0,
            cursor: Cursor::Auto,

            width: Dimension::Auto,
            height: Dimension::Auto,
            min_width: Dimension::Auto,
            min_height: Dimension::Auto,
            max_width: Dimension::Auto,
            max_height: Dimension::Auto,
            aspect_ratio: None,

            margin: Edges::all(Dimension::Length(Length::Px(0.0))),
            padding: Edges::all(Length::Px(0.0)),
            inset: Edges::all(Dimension::Auto),

            border: Edges::all(BorderSide::default()),
            border_radius: [0.0; 4],
            outline_width: 0.0,
            outline_color: None,

            color: Color::BLACK,
            background_color: Color::TRANSPARENT,
            background_image: BackgroundImage::None,
            background_position: [
                Dimension::Length(Length::Px(0.0)),
                Dimension::Length(Length::Px(0.0)),
            ],
            background_size: BackgroundSize::Auto,
            background_repeat: BackgroundRepeat::Repeat,
            box_shadows: Vec::new(),
            transform: Transform2D::IDENTITY,
            object_fit: ObjectFit::Fill,

            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            justify_content: JustifyContent::FlexStart,
            justify_items: None,
            justify_self: None,
            align_items: AlignItems::Stretch,
            align_self: None,
            align_content: JustifyContent::Stretch,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Dimension::Auto,
            row_gap: Length::Px(0.0),
            column_gap: Length::Px(0.0),
            order: 0,

            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_column_start: None,
            grid_column_end: None,
            grid_row_start: None,
            grid_row_end: None,

            font_family: "sans-serif".to_owned(),
            font_size: 16.0,
            font_weight: 400,
            font_style: FontStyle::Normal,
            line_height: 18.4,
            line_height_ratio: Some(LINE_HEIGHT_NORMAL),
            letter_spacing: 0.0,
            text_indent: 0.0,
            text_align: TextAlign::Start,
            text_decoration: TextDecoration::None,
            text_transform: TextTransform::None,
            white_space: WhiteSpace::Normal,
            list_style_none: false,
            text_shadow: None,
            content: None,

            custom_properties: Arc::new(FxHashMap::default()),
        }
    }
}

impl ComputedStyle {
    /// Creates an initial style inheriting CSS inherited properties from `parent`.
    pub fn inherit_from(parent: &Self) -> Self {
        Self {
            visibility: parent.visibility,
            cursor: parent.cursor,
            border_spacing: parent.border_spacing,
            border_collapse: parent.border_collapse,
            color: parent.color,
            font_family: parent.font_family.clone(),
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            font_style: parent.font_style,
            line_height: parent.line_height,
            line_height_ratio: parent.line_height_ratio,
            letter_spacing: parent.letter_spacing,
            text_indent: parent.text_indent,
            text_align: parent.text_align,
            text_decoration: parent.text_decoration,
            text_transform: parent.text_transform,
            white_space: parent.white_space,
            list_style_none: parent.list_style_none,
            text_shadow: parent.text_shadow.clone(),
            custom_properties: Arc::clone(&parent.custom_properties),
            ..Self::default()
        }
    }

    /// `line-height: normal`, which depends on the font: the text engine
    /// resolves it from the font's metrics (see `FontEngine::line_height`).
    pub fn line_height_is_normal(&self) -> bool {
        self.line_height_ratio.is_some_and(|r| r < 0.0)
    }

    /// The line height in px; `normal` approximated as 1.15 where no font is at hand.
    pub fn effective_line_height(&self) -> f32 {
        match self.line_height_ratio {
            Some(r) if r < 0.0 => self.font_size * 1.15,
            Some(r) => (self.font_size * r).max(self.font_size),
            None => self.line_height.max(1.0),
        }
    }

    pub fn border_color(&self, side: &BorderSide) -> Color {
        side.color.unwrap_or(self.color)
    }
}

/// Parses CSS color values (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `hsl()`, `hsla()`, named colors).
pub fn parse_color(raw: &str) -> Option<Color> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex_color(hex);
    }
    let lower = s.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("light-dark(")
        .and_then(|v| v.strip_suffix(')'))
        && let Some((light, _dark)) = inner.split_once(',')
    {
        return parse_color(light.trim());
    }
    if let Some(inner) = lower
        .strip_prefix("color-mix(")
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_color_mix(inner);
    }
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_rgb_fn(inner);
    }
    if let Some(inner) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_hsl_fn(inner);
    }
    named_color(&lower)
}

fn parse_hex_color(hex: &str) -> Option<Color> {
    let bytes = hex.as_bytes();
    let hex_nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    match bytes.len() {
        3 => {
            let r = hex_nibble(bytes[0])? * 17;
            let g = hex_nibble(bytes[1])? * 17;
            let b = hex_nibble(bytes[2])? * 17;
            Some(Color::rgb(r, g, b))
        }
        4 => {
            let r = hex_nibble(bytes[0])? * 17;
            let g = hex_nibble(bytes[1])? * 17;
            let b = hex_nibble(bytes[2])? * 17;
            let a = hex_nibble(bytes[3])? * 17;
            Some(Color::rgba(r, g, b, a))
        }
        6 => {
            let r = hex_nibble(bytes[0])? * 16 + hex_nibble(bytes[1])?;
            let g = hex_nibble(bytes[2])? * 16 + hex_nibble(bytes[3])?;
            let b = hex_nibble(bytes[4])? * 16 + hex_nibble(bytes[5])?;
            Some(Color::rgb(r, g, b))
        }
        8 => {
            let r = hex_nibble(bytes[0])? * 16 + hex_nibble(bytes[1])?;
            let g = hex_nibble(bytes[2])? * 16 + hex_nibble(bytes[3])?;
            let b = hex_nibble(bytes[4])? * 16 + hex_nibble(bytes[5])?;
            let a = hex_nibble(bytes[6])? * 16 + hex_nibble(bytes[7])?;
            Some(Color::rgba(r, g, b, a))
        }
        _ => None,
    }
}

fn parse_color_mix(inner: &str) -> Option<Color> {
    // `color-mix(in oklab|srgb|lab, <color1> [<pct>%], <color2> [<pct>%])`
    let parts = crate::engine::style::selector::split_top_level(inner, ',');
    if parts.len() != 3 {
        return None;
    }
    let parse_stop = |part: &str| -> Option<(Color, Option<f32>)> {
        let trimmed = part.trim();
        let mut pct = None;
        let mut color_str = trimmed;
        if let Some((head, tail)) = trimmed.rsplit_once(|c: char| c.is_ascii_whitespace())
            && let Some(p) = tail.strip_suffix('%').and_then(|n| n.parse::<f32>().ok())
        {
            pct = Some(p.clamp(0.0, 100.0) / 100.0);
            color_str = head.trim();
        } else if let Some((head, tail)) = trimmed.split_once(|c: char| c.is_ascii_whitespace())
            && let Some(p) = head.strip_suffix('%').and_then(|n| n.parse::<f32>().ok())
        {
            pct = Some(p.clamp(0.0, 100.0) / 100.0);
            color_str = tail.trim();
        }
        Some((parse_color(color_str)?, pct))
    };
    let (c1, p1) = parse_stop(parts[1])?;
    let (c2, p2) = parse_stop(parts[2])?;
    let (w1, w2) = match (p1, p2) {
        (Some(a), Some(b)) => {
            let sum = (a + b).max(1e-6);
            (a / sum, b / sum)
        }
        (Some(a), None) => (a, 1.0 - a),
        (None, Some(b)) => (1.0 - b, b),
        (None, None) => (0.5, 0.5),
    };
    let a1 = c1.a as f32 / 255.0;
    let a2 = c2.a as f32 / 255.0;
    let out_a = (a1 * w1 + a2 * w2).clamp(0.0, 1.0);
    if out_a <= 1e-6 {
        return Some(Color::TRANSPARENT);
    }
    let mix = |ch1: u8, ch2: u8| -> u8 {
        let premul = ch1 as f32 * a1 * w1 + ch2 as f32 * a2 * w2;
        (premul / out_a).clamp(0.0, 255.0).round() as u8
    };
    Some(Color::rgba(
        mix(c1.r, c2.r),
        mix(c1.g, c2.g),
        mix(c1.b, c2.b),
        (out_a * 255.0).round() as u8,
    ))
}

fn parse_rgb_fn(inner: &str) -> Option<Color> {
    let normalized = inner.replace(['/', ','], " ");
    let parts: SmallVec<[&str; 4]> = normalized.split_ascii_whitespace().collect();
    if parts.len() < 3 {
        return None;
    }
    let ch = |s: &str| -> Option<u8> {
        if let Some(p) = s.strip_suffix('%') {
            let v: f32 = p.parse().ok()?;
            Some((v.clamp(0.0, 100.0) * 2.55).round() as u8)
        } else {
            let v: f32 = s.parse().ok()?;
            Some(v.clamp(0.0, 255.0).round() as u8)
        }
    };
    let a = if let Some(alpha) = parts.get(3) {
        parse_alpha(alpha)?
    } else {
        255
    };
    Some(Color::rgba(ch(parts[0])?, ch(parts[1])?, ch(parts[2])?, a))
}

fn parse_hsl_fn(inner: &str) -> Option<Color> {
    let normalized = inner.replace(['/', ','], " ");
    let parts: SmallVec<[&str; 4]> = normalized.split_ascii_whitespace().collect();
    if parts.len() < 3 {
        return None;
    }
    let h_str = parts[0].trim_end_matches("deg");
    let h: f32 = h_str.parse::<f32>().ok()?.rem_euclid(360.0);
    let s: f32 = parts[1]
        .trim_end_matches('%')
        .parse::<f32>()
        .ok()?
        .clamp(0.0, 100.0)
        / 100.0;
    let l: f32 = parts[2]
        .trim_end_matches('%')
        .parse::<f32>()
        .ok()?
        .clamp(0.0, 100.0)
        / 100.0;
    let a = if let Some(alpha) = parts.get(3) {
        parse_alpha(alpha)?
    } else {
        255
    };

    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Some(Color::rgba(
        ((r1 + m) * 255.0).round() as u8,
        ((g1 + m) * 255.0).round() as u8,
        ((b1 + m) * 255.0).round() as u8,
        a,
    ))
}

fn parse_alpha(s: &str) -> Option<u8> {
    if let Some(p) = s.strip_suffix('%') {
        let v: f32 = p.parse().ok()?;
        Some((v.clamp(0.0, 100.0) * 2.55).round() as u8)
    } else {
        let v: f32 = s.parse().ok()?;
        Some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
    }
}

fn named_color(name: &str) -> Option<Color> {
    Some(match name {
        "transparent" => Color::TRANSPARENT,
        "black" => Color::rgb(0, 0, 0),
        "white" => Color::rgb(255, 255, 255),
        "red" => Color::rgb(255, 0, 0),
        "green" => Color::rgb(0, 128, 0),
        "blue" => Color::rgb(0, 0, 255),
        "yellow" => Color::rgb(255, 255, 0),
        "cyan" | "aqua" => Color::rgb(0, 255, 255),
        "magenta" | "fuchsia" => Color::rgb(255, 0, 255),
        "gray" | "grey" => Color::rgb(128, 128, 128),
        "lightgray" | "lightgrey" => Color::rgb(211, 211, 211),
        "darkgray" | "darkgrey" => Color::rgb(169, 169, 169),
        "silver" => Color::rgb(192, 192, 192),
        "maroon" => Color::rgb(128, 0, 0),
        "olive" => Color::rgb(128, 128, 0),
        "lime" => Color::rgb(0, 255, 0),
        "teal" => Color::rgb(0, 128, 128),
        "navy" => Color::rgb(0, 0, 128),
        "purple" => Color::rgb(128, 0, 128),
        "orange" => Color::rgb(255, 165, 0),
        "orangered" => Color::rgb(255, 69, 0),
        "tomato" => Color::rgb(255, 99, 71),
        "coral" => Color::rgb(255, 127, 80),
        "gold" => Color::rgb(255, 215, 0),
        "pink" => Color::rgb(255, 192, 203),
        "hotpink" => Color::rgb(255, 105, 180),
        "crimson" => Color::rgb(220, 20, 60),
        "indigo" => Color::rgb(75, 0, 130),
        "violet" => Color::rgb(238, 130, 238),
        "royalblue" => Color::rgb(65, 105, 225),
        "dodgerblue" => Color::rgb(30, 144, 255),
        "steelblue" => Color::rgb(70, 130, 180),
        "skyblue" => Color::rgb(135, 206, 235),
        "deepskyblue" => Color::rgb(0, 191, 255),
        "cornflowerblue" => Color::rgb(100, 149, 237),
        "rebeccapurple" => Color::rgb(102, 51, 153),
        "slateblue" => Color::rgb(106, 90, 205),
        "slategray" | "slategrey" => Color::rgb(112, 128, 144),
        "darkslategray" | "darkslategrey" => Color::rgb(47, 79, 79),
        "dimgray" | "dimgrey" => Color::rgb(105, 105, 105),
        "whitesmoke" => Color::rgb(245, 245, 245),
        "gainsboro" => Color::rgb(220, 220, 220),
        "snow" => Color::rgb(255, 250, 250),
        "ivory" => Color::rgb(255, 255, 240),
        "beige" => Color::rgb(245, 245, 220),
        "linen" => Color::rgb(250, 240, 230),
        "aliceblue" => Color::rgb(240, 248, 255),
        "lavender" => Color::rgb(230, 230, 250),
        "mintcream" => Color::rgb(245, 255, 250),
        "honeydew" => Color::rgb(240, 255, 240),
        "seagreen" => Color::rgb(46, 139, 87),
        "forestgreen" => Color::rgb(34, 139, 34),
        "mediumseagreen" => Color::rgb(60, 179, 113),
        "darkgreen" => Color::rgb(0, 100, 0),
        "darkred" => Color::rgb(139, 0, 0),
        "darkblue" => Color::rgb(0, 0, 139),
        "brown" => Color::rgb(165, 42, 42),
        "chocolate" => Color::rgb(210, 105, 30),
        "tan" => Color::rgb(210, 180, 140),
        "khaki" => Color::rgb(240, 230, 140),
        _ => return None,
    })
}
