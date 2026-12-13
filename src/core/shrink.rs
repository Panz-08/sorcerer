//! Compress images to fit within a maximum file size.
//!
//! The compressor emits JPEG by default and can also write AVIF. It searches
//! for the highest quality that keeps the encoded image under a byte budget
//! and, when even the lowest allowed quality is too large, progressively
//! downscales the image.

use std::io::Write;
use std::path::Path;

use image::DynamicImage;
use image::codecs::avif::AvifEncoder;
use image::codecs::jpeg::JpegEncoder;
use tempfile::NamedTempFile;

use super::error::{Error, Result};
use super::format::Format;
use super::image_ops::{flatten, load_image, resize_image};
use super::options::{Fit, Resize};
use crate::util::human;

/// Smallest allowed short side when downscaling to reach the target.
pub const MIN_SHORT_SIDE: u32 = 64;

/// Knobs for [`shrink_image`] and [`shrink_file`].
#[derive(Debug, Clone)]
pub struct ShrinkOptions {
    /// Encoded output format. JPEG and AVIF support a quality search.
    pub target: Format,
    /// Maximum encoded size in bytes.
    pub max_bytes: u64,
    /// Lowest quality the search may use (1–100).
    pub min_quality: u8,
    /// Optional downscale applied before compression (contain semantics).
    pub max_dim: Option<Resize>,
}

impl ShrinkOptions {
    /// Reject nonsensical values early.
    pub fn validate(&self) -> Result<()> {
        if self.max_bytes == 0 {
            return Err(Error::InvalidOption(
                "maximum size must be greater than zero".to_string(),
            ));
        }
        if self.min_quality == 0 || self.min_quality > 100 {
            return Err(Error::InvalidOption(format!(
                "min quality must be between 1 and 100 (got {})",
                self.min_quality
            )));
        }
        if !matches!(self.target, Format::Jpeg | Format::Avif) {
            return Err(Error::InvalidOption(format!(
                "shrink can only write JPEG or AVIF (got {})",
                self.target.label()
            )));
        }
        Ok(())
    }
}

/// A successful compression result.
#[derive(Debug, Clone)]
pub struct ShrinkOutcome {
    /// Encoded bytes (JPEG or AVIF, depending on the requested target).
    pub data: Vec<u8>,
    /// Quality that was used.
    pub quality: u8,
    /// Final width in pixels.
    pub width: u32,
    /// Final height in pixels.
    pub height: u32,
    /// Scale relative to the source image (1.0 means no downscaling).
    pub scale: f64,
}

