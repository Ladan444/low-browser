//! Bounded, local home media. Untrusted original files never reach a WebView
//! or persistent settings: decode on the native side and encode PNG pixels.
//! No path, filename, metadata, user URLs, executable formats, or audio.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{codecs::png::PngEncoder, ColorType, ImageEncoder, ImageFormat, ImageReader, Limits};
use serde::{de::Error as _, Deserialize, Deserializer, Serialize};
use std::io::{Cursor, Write};
use std::num::NonZeroU64;

const MAX_SOURCE: usize = 2 * 1024 * 1024;
const MAX_ENCODED: usize = 1024 * 1024;
const MAX_STATIC_W: u32 = 1280;
const MAX_STATIC_H: u32 = 960;
const MAX_GIF_W: u32 = 320;
const MAX_GIF_H: u32 = 240;
const MAX_FRAMES: usize = 24;
const MAX_GIF_PIXELS: usize = 3 * 1024 * 1024 / 4;
const MIN_DELAY: u32 = 100;
const MAX_DELAY: u32 = 10_000;

type MediaResult<T> = Result<T, &'static str>;
const INVALID: &str = "Некорректное или неподдерживаемое изображение.";
const TOO_LARGE: &str = "Изображение превышает безопасные ограничения LOW.";

fn dimensions_ok(w: u32, h: u32, max_w: u32, max_h: u32) -> bool {
    w > 0 && h > 0 && w <= max_w && h <= max_h
}

fn decode_base64(value: &str, max: usize) -> MediaResult<Vec<u8>> {
    if value.is_empty() || value.len() > max.div_ceil(3) * 4 {
        return Err(TOO_LARGE);
    }
    let bytes = STANDARD.decode(value).map_err(|_| INVALID)?;
    if bytes.is_empty() || bytes.len() > max {
        return Err(TOO_LARGE);
    }
    Ok(bytes)
}

fn png_dimensions(bytes: &[u8]) -> MediaResult<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.len() < 33 {
        return Err(INVALID);
    }
    let mut at = 8;
    let mut dimensions = None;
    let mut has_data = false;
    while at < bytes.len() {
        let header = bytes.get(at..at + 8).ok_or(INVALID)?;
        let len = u32::from_be_bytes(header[..4].try_into().map_err(|_| INVALID)?) as usize;
        let kind = &header[4..];
        let end = at
            .checked_add(12)
            .and_then(|n| n.checked_add(len))
            .ok_or(INVALID)?;
        let chunk = bytes.get(at + 8..end - 4).ok_or(INVALID)?;
        let crc = bytes.get(end - 4..end).ok_or(INVALID)?;
        if crc32fast::hash(&bytes[at + 4..end - 4]).to_be_bytes() != crc {
            return Err(INVALID);
        }
        if dimensions.is_none() && kind != b"IHDR" {
            return Err(INVALID);
        }
        match kind {
            b"IHDR" if dimensions.is_none() && chunk.len() == 13 => {
                dimensions = Some((
                    u32::from_be_bytes(chunk[0..4].try_into().map_err(|_| INVALID)?),
                    u32::from_be_bytes(chunk[4..8].try_into().map_err(|_| INVALID)?),
                ));
            }
            b"IHDR" => return Err(INVALID),
            b"IDAT" => has_data = true,
            // Animated PNG and compressed ancillary metadata are not needed.
            // Reject before a decoder allocates their uncompressed payload.
            b"acTL" | b"fcTL" | b"fdAT" | b"iCCP" | b"zTXt" | b"iTXt" => return Err(INVALID),
            b"IEND" if len == 0 && has_data && end == bytes.len() => {
                return dimensions.ok_or(INVALID)
            }
            b"IEND" => return Err(INVALID),
            _ => (),
        }
        at = end;
    }
    Err(INVALID)
}

