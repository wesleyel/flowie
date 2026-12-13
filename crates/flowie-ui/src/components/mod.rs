//! Reusable UI components (`RenderOnce` stateless primitives and `Entity` inputs).
//!
//! Metrics and colors follow gpui-macos (<https://github.com/Rhein-Industries/gpui-macos>,
//! MIT, © gpui-macos contributors and Jason Lee), reduced to Flowie's controls.
//! See `crate::ui::LICENSE-gpui-macos`.

pub mod banner;
pub mod button;
pub mod choice_list;
pub mod controls;
pub mod list;
pub mod menu;
pub mod prompt;
pub mod segmented;
pub mod select;
pub mod settings;
pub mod stepper;
pub mod surface;
pub mod text;
pub mod text_field;
pub mod toast;

pub use banner::{Banner, BannerTone};
pub use button::{Button, IconButton, Variant};
pub use choice_list::{Choice, ChoiceList, Swatch};
pub use controls::{Badge, Checkbox, CheckboxRow, Keycap, Shortcut, ShortcutCaps, Toggle};
pub use list::{HoverRow, ListRow, PaperRow};
pub use menu::{ColorSwatch, MenuCard, MenuCell, MenuHeading, MenuItem, MenuSeparator};
pub use segmented::{Segment, Segmented};
pub use select::Select;
pub use settings::{NavItem, NavSection, SettingRow, SettingsGroup, Switch};
pub use stepper::Stepper;
pub use surface::{Popover, Scrim, Sheet};
pub use text::{CodeBlock, Overline, PageTitle};
pub use text_field::{EscapePolicy, TextField, TextFieldEvent};
pub use toast::Toast;

pub use crate::ui::icons::{Icon, IconSlot, VisualIcon, VisualIconSlot};
pub use crate::ui::scrollbar::ScrollArea;
