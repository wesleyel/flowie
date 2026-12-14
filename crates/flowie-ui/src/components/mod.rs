//! Reusable UI components (`RenderOnce` stateless primitives and `Entity` inputs).
//!
//! Metrics and colors follow gpui-macos (<https://github.com/Rhein-Industries/gpui-macos>,
//! MIT, © gpui-macos contributors and Jason Lee), reduced to Flowie's controls.
//! See `crate::ui::LICENSE-gpui-macos`.

pub mod banner;
pub mod button;
pub mod calendar;
pub mod choice_list;
pub mod confirm_dialog;
pub mod controls;
pub mod image_preview;
pub mod landscape;
pub mod list;
pub mod menu;
pub mod outline;
pub mod package_modal;
pub mod page_chrome;
pub mod palette;
pub mod prompt;
pub mod quick_capture;
pub mod search;
pub mod segmented;
pub mod select;
pub mod settings;
pub mod sidebar;
pub mod stepper;
pub mod surface;
pub mod templates_modal;
pub mod text;
pub mod text_field;
pub mod toast;
pub mod trash;
pub mod update_dialog;

pub use banner::{Banner, BannerTone};
pub use button::{Button, IconButton, Variant};
pub use calendar::{CalendarAnchor, CalendarDay, CalendarIntent, CalendarLayout, CalendarProps};
pub use choice_list::{Choice, ChoiceList, Swatch};
pub use confirm_dialog::{ConfirmDialog, ConfirmDialogIntent, ConfirmLayout, Confirmation};
pub use controls::{Badge, Checkbox, CheckboxRow, Keycap, Shortcut, ShortcutCaps, Toggle};
pub use image_preview::{ImagePreview, ImagePreviewIntent, PreviewFrame};
pub use list::{HoverRow, ListRow, PaperRow};
pub use menu::{ColorSwatch, MenuCard, MenuCell, MenuHeading, MenuItem, MenuSeparator};
pub use segmented::{Segment, Segmented};
pub use select::Select;
pub use settings::{
    compact_settings_layout, AboutHero, CopyableCodeBlock, LostCopyCard, NavItem, NavSection, SettingRow, SettingsGroup, Switch,
};
pub use stepper::Stepper;
pub use surface::{Popover, Scrim, Sheet};
pub use text::{CodeBlock, Overline, PageTitle};
pub use text_field::{EscapePolicy, TextField, TextFieldEvent};
pub use toast::Toast;
pub use update_dialog::{UpdateDialogIntent, UpdateDialogProps, UpdatePrimaryKind, UpdateStatus};

pub use crate::ui::icons::{Icon, IconSlot, VisualIcon, VisualIconSlot};
pub use crate::ui::scrollbar::ScrollArea;