impl ShrinkOutcome {
    /// Encoded size in bytes.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Whether the encoded image is empty (never true for a valid JPEG).
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// Parse a human readable byte size.
///
/// Accepts plain bytes (`750000`) as well as binary suffixes: `b`, `k`/`kb`
/// and `m`/`mb` (1024 and 1048576). Matching is case-insensitive and decimals
/// are allowed for the suffixed forms (`1.5mb`).
pub fn parse_size(spec: &str) -> Result<u64> {
    let spec = spec.trim();
    let lower = spec.to_ascii_lowercase();

    let (number, multiplier) = if let Some(rest) = lower.strip_suffix("kb") {
        (rest, 1024u64)
    } else if let Some(rest) = lower.strip_suffix('k') {
        (rest, 1024)
    } else if let Some(rest) = lower.strip_suffix("mb") {
        (rest, 1024 * 1024)
    } else if let Some(rest) = lower.strip_suffix('m') {
        (rest, 1024 * 1024)
    } else if let Some(rest) = lower.strip_suffix('b') {
        (rest, 1)
    } else {
        (lower.as_str(), 1)
    };

    let number = number.trim();
    let valid_digits = !number.is_empty()
        && number.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
        && number.matches('.').count() <= 1;
    if !valid_digits {
        return Err(invalid_size(spec));
    }

    let value: f64 = number.parse().map_err(|_| invalid_size(spec))?;
    if value == 0.0 {
        return Err(Error::InvalidOption(format!(
            "size must be greater than zero (got `{spec}`)"
        )));
    }
    if !value.is_finite() || value < 0.0 {
        return Err(invalid_size(spec));
    }

    let bytes = (value * multiplier as f64).round();
    if !bytes.is_finite() || bytes < 1.0 || bytes > u64::MAX as f64 {
        return Err(invalid_size(spec));
    }
    Ok(bytes as u64)
}

fn invalid_size(spec: &str) -> Error {
    Error::InvalidOption(format!(
        "invalid size `{spec}` (try 500kb, 1.5mb, 2M or 750000)"
    ))
}

/// Load an image and shrink it without writing anything.
pub fn shrink_path(input: &Path, opts: &ShrinkOptions) -> Result<ShrinkOutcome> {
    let img = load_image(input)?;
    shrink_image(img, opts)
}

/// Shrink an in-memory image to the configured byte budget.
///
/// Alpha is flattened onto white, an optional `max_dim` downscale is applied,
/// then the highest JPEG quality that fits is found with a binary search. If
/// the image is still too large at `min_quality`, dimensions are reduced by a
/// factor of 0.9 until the short side reaches [`MIN_SHORT_SIDE`].
pub fn shrink_image(img: DynamicImage, opts: &ShrinkOptions) -> Result<ShrinkOutcome> {
    opts.validate()?;

    let flat = flatten(img, [255, 255, 255, 255]);
    let source_width = flat.width().max(1);

    let mut current = match opts.max_dim {
        Some(resize) => apply_max_dim(flat, resize),
        None => flat,
    };

    loop {
        if let Some((quality, data)) = best_quality(&current, opts)? {
            return Ok(ShrinkOutcome {
                data,
                quality,
                width: current.width(),
                height: current.height(),
                scale: current.width() as f64 / source_width as f64,
            });
        }

        let (width, height) = (current.width(), current.height());
        let short = width.min(height);
        if short <= MIN_SHORT_SIDE {
            return Err(Error::InvalidOption(format!(
                "cannot reach {} at quality {} even at {width}×{height}; \
                 raise --max, lower --min-quality or set --max-dim",
                human::bytes(opts.max_bytes),
                opts.min_quality
            )));
        }

        let (next_w, next_h) = next_dimensions(width, height);
        if next_w >= width && next_h >= height {
            return Err(Error::InvalidOption(format!(
                "cannot reach {} at quality {} even at {width}×{height}; \
                 raise --max, lower --min-quality or set --max-dim",
                human::bytes(opts.max_bytes),
                opts.min_quality
            )));
        }
        current = resize_image(current, Resize::new(Some(next_w), Some(next_h), Fit::Fill));
    }
}

/// Load, shrink and atomically write the configured format.
pub fn shrink_file(
    input: &Path,
    output: &Path,
    opts: &ShrinkOptions,
    overwrite: bool,
) -> Result<ShrinkOutcome> {
    if output.exists() && !overwrite {
        return Err(Error::Exists(output.to_path_buf()));
    }
    let outcome = shrink_path(input, opts)?;
    write_atomic(output, &outcome.data, overwrite)?;
    Ok(outcome)
}

fn apply_max_dim(img: DynamicImage, resize: Resize) -> DynamicImage {
    let (width, height) = (img.width().max(1), img.height().max(1));
    let contain = Resize::new(resize.width, resize.height, Fit::Contain);
    let (target_w, target_h) = contain.dimensions(width, height);
    if target_w >= width || target_h >= height {
        return img;
    }
    resize_image(img, contain)
}

fn next_dimensions(width: u32, height: u32) -> (u32, u32) {
    const FACTOR: f64 = 0.9;
    let short = width.min(height);
    let mut factor = FACTOR;
    if ((short as f64) * factor).round() < MIN_SHORT_SIDE as f64 {
        factor = MIN_SHORT_SIDE as f64 / short as f64;
    }
    let next_w = ((width as f64) * factor).round().max(1.0) as u32;
    let next_h = ((height as f64) * factor).round().max(1.0) as u32;
    (next_w, next_h)
}

fn best_quality(img: &DynamicImage, opts: &ShrinkOptions) -> Result<Option<(u8, Vec<u8>)>> {
    let mut low = opts.min_quality.clamp(1, 100) as u32;
    let mut high = 100u32;
    let mut best: Option<(u8, Vec<u8>)> = None;

    while low <= high {
        let quality = low + (high - low) / 2;
        let data = encode_image(img, opts.target, quality as u8)?;
        if data.len() as u64 <= opts.max_bytes {
            best = Some((quality as u8, data));
            low = quality + 1;
        } else {
            high = quality - 1;
        }
    }
    Ok(best)
}

fn encode_image(img: &DynamicImage, target: Format, quality: u8) -> Result<Vec<u8>> {
    let quality = quality.clamp(1, 100);
    let mut out = Vec::new();
    match target {
        Format::Jpeg => {
            let rgb = img.to_rgb8();
            let mut encoder = JpegEncoder::new_with_quality(&mut out, quality);
            encoder.encode_image(&rgb).map_err(Error::Image)?;
        }
        Format::Avif => {
            let encoder = AvifEncoder::new_with_speed_quality(&mut out, 8, quality);
            img.write_with_encoder(encoder).map_err(Error::Image)?;
        }
        _ => return Err(Error::unsupported("image", target.label())),
    }
    Ok(out)
}

fn write_atomic(path: &Path, data: &[u8], overwrite: bool) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;