fn jpeg_dimensions(bytes: &[u8]) -> MediaResult<(u32, u32)> {
    if !bytes.starts_with(&[0xff, 0xd8]) || !bytes.ends_with(&[0xff, 0xd9]) {
        return Err(INVALID);
    }
    // Read the bounded header only, before handing pixels to the decoder.
    let mut at = 2;
    while at < bytes.len() {
        if bytes.get(at) != Some(&0xff) {
            return Err(INVALID);
        }
        while bytes.get(at) == Some(&0xff) {
            at += 1;
        }
        let marker = *bytes.get(at).ok_or(INVALID)?;
        at += 1;
        if matches!(marker, 0x00 | 0xd8 | 0xd9 | 0xda | 0x01 | 0xd0..=0xd7) {
            return Err(INVALID);
        }
        let len = u16::from_be_bytes(
            bytes
                .get(at..at + 2)
                .ok_or(INVALID)?
                .try_into()
                .map_err(|_| INVALID)?,
        ) as usize;
        if len < 2 {
            return Err(INVALID);
        }
        let end = at.checked_add(len).ok_or(INVALID)?;
        let segment = bytes.get(at + 2..end).ok_or(INVALID)?;
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            if segment.len() < 6 {
                return Err(INVALID);
            }
            return Ok((
                u16::from_be_bytes([segment[3], segment[4]]) as u32,
                u16::from_be_bytes([segment[1], segment[2]]) as u32,
            ));
        }
        at = end;
    }
    Err(INVALID)
}

fn decode_static(bytes: &[u8], max_w: u32, max_h: u32) -> MediaResult<image::RgbaImage> {
    let (format, (w, h)) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        (ImageFormat::Png, png_dimensions(bytes)?)
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        (ImageFormat::Jpeg, jpeg_dimensions(bytes)?)
    } else {
        return Err(INVALID);
    };
    if !dimensions_ok(w, h, max_w, max_h) {
        return Err(TOO_LARGE);
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(max_w);
    limits.max_image_height = Some(max_h);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader.decode().map_err(|_| INVALID)?.into_rgba8();
    if pixels.dimensions() != (w, h) {
        return Err(INVALID);
    }
    Ok(pixels)
}

