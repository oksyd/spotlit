use std::path::Path;

use image::{DynamicImage, ImageReader, imageops::FilterType};
use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

const MAX_PREVIEW_WIDTH: u32 = 3840;
const MAX_PREVIEW_HEIGHT: u32 = 2160;
const MAX_THUMBNAIL_WIDTH: u32 = 176;
const MAX_THUMBNAIL_HEIGHT: u32 = 104;

#[derive(Clone)]
pub(crate) enum DecodedPreviewImage {
    Rgb(SharedPixelBuffer<Rgb8Pixel>),
    Rgba(SharedPixelBuffer<Rgba8Pixel>),
}

impl DecodedPreviewImage {
    fn from_image(image: DynamicImage) -> Self {
        let (width, height) = (image.width(), image.height());
        // JPEGs can go straight to Slint without expanding every pixel to RGBA.
        match image {
            DynamicImage::ImageRgb8(rgb) => Self::Rgb(SharedPixelBuffer::clone_from_slice(
                rgb.as_raw(),
                width,
                height,
            )),
            other => Self::Rgba(SharedPixelBuffer::clone_from_slice(
                other.into_rgba8().as_raw(),
                width,
                height,
            )),
        }
    }

    pub(crate) fn into_slint_image(self) -> Image {
        match self {
            Self::Rgb(buffer) => Image::from_rgb8(buffer),
            Self::Rgba(buffer) => Image::from_rgba8(buffer),
        }
    }
}

pub(crate) struct DecodedThumbnail {
    pub thumbnail: DecodedPreviewImage,
    pub preview: DecodedPreviewImage,
}

pub(crate) fn decode_display_image(path: &Path) -> Option<DecodedPreviewImage> {
    let image = decode_image(path)?;
    Some(DecodedPreviewImage::from_image(fit(
        image,
        MAX_PREVIEW_WIDTH,
        MAX_PREVIEW_HEIGHT,
    )))
}

pub(crate) fn decode_thumbnail_image(path: &Path) -> Option<DecodedThumbnail> {
    // The on-disk thumbnail is itself a preview. Keep it before reducing it for the list.
    let image = fit(
        decode_image(path)?,
        crate::core::THUMBNAIL_MAX_WIDTH,
        crate::core::THUMBNAIL_MAX_HEIGHT,
    );
    let small = (image.width() > MAX_THUMBNAIL_WIDTH || image.height() > MAX_THUMBNAIL_HEIGHT)
        .then(|| {
            DecodedPreviewImage::from_image(image.resize(
                MAX_THUMBNAIL_WIDTH,
                MAX_THUMBNAIL_HEIGHT,
                FilterType::Triangle,
            ))
        });
    let preview = DecodedPreviewImage::from_image(image);
    Some(DecodedThumbnail {
        thumbnail: small.unwrap_or_else(|| preview.clone()),
        preview,
    })
}

fn fit(image: DynamicImage, width: u32, height: u32) -> DynamicImage {
    if image.width() > width || image.height() > height {
        image.resize(width, height, FilterType::Triangle)
    } else {
        image
    }
}

fn decode_image(path: &Path) -> Option<DynamicImage> {
    ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()
}
