use std::{borrow::Cow, sync::Arc};

use gpui_icons::{LucideAssetSource, LucideIcon};
use gpui_kit::{
    App, Asset, AssetSource, DevicePixels, ImageCacheError, Img, ObjectFit, RenderImage, Rems,
    Result, SharedString, Styled, StyledImage, SvgSize, Window, assets::Assets, img, size,
};

pub(crate) struct AngelosAssets;

/// Rasterize at the displayed size instead of sampling the SVG's intrinsic bitmap.
pub(crate) fn provider_logo(path: &'static str, mark_size: Rems) -> Img {
    img(move |window: &mut Window, cx: &mut App| {
        let logical_width = mark_size.to_pixels(window.rem_size()).as_f32();
        let width = (logical_width * window.scale_factor()).round().max(1.) as i32;
        window.use_asset::<ProviderLogoAsset>(&(path, width), cx)
    })
    .object_fit(ObjectFit::Contain)
    .size(mark_size)
}

struct ProviderLogoAsset;

impl Asset for ProviderLogoAsset {
    type Source = (&'static str, i32);
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let (path, width) = source;
        let assets = cx.asset_source().clone();
        let renderer = cx.svg_renderer();
        async move {
            let bytes = assets
                .load(path)?
                .ok_or_else(|| ImageCacheError::Asset(format!("Missing logo: {path}").into()))?;
            let svg = renderer.parse_svg(&bytes)?;
            let pixels = DevicePixels(width);
            Ok(renderer.render_parsed(&svg, SvgSize::Size(size(pixels, pixels)))?)
        }
    }
}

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