struct CappedWriter {
    bytes: Vec<u8>,
    limit: usize,
}
impl Write for CappedWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other("home media output limit"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PngImage {
    width: u32,
    height: u32,
    png: String,
}

impl PngImage {
    fn encode(pixels: &image::RgbaImage, limit: usize) -> MediaResult<Self> {
        let mut writer = CappedWriter {
            bytes: Vec::new(),
            limit,
        };
        PngEncoder::new(&mut writer)
            .write_image(
                pixels.as_raw(),
                pixels.width(),
                pixels.height(),
                ColorType::Rgba8.into(),
            )
            .map_err(|_| TOO_LARGE)?;
        Ok(Self {
            width: pixels.width(),
            height: pixels.height(),
            png: STANDARD.encode(writer.bytes),
        })
    }

    fn sanitize(self, max_w: u32, max_h: u32, limit: usize) -> MediaResult<Self> {
        if !dimensions_ok(self.width, self.height, max_w, max_h) {
            return Err(TOO_LARGE);
        }
        let bytes = decode_base64(&self.png, limit)?;
        if png_dimensions(&bytes)? != (self.width, self.height) {
            return Err(INVALID);
        }
        let pixels = decode_static(&bytes, max_w, max_h)?;
        Self::encode(&pixels, limit)
    }

    fn decoded_len(&self) -> usize {
        // Canonical padded base64; no allocation.
        self.png.len() / 4 * 3
            - self
                .png
                .as_bytes()
                .iter()
                .rev()
                .take_while(|&&b| b == b'=')
                .count()
    }
    fn uri(&self) -> String {
        format!("data:image/png;base64,{}", self.png)
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Backdrop {
    Color { color: String },
    Image { image: PngImage },
}

#[derive(Clone, Serialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct HomeBackdrop(Backdrop);

impl HomeBackdrop {
    pub fn from_color(color: &str) -> MediaResult<Self> {
        let bytes = color.as_bytes();
        if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
            return Err(INVALID);
        }
        Ok(Self(Backdrop::Color {
            color: color.to_ascii_lowercase(),
        }))
    }
    pub fn from_image(encoded: &str) -> MediaResult<Self> {
        let bytes = decode_base64(encoded, MAX_SOURCE)?;
        let pixels = decode_static(&bytes, MAX_STATIC_W, MAX_STATIC_H)?;
        // Canonical bounded PNG, with a smaller fallback for large photos.
        let image = PngImage::encode(&pixels, MAX_ENCODED).or_else(|_| {
            let resized = image::DynamicImage::ImageRgba8(pixels)
                .thumbnail(640, 480)
                .to_rgba8();
            PngImage::encode(&resized, MAX_ENCODED)
        })?;
        Ok(Self(Backdrop::Image { image }))
    }
    pub fn css(&self) -> String {
        match &self.0 {
            Backdrop::Color { color } => format!("background-color:{color}"),
            Backdrop::Image { image } => format!("background-image:url('{}')", image.uri()),
        }
    }
    pub fn color(&self) -> Option<&str> {
        match &self.0 {
            Backdrop::Color { color } => Some(color),
            _ => None,
        }
    }
    pub fn image_data(&self) -> Option<String> {
        match &self.0 {
            Backdrop::Image { image } => Some(image.uri()),
            _ => None,
        }
    }
}
impl<'de> Deserialize<'de> for HomeBackdrop {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Backdrop::deserialize(d)? {
            Backdrop::Color { color } => Self::from_color(&color).map_err(D::Error::custom),
            Backdrop::Image { image } => image
                .sanitize(MAX_STATIC_W, MAX_STATIC_H, MAX_ENCODED)
                .map(|image| Self(Backdrop::Image { image }))
                .map_err(D::Error::custom),
        }
    }
}

// Preflight the complete GIF block stream before constructing the decoder.
// The strict decoder then verifies LZW and rectangle consistency again.
fn skip_subblocks(bytes: &[u8], at: &mut usize) -> MediaResult<()> {
    loop {
        let len = *bytes.get(*at).ok_or(INVALID)? as usize;
        *at += 1;
        if len == 0 {
            return Ok(());
        }
        *at = at.checked_add(len).ok_or(INVALID)?;
        if *at > bytes.len() {
            return Err(INVALID);
        }
    }
}
fn gif_structure(bytes: &[u8]) -> MediaResult<(u32, u32, usize)> {
    if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) || bytes.len() < 13 {
        return Err(INVALID);
    }
    let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
    let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
    if !dimensions_ok(w, h, MAX_GIF_W, MAX_GIF_H) {
        return Err(TOO_LARGE);
    }
    let color_table = |packed: u8| {
        if packed & 0x80 != 0 {
            3usize * (1usize << ((packed & 7) + 1))
        } else {
            0
        }
    };
    let mut at = 13 + color_table(bytes[10]);
    let mut frames = 0usize;
    loop {
        let block = *bytes.get(at).ok_or(INVALID)?;
        at += 1;
        match block {
            0x3b if at == bytes.len() && frames > 0 => return Ok((w, h, frames)),
            0x21 => {
                let label = *bytes.get(at).ok_or(INVALID)?;
                at += 1;
                // Plain-text frames are not part of this bounded image-only subset.
                if label == 0x01 {
                    return Err(INVALID);
                }
                if label == 0xf9 {
                    // Graphic control has exactly one four-byte subblock.
                    if bytes.get(at) != Some(&4) || bytes.get(at + 5) != Some(&0) {
                        return Err(INVALID);
                    }
                    at += 6;
                } else {
                    if label == 0xff && bytes.get(at) != Some(&11) {
                        return Err(INVALID);
                    }
                    skip_subblocks(bytes, &mut at)?;
                }
            }
            0x2c => {
                let rect = bytes.get(at..at + 9).ok_or(INVALID)?;
                let left = u16::from_le_bytes([rect[0], rect[1]]) as u32;
                let top = u16::from_le_bytes([rect[2], rect[3]]) as u32;
                let fw = u16::from_le_bytes([rect[4], rect[5]]) as u32;
                let fh = u16::from_le_bytes([rect[6], rect[7]]) as u32;
                if fw == 0 || fh == 0 || left + fw > w || top + fh > h {
                    return Err(INVALID);
                }
                frames += 1;
                if frames > MAX_FRAMES || frames * (w as usize) * (h as usize) > MAX_GIF_PIXELS {
                    return Err(TOO_LARGE);
                }
                at += 9 + color_table(rect[8]);
                if !matches!(bytes.get(at), Some(2..=8)) {
                    return Err(INVALID);
                }
                at += 1;
                if bytes.get(at) == Some(&0) {
                    return Err(INVALID);
                }
                skip_subblocks(bytes, &mut at)?;
            }
            _ => return Err(INVALID),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PortalFrame {
    image: PngImage,
    delay_ms: u32,
}
#[derive(Clone, Serialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct HomeAnimation(Vec<PortalFrame>);

impl HomeAnimation {
    pub fn from_gif(encoded: &str) -> MediaResult<Self> {
        let bytes = decode_base64(encoded, MAX_SOURCE)?;
        let (w, h, count) = gif_structure(&bytes)?;
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        options.check_frame_consistency(true);
        options.check_lzw_end_code(true);
        options.set_memory_limit(gif::MemoryLimit::Bytes(
            NonZeroU64::new(u64::from(w) * u64::from(h) * 4).ok_or(INVALID)?,
        ));
        let mut decoder = options.read_info(Cursor::new(bytes)).map_err(|_| INVALID)?;
        if (u32::from(decoder.width()), u32::from(decoder.height())) != (w, h) {
            return Err(INVALID);
        }
        let mut canvas = image::RgbaImage::new(w, h);
        let mut frames = Vec::with_capacity(count);
        let mut remaining = MAX_ENCODED;
        while let Some(frame) = decoder.read_next_frame().map_err(|_| INVALID)? {
            if frames.len() >= count {
                return Err(INVALID);
            }
            let (left, top, fw, fh) = (
                u32::from(frame.left),
                u32::from(frame.top),
                u32::from(frame.width),
                u32::from(frame.height),
            );
            if fw == 0
                || fh == 0
                || left + fw > w
                || top + fh > h
                || frame.buffer.len() != fw as usize * fh as usize * 4
            {
                return Err(INVALID);
            }
            let previous = if frame.dispose == gif::DisposalMethod::Previous {
                Some(canvas.clone())
            } else {
                None
            };
            for (i, rgba) in frame.buffer.chunks_exact(4).enumerate() {
                if rgba[3] != 0 {
                    let x = left + (i as u32 % fw);
                    let y = top + (i as u32 / fw);
                    canvas.put_pixel(x, y, image::Rgba([rgba[0], rgba[1], rgba[2], rgba[3]]));
                }
            }
            let image = PngImage::encode(&canvas, remaining)?;
            remaining = remaining
                .checked_sub(image.decoded_len())
                .ok_or(TOO_LARGE)?;
            let delay_ms = (u32::from(frame.delay) * 10).clamp(MIN_DELAY, MAX_DELAY);
            frames.push(PortalFrame { image, delay_ms });
            // Transparent portal canvas; disposal Background clears only the
            // frame rectangle, Previous restores the canvas before painting.
            match frame.dispose {
                gif::DisposalMethod::Background => {
                    for y in top..top + fh {
                        for x in left..left + fw {
                            canvas.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
                        }
                    }
                }
                gif::DisposalMethod::Previous => canvas = previous.ok_or(INVALID)?,
                _ => (),
            }
        }
        if frames.len() != count {
            return Err(INVALID);
        }
        Ok(Self(frames))
    }

    pub fn first_uri(&self) -> String {
        self.0[0].image.uri()
    }
    pub fn size(&self) -> (u32, u32) {
        (self.0[0].image.width, self.0[0].image.height)
    }
    pub fn frame_count(&self) -> usize {
        self.0.len()
    }
    pub fn frames_json(&self) -> String {
        // Only canonical base64 and numeric delays are emitted into the internal page.
        let frames: Vec<_> = self.0.iter().map(|f| (&f.image.png, f.delay_ms)).collect();
        serde_json::to_string(&frames).unwrap_or_else(|_| "[]".into())
    }
}

impl<'de> Deserialize<'de> for HomeAnimation {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let frames = Vec::<PortalFrame>::deserialize(d)?;
        fn sanitize(frames: Vec<PortalFrame>) -> MediaResult<HomeAnimation> {
            if frames.is_empty() || frames.len() > MAX_FRAMES {
                return Err(TOO_LARGE);
            }
            let (w, h) = (frames[0].image.width, frames[0].image.height);
            if !dimensions_ok(w, h, MAX_GIF_W, MAX_GIF_H)
                || frames.len() * w as usize * h as usize > MAX_GIF_PIXELS
            {
                return Err(TOO_LARGE);
            }
            let mut remaining = MAX_ENCODED;
            let mut safe = Vec::with_capacity(frames.len());
            for frame in frames {
                if (frame.image.width, frame.image.height) != (w, h)
                    || !(MIN_DELAY..=MAX_DELAY).contains(&frame.delay_ms)
                {
                    return Err(INVALID);
                }
                let image = frame.image.sanitize(MAX_GIF_W, MAX_GIF_H, remaining)?;
                remaining = remaining
                    .checked_sub(image.decoded_len())
                    .ok_or(TOO_LARGE)?;
                safe.push(PortalFrame {
                    image,
                    delay_ms: frame.delay_ms,
                });
            }
            Ok(HomeAnimation(safe))
        }
        sanitize(frames).map_err(D::Error::custom)
    }
}

#[cfg(test)]
pub(crate) fn synthetic_gif_fixture() -> String {
    STANDARD.encode(tests::gif_fixture(4))
}
#[cfg(test)]
pub(crate) fn synthetic_png_fixture() -> String {
    STANDARD.encode(tests::static_png())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    pub(super) fn static_png() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(8, 6, image::Rgba([1, 2, 3, 255]));
        let safe = PngImage::encode(&image, MAX_ENCODED).unwrap();
        STANDARD.decode(safe.png).unwrap()
    }
    pub(super) fn gif_fixture(count: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let palette = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
            let mut writer = gif::Encoder::new(&mut bytes, 3, 2, &palette).unwrap();
            writer.set_repeat(gif::Repeat::Infinite).unwrap();
            let first = gif::Frame {
                width: 3,
                height: 2,
                delay: 1,
                dispose: gif::DisposalMethod::Keep,
                buffer: Cow::Owned(vec![1; 6]),
                ..Default::default()
            };
            writer.write_frame(&first).unwrap();
            for index in 1..count {
                let frame = match index {
                    1 => gif::Frame {
                        width: 1,
                        height: 1,
                        left: 0,
                        top: 0,
                        delay: 20,
                        dispose: gif::DisposalMethod::Previous,
                        buffer: Cow::Owned(vec![2]),
                        ..Default::default()
                    },
                    2 => gif::Frame {
                        width: 1,
                        height: 1,
                        left: 1,
                        top: 0,
                        delay: 30,
                        dispose: gif::DisposalMethod::Background,
                        buffer: Cow::Owned(vec![3]),
                        ..Default::default()
                    },
                    _ => gif::Frame {
                        width: 2,
                        height: 1,
                        left: 1,
                        top: 0,
                        delay: u16::MAX,
                        transparent: Some(0),
                        dispose: gif::DisposalMethod::Keep,
                        buffer: Cow::Owned(vec![0, 2]),
                        ..Default::default()
                    },
                };
                writer.write_frame(&frame).unwrap();
            }
        }
        bytes
    }
    #[test]
    fn bounded_static_media_roundtrip_and_strict_validation() {
        let color = HomeBackdrop::from_color("#aAbBcC").unwrap();
        assert_eq!(color.css(), "background-color:#aabbcc");
        assert!(HomeBackdrop::from_color("red; background:url(https://fixture.invalid)").is_err());
        let original = static_png();
        let image = HomeBackdrop::from_image(&STANDARD.encode(&original)).unwrap();
        assert!(image
            .css()
            .starts_with("background-image:url('data:image/png;base64,"));
        let disk = serde_json::to_string(&image).unwrap();
        assert!(!disk.contains("filename") && !disk.contains("https://"));
        let restored: HomeBackdrop = serde_json::from_str(&disk).unwrap();
        assert!(image == restored);
        let mut forged: serde_json::Value = serde_json::from_str(&disk).unwrap();
        forged["image"]["width"] = serde_json::json!(127);
        assert!(serde_json::from_value::<HomeBackdrop>(forged).is_err());
        let mut crc_bad = original.clone();
        crc_bad[29] ^= 1;
        assert!(HomeBackdrop::from_image(&STANDARD.encode(crc_bad)).is_err());
        let mut huge = original.clone();
        huge[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        let crc = crc32fast::hash(&huge[12..29]).to_be_bytes();
        huge[29..33].copy_from_slice(&crc);
        assert!(HomeBackdrop::from_image(&STANDARD.encode(huge)).is_err());
        assert!(
            HomeBackdrop::from_image(&STANDARD.encode(&original[..original.len() - 1])).is_err()
        );
        assert!(HomeBackdrop::from_image(
            &STANDARD.encode(b"<svg><script>alert(1)</script></svg>")
        )
        .is_err());
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&[10, 20, 30].repeat(16), 4, 4, ColorType::Rgb8.into())
            .unwrap();
        assert!(HomeBackdrop::from_image(&STANDARD.encode(&jpeg)).is_ok());
        assert!(HomeBackdrop::from_image(&STANDARD.encode(&jpeg[..jpeg.len() - 1])).is_err());
        assert!(HomeBackdrop::from_image(&"A".repeat(MAX_SOURCE.div_ceil(3) * 4 + 4)).is_err());
    }

    #[test]
    fn bounded_gif_composes_disposal_and_transparency_without_original() {
        let original = gif_fixture(4);
        let animation = HomeAnimation::from_gif(&STANDARD.encode(&original)).unwrap();
        assert_eq!(animation.size(), (3, 2));
        assert_eq!(animation.frame_count(), 4);
        assert_eq!(animation.0[0].delay_ms, MIN_DELAY);
        assert_eq!(animation.0[1].delay_ms, 200);
        assert_eq!(animation.0[3].delay_ms, MAX_DELAY);
        let decoded: Vec<_> = animation
            .0
            .iter()
            .map(|f| {
                decode_static(
                    &STANDARD.decode(&f.image.png).unwrap(),
                    MAX_GIF_W,
                    MAX_GIF_H,
                )
                .unwrap()
            })
            .collect();
        assert_eq!(decoded[0].get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded[1].get_pixel(0, 0).0, [0, 255, 0, 255]);
        assert_eq!(decoded[2].get_pixel(0, 0).0, [255, 0, 0, 255]); // Previous restored
        assert_eq!(decoded[2].get_pixel(1, 0).0, [0, 0, 255, 255]);
        assert_eq!(decoded[3].get_pixel(1, 0).0, [0, 0, 0, 0]); // Background cleared; transparent pixel skipped
        assert_eq!(decoded[3].get_pixel(2, 0).0, [0, 255, 0, 255]);
        let disk = serde_json::to_string(&animation).unwrap();
        assert!(!disk.contains(&STANDARD.encode(&original)));
        let restored: HomeAnimation = serde_json::from_str(&disk).unwrap();
        assert!(animation == restored);
        let mut forged: serde_json::Value = serde_json::from_str(&disk).unwrap();
        forged[0]["delay_ms"] = serde_json::json!(1);
        assert!(serde_json::from_value::<HomeAnimation>(forged).is_err());
    }

    #[test]
    fn gif_preflight_rejects_malformed_oversized_and_too_many_frames() {
        let original = gif_fixture(4);
        assert!(
            HomeAnimation::from_gif(&STANDARD.encode(&original[..original.len() - 1])).is_err()
        );
        let mut appended = original.clone();
        appended.push(0x3b);
        assert!(HomeAnimation::from_gif(&STANDARD.encode(appended)).is_err());
        let mut huge = original.clone();
        huge[6..8].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(HomeAnimation::from_gif(&STANDARD.encode(huge)).is_err());
        assert!(HomeAnimation::from_gif(&STANDARD.encode(gif_fixture(MAX_FRAMES + 1))).is_err());
        let mut no_image = b"GIF89a\x01\0\x01\0\0\0\0".to_vec();
        no_image.push(0x3b);
        assert!(HomeAnimation::from_gif(&STANDARD.encode(no_image)).is_err());
    }
}
