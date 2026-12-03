//! Upper bounds on the size of the most common elements.
//!
//! Elements are moved by value through every builder call and every
//! `render`, so their size is a copy paid on each call and stack reserved in
//! each frame. A `StyleRefinement` is 640 bytes: optional and per-part styles
//! are boxed on first write. These bounds fail if one goes back inline.

use std::mem::size_of;

use gpui_kit::component::{
    Icon,
    button::Button,
    checkbox::Checkbox,
    label::Label,
    list::ListItem,
    switch::Switch,
    tab::{Tab, TabBar},
    tooltip::Tooltip,
};

#[test]
fn common_elements_stay_small() {
    let sizes = [
        ("Icon", size_of::<Icon>(), 128),
        ("Label", size_of::<Label>(), 256),
        ("base::Button", size_of::<gpui_kit::base::Button>(), 1024),
        ("Button", size_of::<Button>(), 1536),
        ("Checkbox", size_of::<Checkbox>(), 768),
        ("Switch", size_of::<Switch>(), 384),
        ("ListItem", size_of::<ListItem>(), 512),
        ("Tooltip", size_of::<Tooltip>(), 256),
        ("Tab", size_of::<Tab>(), 768),
        ("TabBar", size_of::<TabBar>(), 2048),
    ];
    let over: Vec<_> = sizes
        .iter()
        .filter(|(_, size, bound)| size > bound)
        .map(|(name, size, bound)| format!("{name}: {size} bytes > {bound}"))
        .collect();
    assert!(over.is_empty(), "elements grew: {over:#?}");
}
