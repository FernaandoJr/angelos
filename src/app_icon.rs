use std::sync::{Arc, OnceLock};

use gpui_kit::{Image, ImageFormat, Img, ObjectFit, Rems, Styled, StyledImage, img};

pub(crate) const VARIANTS: &[(u8, &[u8])] = &[
    (1, include_bytes!("../assets/app-icons/1.png")),
    (2, include_bytes!("../assets/app-icons/2.png")),
    (3, include_bytes!("../assets/app-icons/3.png")),
    (4, include_bytes!("../assets/app-icons/4.png")),
    (5, include_bytes!("../assets/app-icons/5.png")),
    (6, include_bytes!("../assets/app-icons/6.png")),
    (7, include_bytes!("../assets/app-icons/7.png")),
    (8, include_bytes!("../assets/app-icons/8.png")),
    (9, include_bytes!("../assets/app-icons/9.png")),
    (10, include_bytes!("../assets/app-icons/10.png")),
    (11, include_bytes!("../assets/app-icons/11.png")),
    (12, include_bytes!("../assets/app-icons/12.png")),
    (13, include_bytes!("../assets/app-icons/13.png")),
    (14, include_bytes!("../assets/app-icons/14.png")),
    (15, include_bytes!("../assets/app-icons/15.png")),
    (16, include_bytes!("../assets/app-icons/16.png")),
    (17, include_bytes!("../assets/app-icons/17.png")),
    (18, include_bytes!("../assets/app-icons/18.png")),
    (19, include_bytes!("../assets/app-icons/19.png")),
    (20, include_bytes!("../assets/app-icons/20.png")),
    (21, include_bytes!("../assets/app-icons/21.png")),
    (22, include_bytes!("../assets/app-icons/22.png")),
    (24, include_bytes!("../assets/app-icons/24.png")),
    (25, include_bytes!("../assets/app-icons/25.png")),
    (26, include_bytes!("../assets/app-icons/26.png")),
    (27, include_bytes!("../assets/app-icons/27.png")),
    (28, include_bytes!("../assets/app-icons/28.png")),
    (29, include_bytes!("../assets/app-icons/29.png")),
    (30, include_bytes!("../assets/app-icons/30.png")),
    (31, include_bytes!("../assets/app-icons/31.png")),
    (32, include_bytes!("../assets/app-icons/32.png")),
    (33, include_bytes!("../assets/app-icons/33.png")),
    (34, include_bytes!("../assets/app-icons/34.png")),
    (35, include_bytes!("../assets/app-icons/35.png")),
    (36, include_bytes!("../assets/app-icons/36.png")),
];

pub(crate) const GROUPS: [(&str, &[(u8, &str)]); 4] = [
    (
        "appIconDefault",
        &[(GRAPHITE, "appThemeDark"), (SILVER, "appThemeLight")],
    ),
    (
        "appIconGlass",
        &[
            (1, "appIconRed"),
            (2, "appIconOrange"),
            (3, "appIconGold"),
            (4, "appIconGreen"),
            (5, "appIconTeal"),
            (6, "appIconTurquoise"),
            (7, "appIconCyan"),
            (8, "appIconBlue"),
            (9, "appIconIndigo"),
            (10, "appIconPurple"),
            (11, "appIconPink"),
        ],
    ),
    (
        "appIconNormal",
        &[
            (12, "appIconRed"),
            (13, "appIconOrange"),
            (14, "appIconGold"),
            (15, "appIconGreen"),
            (16, "appIconTeal"),
            (17, "appIconTurquoise"),
            (18, "appIconCyan"),
            (19, "appIconBlue"),
            (20, "appIconIndigo"),
            (21, "appIconPurple"),
            (22, "appIconPink"),
        ],
    ),
    (
        "appThemeDark",
        &[
            (26, "appIconRed"),
            (27, "appIconOrange"),
            (28, "appIconGold"),
            (29, "appIconGreen"),
            (30, "appIconTeal"),
            (31, "appIconTurquoise"),
            (32, "appIconCyan"),
            (33, "appIconBlue"),
            (34, "appIconIndigo"),
            (35, "appIconPurple"),
            (36, "appIconPink"),
        ],
    ),
];

const GRAPHITE: u8 = 24;
const SILVER: u8 = 25;

fn index(id: u8) -> Option<usize> {
    VARIANTS.binary_search_by_key(&id, |(id, _)| *id).ok()
}

pub(crate) fn selected(id: Option<u8>) -> u8 {
    id.filter(|&id| index(id).is_some()).unwrap_or(GRAPHITE)
}

static PREVIEWS: OnceLock<Vec<Arc<Image>>> = OnceLock::new();

pub(crate) fn preview(id: u8, size: Rems) -> Img {
    let images = PREVIEWS.get_or_init(|| {
        VARIANTS
            .iter()
            .map(|(_, bytes)| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec())))
            .collect()
    });
    img(images[index(id).expect("valid app icon")].clone())
        .size(size)
        .object_fit(ObjectFit::Contain)
}

#[cfg(windows)]
pub(crate) fn png(id: u8) -> &'static [u8] {
    VARIANTS[index(id).expect("valid app icon")].1
}

#[cfg(windows)]
pub(crate) fn resource_id(id: u8) -> u16 {
    100 + u16::from(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_to_graphite_and_preserves_explicit_selections() {
        assert_eq!(selected(None), GRAPHITE);
        assert_eq!(selected(Some(0)), GRAPHITE);
        assert_eq!(selected(Some(GRAPHITE)), GRAPHITE);
        assert_eq!(selected(Some(SILVER)), SILVER);
        assert_eq!(selected(Some(12)), 12);
    }

    #[cfg(windows)]
    #[test]
    fn windows_resources_match_the_selectable_icons() {
        let resources = include_str!("../installer/angelos.rc");
        let expected =
            std::iter::once("1 ICON \"assets/angelos.ico\"".to_owned())
                .chain(VARIANTS.iter().map(|&(id, _)| {
                    format!("{} ICON \"assets/app-icons/{id}.ico\"", resource_id(id))
                }))
                .collect::<Vec<_>>();
        assert_eq!(resources.lines().collect::<Vec<_>>(), expected);
        assert_eq!(selected(Some(23)), GRAPHITE);
    }
}
