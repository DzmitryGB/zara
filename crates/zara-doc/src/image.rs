//! Raster images: the pixels of an image object, kept as PNG so a file stays small and an
//! image can be written out again without re-encoding.

use std::fmt;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use zara_render::RenderImage;

use crate::base64;

/// Largest side we accept, in pixels (the renderer's pixmaps are limited to 16 bits).
pub const MAX_IMAGE_SIDE: u32 = 65_535;
/// Most pixels we accept in one image.
pub const MAX_IMAGE_PIXELS: u64 = 400_000_000;

#[derive(Clone)]
pub struct ImageData {
    width: u32,
    height: u32,
    png: Arc<Vec<u8>>,
    /// The renderer's view of the image, made on first use and shared by every clone.
    render: Arc<OnceLock<Arc<RenderImage>>>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    width: u32,
    height: u32,
    /// The PNG, base64 encoded.
    png: String,
}

impl ImageData {
    /// Wrap PNG bytes; fails if they are not a PNG or the size is out of range.
    pub fn from_png(bytes: Vec<u8>) -> Result<Self, String> {
        let reader = png::Decoder::new(std::io::Cursor::new(&bytes))
            .read_info()
            .map_err(|e| format!("not a readable PNG: {e}"))?;
        let (w, h) = (reader.info().width, reader.info().height);
        Self::check_size(w, h)?;
        Ok(Self {
            width: w,
            height: h,
            png: Arc::new(bytes),
            render: Arc::default(),
        })
    }

    /// An image from straight-alpha RGBA pixels (4 bytes each, rows top to bottom).
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Self, String> {
        Self::check_size(width, height)?;
        if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err("the pixel data does not match the size".into());
        }
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        // Speed over size: these are re-encoded from decoded sources and can be huge.
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(rgba).map_err(|e| e.to_string())?;
        drop(w);
        Ok(Self {
            width,
            height,
            png: Arc::new(out),
            render: Arc::default(),
        })
    }

    fn check_size(w: u32, h: u32) -> Result<(), String> {
        if w == 0 || h == 0 {
            return Err("the image is empty".into());
        }
        if w > MAX_IMAGE_SIDE
            || h > MAX_IMAGE_SIDE
            || u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS
        {
            return Err(format!("a {w} x {h} image is too large"));
        }
        Ok(())
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn png_bytes(&self) -> &[u8] {
        &self.png
    }

    /// What the renderer draws; decoding happens lazily, once.
    pub fn render_image(&self) -> Arc<RenderImage> {
        self.render
            .get_or_init(|| Arc::new(RenderImage::new(self.width, self.height, self.png.clone())))
            .clone()
    }
}

impl PartialEq for ImageData {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height && self.png == other.png
    }
}

impl fmt::Debug for ImageData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ImageData({}x{}, {} bytes)",
            self.width,
            self.height,
            self.png.len()
        )
    }
}

impl Serialize for ImageData {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Stored {
            width: self.width,
            height: self.height,
            png: base64::encode(&self.png),
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for ImageData {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let st = Stored::deserialize(d)?;
        let bytes = base64::decode(&st.png).ok_or_else(|| D::Error::custom("bad image data"))?;
        let img = ImageData::from_png(bytes).map_err(D::Error::custom)?;
        if (img.width, img.height) != (st.width, st.height) {
            return Err(D::Error::custom("the image size does not match its data"));
        }
        Ok(img)
    }
}
