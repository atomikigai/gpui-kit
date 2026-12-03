use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::LazyLock;

use gpui::StyleRefinement;

static EMPTY: LazyLock<StyleRefinement> = LazyLock::new(StyleRefinement::default);

/// A [`StyleRefinement`] that is allocated on its first write.
///
/// An inline `StyleRefinement` is 640 bytes, and most controls keep several
/// that stay empty (hover, disabled, selected, part styles). Elements move
/// through every builder call by value, so carrying them inline costs a large
/// copy per call and large stack frames in `render`. Reads of an unset style
/// see an empty refinement.
#[derive(Clone, Default)]
pub(crate) struct LazyStyle(Option<Box<StyleRefinement>>);

impl LazyStyle {
    /// Takes the refinement out, empty when it was never written.
    #[cfg(any(
        test,
        all(feature = "full", any(feature = "inspector", debug_assertions))
    ))]
    pub(crate) fn into_inner(self) -> StyleRefinement {
        self.0.map(|style| *style).unwrap_or_default()
    }
}

impl Deref for LazyStyle {
    type Target = StyleRefinement;

    fn deref(&self) -> &StyleRefinement {
        self.0.as_deref().unwrap_or(&EMPTY)
    }
}

impl DerefMut for LazyStyle {
    fn deref_mut(&mut self) -> &mut StyleRefinement {
        self.0.get_or_insert_with(Default::default)
    }
}

impl std::borrow::Borrow<StyleRefinement> for LazyStyle {
    fn borrow(&self) -> &StyleRefinement {
        self
    }
}

impl From<StyleRefinement> for LazyStyle {
    fn from(style: StyleRefinement) -> Self {
        Self(Some(Box::new(style)))
    }
}

impl PartialEq for LazyStyle {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl fmt::Debug for LazyStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}
