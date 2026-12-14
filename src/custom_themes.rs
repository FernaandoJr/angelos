use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::Path,
};

use gpui_kit::WindowAppearance;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::theme::{Appearance, Colors, ResolvedTheme};

const FORMAT_VERSION: u8 = 1;
const MAX_FILE_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct HexColor(pub u32);

impl TryFrom<String> for HexColor {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let digits = value
            .strip_prefix('#')
            .filter(|value| value.len() == 6 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or("expected a color in #RRGGBB format")?;
        u32::from_str_radix(digits, 16)
            .map(Self)
            .map_err(|_| "expected a color in #RRGGBB format")
    }
}

impl From<HexColor> for String {
    fn from(value: HexColor) -> Self {
        format!("#{:06X}", value.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ColorToken {
    Canvas,
    Chrome,
    Surface,
    Message,
    Hover,
    Selected,
    Border,
    Text,
    Muted,
    Input,
    Primary,
    PrimaryText,
    PrimaryHover,
    PrimaryActive,
    Focus,
    Success,
    Warning,
    Error,
    Link,
}

impl ColorToken {
    pub const ALL: [Self; 19] = [
        Self::Canvas,
        Self::Chrome,
        Self::Surface,
        Self::Message,
        Self::Hover,
        Self::Selected,
        Self::Border,
        Self::Text,
        Self::Muted,
        Self::Input,
        Self::Primary,
        Self::PrimaryText,
        Self::PrimaryHover,
        Self::PrimaryActive,
        Self::Focus,
        Self::Success,
        Self::Warning,
        Self::Error,
        Self::Link,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Canvas => "themeColorCanvas",
            Self::Chrome => "themeColorChrome",
            Self::Surface => "themeColorSurface",
            Self::Message => "themeColorMessage",
            Self::Hover => "themeColorHover",
            Self::Selected => "themeColorSelected",
            Self::Border => "themeColorBorder",
            Self::Text => "themeColorText",
            Self::Muted => "themeColorMuted",
            Self::Input => "themeColorInput",
            Self::Primary => "themeColorPrimary",
            Self::PrimaryText => "themeColorPrimaryText",
            Self::PrimaryHover => "themeColorPrimaryHover",
            Self::PrimaryActive => "themeColorPrimaryActive",
            Self::Focus => "themeColorFocus",
            Self::Success => "themeColorSuccess",
            Self::Warning => "themeColorWarning",
            Self::Error => "themeColorError",
            Self::Link => "themeColorLink",
        }
    }

    pub fn get(self, colors: &Colors) -> u32 {
        match self {
            Self::Canvas => colors.canvas,
            Self::Chrome => colors.chrome,
            Self::Surface => colors.surface,
            Self::Message => colors.message,
            Self::Hover => colors.hover,
            Self::Selected => colors.selected,
            Self::Border => colors.border,
            Self::Text => colors.text,
            Self::Muted => colors.muted,
            Self::Input => colors.input,
            Self::Primary => colors.primary,
            Self::PrimaryText => colors.primary_text,
            Self::PrimaryHover => colors.primary_hover,
            Self::PrimaryActive => colors.primary_active,
            Self::Focus => colors.focus,
            Self::Success => colors.success,
            Self::Warning => colors.warning,
            Self::Error => colors.error,
            Self::Link => colors.link,
        }
    }

    fn set(self, colors: &mut Colors, value: u32) {
        match self {
            Self::Canvas => colors.canvas = value,
            Self::Chrome => colors.chrome = value,
            Self::Surface => colors.surface = value,
            Self::Message => colors.message = value,
            Self::Hover => colors.hover = value,
            Self::Selected => colors.selected = value,
            Self::Border => colors.border = value,
            Self::Text => colors.text = value,
            Self::Muted => colors.muted = value,
            Self::Input => colors.input = value,
            Self::Primary => colors.primary = value,
            Self::PrimaryText => colors.primary_text = value,
            Self::PrimaryHover => colors.primary_hover = value,
            Self::PrimaryActive => colors.primary_active = value,
            Self::Focus => colors.focus = value,
            Self::Success => colors.success = value,
            Self::Warning => colors.warning = value,
            Self::Error => colors.error = value,
            Self::Link => colors.link = value,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TerminalColors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<HexColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<HexColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<HexColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<HexColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ansi: Option<[HexColor; 16]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ThemeFile {
    version: u8,
    pub name: String,
    pub base: Appearance,
    #[serde(default)]
    pub colors: BTreeMap<ColorToken, HexColor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalColors>,
}

impl ThemeFile {
    pub fn new(name: String, base: Appearance) -> Self {
        Self {
            version: FORMAT_VERSION,
            name,
            base,
            colors: BTreeMap::new(),
            terminal: None,
        }
    }

    pub fn valid_name(name: &str) -> bool {
        !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control)
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "theme exceeds 64 KiB",
            ));
        }
        serde_json::from_slice::<Self>(&bytes)?.validate()
    }

    pub fn validate(mut self) -> io::Result<Self> {
        self.name = self.name.trim().to_owned();
        if self.version != FORMAT_VERSION
            || self.base == Appearance::System
            || !Self::valid_name(&self.name)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported theme version, base, or name",
            ));
        }
        Ok(self)
    }

    pub fn resolve(&self) -> ResolvedTheme {
        let mut resolved = ResolvedTheme::builtin(self.base);
        for (&token, color) in &self.colors {
            token.set(&mut resolved.colors, color.0);
        }
        let palette = &mut resolved.terminal;
        palette.background = resolved.colors.canvas;
        palette.foreground = resolved.colors.text;
        palette.selection = Some(resolved.colors.selected);
        if let Some(terminal) = &self.terminal {
            palette.background = terminal
                .background
                .map_or(palette.background, |color| color.0);
            palette.foreground = terminal
                .foreground
                .map_or(palette.foreground, |color| color.0);
            palette.selection = terminal
                .selection
                .map(|color| color.0)
                .or(palette.selection);
            palette.cursor = terminal.cursor.map(|color| color.0).or(palette.cursor);
            if let Some(ansi) = terminal.ansi {
                palette.ansi = ansi.map(|color| color.0);
            }
        }
        resolved.custom_terminal = true;
        resolved
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CustomTheme {
    pub id: Uuid,
    pub file: ThemeFile,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ThemeLibrary {
    pub themes: Vec<CustomTheme>,
    pub active: Option<Uuid>,
    pub light: Option<Uuid>,
    pub dark: Option<Uuid>,
}

impl ThemeLibrary {
    pub fn get(&self, id: Uuid) -> Option<&CustomTheme> {
        self.themes.iter().find(|theme| theme.id == id)
    }

    pub fn migrate_selection(&mut self) {
        if let Some(id) = self.active.take()
            && let Some(theme) = self.get(id)
        {
            let base = theme.file.base;
            self.slot_mut(base).get_or_insert(id);
        }
    }

    pub fn selected(&self, base: Appearance) -> Option<Uuid> {
        if base == Appearance::Light {
            self.light
        } else {
            self.dark
        }
    }

    pub fn select(&mut self, base: Appearance, id: Option<Uuid>) {
        *self.slot_mut(base) = id;
    }

    fn slot_mut(&mut self, base: Appearance) -> &mut Option<Uuid> {
        if base == Appearance::Light {
            &mut self.light
        } else {
            &mut self.dark
        }
    }

    pub fn resolve(&self, appearance: Appearance, system: WindowAppearance) -> ResolvedTheme {
        let base = appearance.resolve(system);
        self.selected(base).and_then(|id| self.get(id)).map_or_else(
            || ResolvedTheme::builtin(base),
            |theme| theme.file.resolve(),
        )
    }

    pub fn remove(&mut self, id: Uuid) {
        self.themes.retain(|theme| theme.id != id);
        for slot in [&mut self.active, &mut self.light, &mut self.dark] {
            if *slot == Some(id) {
                *slot = None;
            }
        }
    }

    pub fn duplicate_name(&self, name: &str, except: Option<Uuid>) -> Option<Uuid> {
        let folded = name.to_lowercase();
        self.themes
            .iter()
            .find(|theme| Some(theme.id) != except && theme.file.name.to_lowercase() == folded)
            .map(|theme| theme.id)
    }
}

pub(crate) fn contrast(first: u32, second: u32) -> f64 {
    fn luminance(color: u32) -> f64 {
        [(16, 0.2126), (8, 0.7152), (0, 0.0722)]
            .into_iter()
            .map(|(shift, weight)| {
                let srgb = f64::from((color >> shift) & 255) / 255.;
                let linear = if srgb <= 0.04045 {
                    srgb / 12.92
                } else {
                    ((srgb + 0.055) / 1.055).powf(2.4)
                };
                linear * weight
            })
            .sum()
    }
    let (first, second) = (luminance(first), luminance(second));
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_files_inherit_and_validate_colors() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("theme.json");
        std::fs::write(
            &path,
            r##"{"version":1,"name":"Paper","base":"light","colors":{"canvas":"#DDCCBB"},"terminal":{"foreground":"#141414"}}"##,
        )?;
        let theme = ThemeFile::read(&path)?;
        let roundtrip: ThemeFile = serde_json::from_slice(&serde_json::to_vec(&theme)?)?;
        let resolved = roundtrip.resolve();
        assert_eq!(resolved.colors.canvas, 0xddccbb);
        assert_eq!(resolved.colors.text, Appearance::Light.colors().text);
        assert_eq!(resolved.terminal.background, 0xddccbb);
        assert_eq!(resolved.terminal.foreground, 0x141414);
        for invalid in [
            r##"{"version":2,"name":"Paper","base":"light"}"##,
            r##"{"version":1,"name":"Paper","base":"system"}"##,
            r##"{"version":1,"name":"Paper","base":"light","colors":{"canvas":"red"}}"##,
            r##"{"version":1,"name":"Paper","base":"light","colors":{"typo":"#DDCCBB"}}"##,
            r##"{"version":1,"name":"Paper","base":"light","terminal":{"ansi":["#FFFFFF"]}}"##,
        ] {
            std::fs::write(&path, invalid)?;
            assert!(ThemeFile::read(&path).is_err(), "{invalid}");
        }
        Ok(())
    }

    #[test]
    fn library_persists_system_assignments_and_removes_dangling_references() {
        let id = Uuid::new_v4();
        let mut file = ThemeFile::new("Paper".into(), Appearance::Light);
        file.colors.insert(ColorToken::Canvas, HexColor(0xeeeeee));
        let library = ThemeLibrary {
            themes: vec![CustomTheme { id, file }],
            active: Some(id),
            light: Some(id),
            dark: None,
        };
        let mut library: ThemeLibrary =
            serde_json::from_slice(&serde_json::to_vec(&library).unwrap()).unwrap();
        assert_eq!(
            library
                .resolve(Appearance::System, WindowAppearance::Light)
                .colors
                .canvas,
            0xeeeeee
        );
        assert_eq!(
            library
                .resolve(Appearance::System, WindowAppearance::Dark)
                .base,
            Appearance::Dark
        );
        let dark_id = Uuid::new_v4();
        let mut dark = ThemeFile::new("Retrowave".into(), Appearance::Dark);
        dark.colors.insert(ColorToken::Canvas, HexColor(0x211333));
        library.themes.push(CustomTheme {
            id: dark_id,
            file: dark,
        });
        library.select(Appearance::Dark, Some(dark_id));
        assert_eq!(
            library
                .resolve(Appearance::Dark, WindowAppearance::Light)
                .colors
                .canvas,
            0x211333
        );
        assert_eq!(
            library
                .resolve(Appearance::System, WindowAppearance::Dark)
                .colors
                .canvas,
            0x211333
        );
        assert_eq!(
            library
                .resolve(Appearance::Light, WindowAppearance::Dark)
                .colors
                .canvas,
            0xeeeeee
        );
        library.remove(id);
        assert_eq!(library.active, None);
        assert_eq!(library.light, None);
        assert_eq!(
            library
                .resolve(Appearance::System, WindowAppearance::Light)
                .colors
                .canvas,
            Appearance::Light.colors().canvas
        );
    }
}
