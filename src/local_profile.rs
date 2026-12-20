use std::{
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{Image, ImageFormat};

const MAX_BYTES: u64 = 10 * 1024 * 1024;

fn photo_path() -> io::Result<PathBuf> {
    Ok(crate::accounts::root()?.join("profile-photo.png"))
}

pub(crate) fn load_photo() -> Option<Arc<Image>> {
    let bytes = fs::read(photo_path().ok()?).ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
}

pub(crate) enum ProfileError {
    InvalidEmail,
    Save(io::Error),
    Photo(PhotoError),
}

impl ProfileError {
    pub(crate) fn localized(&self, language: crate::i18n::Language) -> String {
        use crate::i18n::message;

        match self {
            Self::InvalidEmail => message!(language, "invalidEmail"),
            Self::Save(error) => {
                message!(language, "profileSaveFailed", detail = error.to_string())
            }
            Self::Photo(error) => error.localized(language),
        }
    }
}

pub(crate) enum PhotoError {
    TooLarge,
    UnsupportedFormat,
    Other(String),
}

impl From<io::Error> for PhotoError {
    fn from(error: io::Error) -> Self {
        Self::Other(error.to_string())
    }
}

impl PhotoError {
    pub(crate) fn localized(&self, language: crate::i18n::Language) -> String {
        use crate::i18n::message;

        match self {
            Self::TooLarge => message!(language, "photoTooLarge"),
            Self::UnsupportedFormat => message!(language, "invalidPhotoFormat"),
            Self::Other(detail) => {
                message!(language, "profilePhotoFailed", detail = detail.as_str())
            }
        }
    }
}

pub(crate) fn import_photo(path: &Path) -> Result<Arc<Image>, PhotoError> {
    let bytes = normalize_photo(fs::File::open(path)?)?;
    crate::accounts::write_atomic(&photo_path()?, &bytes)?;
    Ok(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
}

pub(crate) fn normalize_photo(reader: impl Read) -> Result<Vec<u8>, PhotoError> {
    let mut bytes = Vec::new();
    reader.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(PhotoError::TooLarge);
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return Err(PhotoError::UnsupportedFormat);
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let photo = reader
        .decode()
        .map_err(io::Error::other)?
        .thumbnail(256, 256);
    let mut png = Cursor::new(Vec::new());
    photo
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(io::Error::other)?;
    Ok(png.into_inner())
}

pub(crate) fn remove_photo() -> io::Result<()> {
    match fs::remove_file(photo_path()?) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
