//! Small pieces shared by several screens.

mod art;
mod badges;
mod buttons;
pub(crate) mod controls;
mod dialogs;
mod glass;
mod highlight;
pub use highlight::highlight;
mod titles;

pub use art::{
    Shape, artwork, aspect_ratio, avatar, cover, cover_image, no_art, profile_picture, whole,
};
pub use badges::{
    account_logo, discount_badge, meter, platform_icon, platform_logo, platform_tag, star,
    star_fill, stars, status_badge, status_label, system_icon, system_tag, tag,
};
pub use buttons::{
    ICON_BUTTON, ICON_BUTTON_XS, REFRESH_TURN, action_button, bar_button, bar_icons,
    bar_reload_button, icon_only, refresh_button,
};
pub use controls::{choice, choices, layout_toggle, sort_menu, tab, tab_bar, toggle, toolbar};
pub use dialogs::{
    confirm_removal, dialog_body_height, dialog_title, field, form_footer, open_dialog,
    open_form_dialog,
};
pub use glass::{
    Glassy, accent, accent_edge, accent_outline, accent_sheen, chosen, frosted, glass, lit,
    prepare as prepare_glass, pressed, sheen, tinted,
};
pub use titles::{
    block_title, empty_state, fact_card, group_heading, page_header, platform_header,
    section_heading, section_row, section_title,
};

use gpui_kit::component::{skeleton::Skeleton, v_flex};
use gpui_kit::{prelude::*, *};

use crate::theme;

/// A pulsing block that holds the place of something still loading, so it does not pop in.
pub fn placeholder() -> Skeleton {
    Skeleton::new().rounded(theme::RADIUS_SM)
}

/// A block of glass that groups related content.
pub fn panel() -> Div {
    glass(v_flex().p_5().gap_4().rounded(theme::RADIUS_XL))
}

mod button;
pub use button::Button;
