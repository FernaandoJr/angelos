use std::{borrow::Cow, sync::Arc};

use gpui_icons::{LucideAssetSource, LucideIcon};
use gpui_kit::{
    App, Asset, AssetSource, DevicePixels, ImageCacheError, Img, ObjectFit, Rems, RenderImage,
    Result, SharedString, Styled, StyledImage, SvgSize, Window, assets::Assets, img, size,
};

pub(crate) struct AngelosAssets;

const FLAGS: [(&str, &[u8]); 10] = [
    ("flags/gb.svg", include_bytes!("../assets/flags/gb.svg")),
    ("flags/br.svg", include_bytes!("../assets/flags/br.svg")),
    ("flags/fr.svg", include_bytes!("../assets/flags/fr.svg")),
    ("flags/it.svg", include_bytes!("../assets/flags/it.svg")),
    ("flags/es.svg", include_bytes!("../assets/flags/es.svg")),
    ("flags/ru.svg", include_bytes!("../assets/flags/ru.svg")),
    ("flags/de.svg", include_bytes!("../assets/flags/de.svg")),
    ("flags/jp.svg", include_bytes!("../assets/flags/jp.svg")),
    ("flags/cn.svg", include_bytes!("../assets/flags/cn.svg")),
    ("flags/id.svg", include_bytes!("../assets/flags/id.svg")),
];

pub(crate) fn language_flag(language: crate::i18n::Language) -> Img {
    let (path, _) = FLAGS[language as usize];
    svg_image(path, Rems(1.), Rems(0.75))
}

/// Rasterize at the displayed size instead of sampling the SVG's intrinsic bitmap.
pub(crate) fn provider_logo(path: &'static str, mark_size: Rems, light: bool) -> Img {
    let path = if light {
        match path {
            "icons/angelos-openai.svg" => "icons/angelos-openai-light.svg",
            "icons/angelos-opencode.svg" => "icons/angelos-opencode-light.svg",
            "icons/angelos-grok.svg" => "icons/angelos-grok-light.svg",
            "icons/angelos-copilot.svg" => "icons/angelos-copilot-light.svg",
            path => path,
        }
    } else {
        path
    };
    svg_image(path, mark_size, mark_size)
}

fn svg_image(path: &'static str, width: Rems, height: Rems) -> Img {
    img(move |window: &mut Window, cx: &mut App| {
        let pixels = |length: Rems| {
            (length.to_pixels(window.rem_size()).as_f32() * window.scale_factor())
                .round()
                .max(1.) as i32
        };
        window.use_asset::<SvgImageAsset>(&(path, pixels(width), pixels(height)), cx)
    })
    .object_fit(ObjectFit::Contain)
    .w(width)
    .h(height)
    .flex_shrink_0()
}

struct SvgImageAsset;

impl Asset for SvgImageAsset {
    type Source = (&'static str, i32, i32);
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let (path, width, height) = source;
        let assets = cx.asset_source().clone();
        let renderer = cx.svg_renderer();
        async move {
            let bytes = assets
                .load(path)?
                .ok_or_else(|| ImageCacheError::Asset(format!("Missing logo: {path}").into()))?;
            let svg = renderer.parse_svg(&bytes)?;
            let pixels = size(DevicePixels(width), DevicePixels(height));
            Ok(renderer.render_parsed(&svg, SvgSize::Size(pixels))?)
        }
    }
}

impl AssetSource for AngelosAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = FLAGS.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        let light_logo: Option<(&str, &str)> = match path {
            "icons/angelos-openai-light.svg" => {
                Some((include_str!("../assets/openai.svg"), "#fff"))
            }
            "icons/angelos-grok-light.svg" => Some((include_str!("../assets/grok.svg"), "#eeeeee")),
            "icons/angelos-copilot-light.svg" => {
                Some((include_str!("../assets/copilot.svg"), "#eeeeee"))
            }
            "icons/angelos-opencode-light.svg" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../assets/opencode-light.svg"
                ))));
            }
            _ => None,
        };
        if let Some((source, fill)) = light_logo {
            return Ok(Some(Cow::Owned(
                source.replace(fill, "#222222").into_bytes(),
            )));
        }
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
