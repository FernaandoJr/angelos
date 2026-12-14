use std::borrow::Cow;

use gpui_icons::{LucideAssetSource, LucideIcon};
use gpui_kit::{AssetSource, Result, SharedString, assets::Assets};

pub(crate) struct AngelosAssets;

impl AssetSource for AngelosAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // Providers ship their own icons, so new adapters need no change here.
        for adapter in crate::provider::registry().adapters() {
            let icon = adapter.icon();
            if let Some(bytes) = icon.bytes.filter(|_| icon.path == path) {
                return Ok(Some(Cow::Borrowed(bytes)));
            }
        }
        // The kit's title bar requests its own names for the caption controls.
        let caption = match path {
            "icons/window-minimize.svg" => Some(LucideIcon::Minus),
            "icons/window-maximize.svg" => Some(LucideIcon::Square),
            "icons/window-restore.svg" => Some(LucideIcon::Copy),
            "icons/window-close.svg" => Some(LucideIcon::X),
            _ => None,
        };
        let path = caption.map(LucideIcon::asset_path).unwrap_or(path);
        match LucideAssetSource.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        if path.starts_with("icons/lucide") {
            LucideAssetSource.list(path)
        } else {
            Assets.list(path)
        }
    }
}
