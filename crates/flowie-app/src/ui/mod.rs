//! Flowie's UI foundation: theme tokens & `ActiveTheme` global, layout primitives
//! (`h_flex`, `v_flex`, `StyledExt`), embedded icons, animations, overlay scrollbars,
//! and platform alert builder. Reusable UI components live in `crate::components`.

pub mod prompt;
pub mod scrollbar;
pub mod styled;

pub(crate) mod anim;
pub(crate) mod icons;
pub(crate) mod theme;