    let mut temp = NamedTempFile::new_in(parent).map_err(|e| Error::io(parent, e))?;
    temp.write_all(data).map_err(|e| Error::io(path, e))?;
    temp.as_file_mut()
        .sync_all()
        .map_err(|e| Error::io(path, e))?;

    let persisted = if overwrite {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    };
    persisted.map(|_| ()).map_err(|e| Error::io(path, e.error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn noise_image(width: u32, height: u32) -> DynamicImage {
        let mut img = RgbaImage::new(width, height);
        let mut state = 0x1234_5678u32;
        for y in 0..height {
            for x in 0..width {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let r = (state >> 24) as u8;
                let g = (state >> 16) as u8;
                let b = (state >> 8) as u8;
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn parses_size_suffixes() {
        assert_eq!(parse_size("500kb").unwrap(), 500 * 1024);
        assert_eq!(parse_size("900k").unwrap(), 900 * 1024);
        assert_eq!(parse_size("1.5MB").unwrap(), 1_572_864);
        assert_eq!(parse_size("2m").unwrap(), 2 * 1024 * 1024);
        assert_eq!(parse_size("750000").unwrap(), 750_000);
        assert_eq!(parse_size("500B").unwrap(), 500);
        assert_eq!(parse_size(" 1.5 mb ").unwrap(), 1_572_864);
    }

    #[test]
    fn rejects_bad_sizes() {
        for bad in ["", "0", "0kb", "abc", "1.2.3mb", "-5k", "12xb", "kb", "1e3"] {
            assert!(parse_size(bad).is_err(), "expected `{bad}` to fail");
        }
        assert!(
            parse_size("0")
                .unwrap_err()
                .to_string()
                .contains("greater than zero")
        );
    }

    #[test]
    fn shrinks_noise_under_target() {
        let opts = ShrinkOptions {
            target: Format::Jpeg,
            max_bytes: 40 * 1024,
            min_quality: 30,
            max_dim: None,
        };
        let outcome = shrink_image(noise_image(640, 480), &opts).unwrap();
        assert!(outcome.data.len() as u64 <= opts.max_bytes);
        assert!(outcome.quality >= 30);
        assert!(outcome.width >= MIN_SHORT_SIDE);
        let decoded = image::load_from_memory(&outcome.data).unwrap();
        assert_eq!(
            (decoded.width(), decoded.height()),
            (outcome.width, outcome.height)
        );
    }

    #[test]
    fn shrinks_to_avif_under_target() {
        let opts = ShrinkOptions {
            target: Format::Avif,
            max_bytes: 64 * 1024,
            min_quality: 20,
            max_dim: None,
        };
        let outcome = shrink_image(noise_image(160, 120), &opts).unwrap();
        assert!(outcome.data.len() as u64 <= opts.max_bytes);
        assert!(
            outcome
                .data
                .get(4..8)
                .is_some_and(|box_type| box_type == b"ftyp")
        );
    }

    #[test]
    fn rejects_unsupported_targets() {
        let opts = ShrinkOptions {
            target: Format::Webp,
            max_bytes: 100_000,
            min_quality: 20,
            max_dim: None,
        };
        assert!(opts.validate().is_err());
    }

    #[test]
    fn applies_max_dim_without_upscaling() {
        let opts = ShrinkOptions {
            target: Format::Jpeg,
            max_bytes: 200 * 1024,
            min_quality: 20,
            max_dim: Some(Resize::parse("400x").unwrap()),
        };
        let outcome = shrink_image(noise_image(800, 600), &opts).unwrap();
        assert!(outcome.width <= 400);

        let small = ShrinkOptions {
            target: Format::Jpeg,
            max_bytes: 200 * 1024,
            min_quality: 20,
            max_dim: Some(Resize::parse("4000x").unwrap()),
        };
        let unchanged = shrink_image(noise_image(64, 48), &small).unwrap();
        assert_eq!((unchanged.width, unchanged.height), (64, 48));
    }
}
