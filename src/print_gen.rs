use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use image::{imageops, DynamicImage, ImageFormat, Rgba, RgbaImage};
use psd::Psd;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use crate::error::{AppError, AppResult};

// ISO B4 Landscape at 150 DPI: 353mm x 250mm -> 2085 x 1476 px (folded horizontally at y = 738)
pub const PLACARD_W: u32 = 2085;
pub const PLACARD_H: u32 = 1476;
pub const PLACARD_PDF_W_PT: f64 = 1000.63; // 353 mm in PDF points (72/25.4)
pub const PLACARD_PDF_H_PT: f64 = 708.66; // 250 mm in PDF points

// Conference Badge at 200 DPI: 90mm x 130mm -> 709 x 1024 px
pub const BADGE_W: u32 = 709;
pub const BADGE_H: u32 = 1024;
pub const BADGE_PDF_W_PT: f64 = 255.12; // 90 mm in PDF points
pub const BADGE_PDF_H_PT: f64 = 368.50; // 130 mm in PDF points

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TextZone {
    pub key: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub color: [u8; 3],
    pub rotated_180: bool,
    pub max_font_px: f32,
}

#[derive(Clone, Debug)]
pub struct LoadedTemplate {
    pub base_image: RgbaImage,
    pub zones: Vec<TextZone>,
}

pub fn default_placard_zones() -> Vec<TextZone> {
    let half_h = PLACARD_H / 2; // 738
    vec![
        // Bottom half (Front, upright)
        TextZone {
            key: "CONFERENCE".into(),
            x: 140,
            y: (half_h + 62) as i32,
            width: PLACARD_W - 280,
            height: 68,
            color: [200, 155, 60],
            rotated_180: false,
            max_font_px: 44.0,
        },
        TextZone {
            key: "COMMITTEE".into(),
            x: 140,
            y: (half_h + 150) as i32,
            width: PLACARD_W - 280,
            height: 92,
            color: [19, 64, 116],
            rotated_180: false,
            max_font_px: 64.0,
        },
        TextZone {
            key: "COUNTRY".into(),
            x: 120,
            y: (half_h + 275) as i32,
            width: PLACARD_W - 240,
            height: 310,
            color: [11, 37, 69],
            rotated_180: false,
            max_font_px: 230.0,
        },
        // Top half (Back, rotated 180 deg so both sides read upright when folded in half horizontally!)
        TextZone {
            key: "COUNTRY_BACK".into(),
            x: 120,
            y: 153,
            width: PLACARD_W - 240,
            height: 310,
            color: [11, 37, 69],
            rotated_180: true,
            max_font_px: 230.0,
        },
        TextZone {
            key: "COMMITTEE_BACK".into(),
            x: 140,
            y: 496,
            width: PLACARD_W - 280,
            height: 92,
            color: [19, 64, 116],
            rotated_180: true,
            max_font_px: 64.0,
        },
        TextZone {
            key: "CONFERENCE_BACK".into(),
            x: 140,
            y: 608,
            width: PLACARD_W - 280,
            height: 68,
            color: [200, 155, 60],
            rotated_180: true,
            max_font_px: 44.0,
        },
    ]
}

pub fn default_badge_zones() -> Vec<TextZone> {
    vec![
        TextZone {
            key: "CONFERENCE".into(),
            x: 44,
            y: 72,
            width: BADGE_W - 88,
            height: 64,
            color: [255, 255, 255],
            rotated_180: false,
            max_font_px: 34.0,
        },
        TextZone {
            key: "ROLE".into(),
            x: 140,
            y: 175,
            width: BADGE_W - 280,
            height: 54,
            color: [11, 37, 69],
            rotated_180: false,
            max_font_px: 32.0,
        },
        TextZone {
            key: "NAME".into(),
            x: 48,
            y: 280,
            width: BADGE_W - 96,
            height: 140,
            color: [11, 37, 69],
            rotated_180: false,
            max_font_px: 96.0,
        },
        TextZone {
            key: "SEAT".into(),
            x: 48,
            y: 455,
            width: BADGE_W - 96,
            height: 110,
            color: [19, 64, 116],
            rotated_180: false,
            max_font_px: 62.0,
        },
        TextZone {
            key: "COMMITTEE".into(),
            x: 48,
            y: 595,
            width: BADGE_W - 96,
            height: 92,
            color: [40, 62, 92],
            rotated_180: false,
            max_font_px: 44.0,
        },
        TextZone {
            key: "SCHOOL".into(),
            x: 48,
            y: 720,
            width: BADGE_W - 96,
            height: 78,
            color: [75, 92, 118],
            rotated_180: false,
            max_font_px: 38.0,
        },
        TextZone {
            key: "REG_NO".into(),
            x: 48,
            y: 895,
            width: BADGE_W - 96,
            height: 60,
            color: [223, 180, 87],
            rotated_180: false,
            max_font_px: 34.0,
        },
    ]
}

fn fill_rect(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, color: Rgba<u8>) {
    let max_x = (x + w).min(img.width());
    let max_y = (y + h).min(img.height());
    for py in y..max_y {
        for px in x..max_x {
            img.put_pixel(px, py, color);
        }
    }
}

fn draw_rect_outline(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, thick: u32, color: Rgba<u8>) {
    fill_rect(img, x, y, w, thick, color);
    fill_rect(img, x, y + h.saturating_sub(thick), w, thick, color);
    fill_rect(img, x, y, thick, h, color);
    fill_rect(img, x + w.saturating_sub(thick), y, thick, h, color);
}

/// Generates the built-in B4 Landscape Folded-in-Half Placard base artwork.
pub fn render_default_placard_base() -> RgbaImage {
    let mut img = RgbaImage::from_pixel(PLACARD_W, PLACARD_H, Rgba([255, 255, 255, 255]));
    let half = PLACARD_H / 2;
    let navy = Rgba([11, 37, 69, 255]);
    let gold = Rgba([200, 155, 60, 255]);
    let soft_bg = Rgba([248, 250, 253, 255]);
    let crease = Rgba([180, 192, 210, 255]);

    // Bottom half (Front)
    fill_rect(&mut img, 48, half + 32, PLACARD_W - 96, half - 64, soft_bg);
    fill_rect(&mut img, 48, half + 32, PLACARD_W - 96, 18, navy);
    fill_rect(&mut img, 48, PLACARD_H - 50, PLACARD_W - 96, 18, navy);
    fill_rect(&mut img, 48, half + 50, PLACARD_W - 96, 6, gold);
    fill_rect(&mut img, 48, PLACARD_H - 56, PLACARD_W - 96, 6, gold);
    draw_rect_outline(&mut img, 48, half + 32, PLACARD_W - 96, half - 64, 4, navy);

    // Top half (Back — mirrored for 180° fold)
    fill_rect(&mut img, 48, 32, PLACARD_W - 96, half - 64, soft_bg);
    fill_rect(&mut img, 48, 32, PLACARD_W - 96, 18, navy);
    fill_rect(&mut img, 48, half - 50, PLACARD_W - 96, 18, navy);
    fill_rect(&mut img, 48, 50, PLACARD_W - 96, 6, gold);
    fill_rect(&mut img, 48, half - 56, PLACARD_W - 96, 6, gold);
    draw_rect_outline(&mut img, 48, 32, PLACARD_W - 96, half - 64, 4, navy);

    // Subtle dashed horizontal fold guide line at center (y = half)
    let mut px = 20;
    while px < PLACARD_W - 20 {
        fill_rect(&mut img, px, half.saturating_sub(1), 22, 2, crease);
        px += 38;
    }

    img
}

/// Generates the built-in Conference Badge base artwork (90mm x 130mm at 200 DPI).
pub fn render_default_badge_base() -> RgbaImage {
    let mut img = RgbaImage::from_pixel(BADGE_W, BADGE_H, Rgba([255, 255, 255, 255]));
    let navy = Rgba([11, 37, 69, 255]);
    let blue = Rgba([19, 64, 116, 255]);
    let gold = Rgba([200, 155, 60, 255]);
    let gold_light = Rgba([251, 243, 222, 255]);
    let border = Rgba([210, 220, 235, 255]);

    // Top navy header
    fill_rect(&mut img, 0, 0, BADGE_W, 155, navy);
    fill_rect(&mut img, 0, 155, BADGE_W, 10, gold);

    // Lanyard slot guide mark at top center
    fill_rect(&mut img, BADGE_W / 2 - 54, 22, 108, 18, Rgba([255, 255, 255, 255]));

    // Role pill background
    fill_rect(&mut img, 130, 175, BADGE_W - 260, 56, gold_light);
    draw_rect_outline(&mut img, 130, 175, BADGE_W - 260, 56, 3, gold);

    // Subtle divider lines
    fill_rect(&mut img, 64, 438, BADGE_W - 128, 3, border);
    fill_rect(&mut img, 64, 704, BADGE_W - 128, 3, border);

    // Bottom footer band
    fill_rect(&mut img, 0, BADGE_H - 145, BADGE_W, 8, gold);
    fill_rect(&mut img, 0, BADGE_H - 137, BADGE_W, 137, blue);

    // Outer frame
    draw_rect_outline(&mut img, 0, 0, BADGE_W, BADGE_H, 6, navy);

    img
}

/// Writes a valid Adobe Photoshop PSD v1 file with Background artwork + named placeholder key layers
/// so designers can open, edit, reposition key layers in Photoshop, and re-upload!
pub fn encode_psd_template(base: &RgbaImage, zones: &[TextZone]) -> Vec<u8> {
    let width = base.width();
    let height = base.height();
    let mut out = Vec::new();

    // 1. File Header Section (26 bytes)
    out.extend_from_slice(b"8BPS");
    out.extend_from_slice(&1u16.to_be_bytes()); // Version 1 (PSD)
    out.extend_from_slice(&[0u8; 6]); // Reserved
    out.extend_from_slice(&3u16.to_be_bytes()); // Channels: 3 (RGB)
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&8u16.to_be_bytes()); // Depth: 8 bits/channel
    out.extend_from_slice(&3u16.to_be_bytes()); // Color Mode: RGB

    // 2. Color Mode Data Section (empty)
    out.extend_from_slice(&0u32.to_be_bytes());

    // 3. Image Resources Section (empty)
    out.extend_from_slice(&0u32.to_be_bytes());

    // 4. Layer and Mask Information Section
    let mut layer_info = Vec::new();
    let layer_count = (1 + zones.len()) as i16;
    layer_info.extend_from_slice(&layer_count.to_be_bytes());

    // Helper to write a layer record + collect its channel image bytes
    let mut channel_blobs: Vec<Vec<u8>> = Vec::new();

    // Layer 0: Background (full canvas)
    {
        let npix = (width as usize) * (height as usize);
        let mut ch_r = Vec::with_capacity(2 + npix);
        let mut ch_g = Vec::with_capacity(2 + npix);
        let mut ch_b = Vec::with_capacity(2 + npix);
        ch_r.extend_from_slice(&0u16.to_be_bytes()); // Raw compression
        ch_g.extend_from_slice(&0u16.to_be_bytes());
        ch_b.extend_from_slice(&0u16.to_be_bytes());
        for p in base.pixels() {
            ch_r.push(p[0]);
            ch_g.push(p[1]);
            ch_b.push(p[2]);
        }
        write_psd_layer_record(
            &mut layer_info,
            0,
            0,
            height as i32,
            width as i32,
            "Background",
            &[(0i16, ch_r.len()), (1i16, ch_g.len()), (2i16, ch_b.len())],
        );
        channel_blobs.push(ch_r);
        channel_blobs.push(ch_g);
        channel_blobs.push(ch_b);
    }

    // Key placeholder layers (named `{{KEY}}`, exact bounding box, semi-transparent gold guide)
    for z in zones {
        let top = z.y.max(0);
        let left = z.x.max(0);
        let bottom = (top + z.height as i32).min(height as i32);
        let right = (left + z.width as i32).min(width as i32);
        let w = (right - left).max(1) as usize;
        let h = (bottom - top).max(1) as usize;
        let npix = w * h;

        let mut ch_a = Vec::with_capacity(2 + npix);
        let mut ch_r = Vec::with_capacity(2 + npix);
        let mut ch_g = Vec::with_capacity(2 + npix);
        let mut ch_b = Vec::with_capacity(2 + npix);
        ch_a.extend_from_slice(&0u16.to_be_bytes());
        ch_r.extend_from_slice(&0u16.to_be_bytes());
        ch_g.extend_from_slice(&0u16.to_be_bytes());
        ch_b.extend_from_slice(&0u16.to_be_bytes());

        // Subtle gold guide box so designers can see exact key bounds in Photoshop
        for py in 0..h {
            for px in 0..w {
                let on_edge = py < 3 || py + 3 >= h || px < 3 || px + 3 >= w;
                ch_a.push(if on_edge { 220 } else { 40 });
                ch_r.push(200);
                ch_g.push(155);
                ch_b.push(60);
            }
        }
        let lname = format!("{{{{{}}}}}", z.key);
        write_psd_layer_record(
            &mut layer_info,
            top,
            left,
            bottom,
            right,
            &lname,
            &[
                (-1i16, ch_a.len()),
                (0i16, ch_r.len()),
                (1i16, ch_g.len()),
                (2i16, ch_b.len()),
            ],
        );
        channel_blobs.push(ch_a);
        channel_blobs.push(ch_r);
        channel_blobs.push(ch_g);
        channel_blobs.push(ch_b);
    }

    for blob in channel_blobs {
        layer_info.extend_from_slice(&blob);
    }
    if layer_info.len() % 2 != 0 {
        layer_info.push(0);
    }

    let mut lm_section = Vec::new();
    lm_section.extend_from_slice(&(layer_info.len() as u32).to_be_bytes());
    lm_section.extend_from_slice(&layer_info);
    lm_section.extend_from_slice(&0u32.to_be_bytes()); // Global layer mask info (empty)

    out.extend_from_slice(&(lm_section.len() as u32).to_be_bytes());
    out.extend_from_slice(&lm_section);

    // 5. Image Data Section (merged RGB composite, raw compression = 0)
    out.extend_from_slice(&0u16.to_be_bytes());
    let npix = (width as usize) * (height as usize);
    let mut comp_r = Vec::with_capacity(npix);
    let mut comp_g = Vec::with_capacity(npix);
    let mut comp_b = Vec::with_capacity(npix);
    for p in base.pixels() {
        comp_r.push(p[0]);
        comp_g.push(p[1]);
        comp_b.push(p[2]);
    }
    out.extend_from_slice(&comp_r);
    out.extend_from_slice(&comp_g);
    out.extend_from_slice(&comp_b);

    out
}

fn write_psd_layer_record(
    buf: &mut Vec<u8>,
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    name: &str,
    channels: &[(i16, usize)],
) {
    buf.extend_from_slice(&top.to_be_bytes());
    buf.extend_from_slice(&left.to_be_bytes());
    buf.extend_from_slice(&bottom.to_be_bytes());
    buf.extend_from_slice(&right.to_be_bytes());
    buf.extend_from_slice(&(channels.len() as u16).to_be_bytes());
    for (cid, clen) in channels {
        buf.extend_from_slice(&cid.to_be_bytes());
        buf.extend_from_slice(&(*clen as u32).to_be_bytes());
    }
    buf.extend_from_slice(b"8BIM");
    buf.extend_from_slice(b"norm");
    buf.push(255); // Opacity
    buf.push(0); // Clipping
    buf.push(0); // Flags
    buf.push(0); // Filler

    let mut extra = Vec::new();
    extra.extend_from_slice(&0u32.to_be_bytes()); // Layer mask data (empty)
    extra.extend_from_slice(&0u32.to_be_bytes()); // Layer blending ranges (empty)
    let name_bytes = name.as_bytes();
    let name_len = name_bytes.len().min(255);
    extra.push(name_len as u8);
    extra.extend_from_slice(&name_bytes[..name_len]);
    // Pascal string padded to multiple of 4 bytes
    let total_str = 1 + name_len;
    let pad = (4 - (total_str % 4)) % 4;
    for _ in 0..pad {
        extra.push(0);
    }

    buf.extend_from_slice(&(extra.len() as u32).to_be_bytes());
    buf.extend_from_slice(&extra);
}

fn normalize_key_name(layer_name: &str) -> Option<String> {
    let s = layer_name.trim();
    let inner = s
        .strip_prefix("{{")
        .and_then(|x| x.strip_suffix("}}"))
        .unwrap_or(s)
        .trim()
        .to_uppercase()
        .replace('-', "_")
        .replace(' ', "_");
    match inner.as_str() {
        "COUNTRY" | "DELEGATION" => Some("COUNTRY".to_string()),
        "COUNTRY_BACK" | "COUNTRY_TOP" | "DELEGATION_BACK" | "DELEGATION_TOP" => {
            Some("COUNTRY_BACK".to_string())
        }
        "COMMITTEE" => Some("COMMITTEE".to_string()),
        "COMMITTEE_BACK" | "COMMITTEE_TOP" => Some("COMMITTEE_BACK".to_string()),
        "CONFERENCE" => Some("CONFERENCE".to_string()),
        "CONFERENCE_BACK" | "CONFERENCE_TOP" => Some("CONFERENCE_BACK".to_string()),
        "NAME" | "DELEGATE" | "DELEGATE_NAME" => Some("NAME".to_string()),
        "SEAT" | "POSITION" => Some("SEAT".to_string()),
        "SCHOOL" | "UNIVERSITY" => Some("SCHOOL".to_string()),
        "ROLE" | "TYPE" => Some("ROLE".to_string()),
        "REG_NO" | "ID" | "NO" => Some("REG_NO".to_string()),
        _ => None,
    }
}

/// Parses an uploaded Photoshop `.psd` (or `.png`/`.jpg`) template, extracting key layer bounding boxes!
pub fn load_template_from_bytes(
    filename: &str,
    bytes: &[u8],
    is_placard: bool,
) -> AppResult<LoadedTemplate> {
    let default_zones = if is_placard {
        default_placard_zones()
    } else {
        default_badge_zones()
    };
    let (def_w, def_h) = if is_placard {
        (PLACARD_W, PLACARD_H)
    } else {
        (BADGE_W, BADGE_H)
    };

    let lower = filename.to_lowercase();
    if lower.ends_with(".psd") {
        let psd = Psd::from_bytes(bytes)
            .map_err(|e| AppError::bad_request(format!("Invalid Photoshop .psd file: {e}")))?;
        let w = psd.width();
        let h = psd.height();

        let mut detected_zones: Vec<TextZone> = Vec::new();
        let mut base_img: Option<RgbaImage> = None;
        let mut artwork_layers = Vec::new();

        for layer in psd.layers() {
            if let Some(key) = normalize_key_name(layer.name()) {
                let template_default = default_zones.iter().find(|z| z.key == key);
                let bw = layer.width().max(20) as u32;
                let bh = layer.height().max(20) as u32;
                let rotated_180 = key.ends_with("_BACK")
                    || (is_placard && (layer.layer_top() as u32) + bh / 2 < h / 2);
                detected_zones.push(TextZone {
                    key,
                    x: layer.layer_left(),
                    y: layer.layer_top(),
                    width: bw,
                    height: bh,
                    color: template_default.map(|z| z.color).unwrap_or([11, 37, 69]),
                    rotated_180,
                    max_font_px: (bh as f32 * 0.78).max(20.0),
                });
            } else {
                artwork_layers.push(layer);
            }
        }

        // Composite non-key artwork layers so guide boxes don't clutter output; fallback to full PSD rgba
        if !artwork_layers.is_empty() {
            let mut canvas = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
            for layer in artwork_layers {
                let rgba = layer.rgba();
                if let Some(limg) = RgbaImage::from_raw(w, h, rgba) {
                    imageops::overlay(&mut canvas, &limg, 0, 0);
                }
            }
            base_img = Some(canvas);
        }
        let final_base = match base_img {
            Some(img) => img,
            None => RgbaImage::from_raw(w, h, psd.rgba())
                .ok_or_else(|| AppError::bad_request("Failed to decode PSD composite image"))?,
        };

        let zones = if detected_zones.is_empty() {
            scale_zones(&default_zones, def_w, def_h, w, h)
        } else {
            detected_zones
        };
        return Ok(LoadedTemplate {
            base_image: final_base,
            zones,
        });
    }

    // PNG / JPG fallback template
    let img = image::load_from_memory(bytes)
        .map_err(|e| AppError::bad_request(format!("Invalid template image (use .psd, .png, or .jpg): {e}")))?
        .to_rgba8();
    let w = img.width();
    let h = img.height();
    let zones = scale_zones(&default_zones, def_w, def_h, w, h);
    Ok(LoadedTemplate {
        base_image: img,
        zones,
    })
}

fn scale_zones(zones: &[TextZone], from_w: u32, from_h: u32, to_w: u32, to_h: u32) -> Vec<TextZone> {
    let sx = to_w as f64 / from_w.max(1) as f64;
    let sy = to_h as f64 / from_h.max(1) as f64;
    zones
        .iter()
        .map(|z| TextZone {
            key: z.key.clone(),
            x: (z.x as f64 * sx).round() as i32,
            y: (z.y as f64 * sy).round() as i32,
            width: ((z.width as f64 * sx).round() as u32).max(20),
            height: ((z.height as f64 * sy).round() as u32).max(20),
            color: z.color,
            rotated_180: z.rotated_180,
            max_font_px: (z.max_font_px as f64 * sy) as f32,
        })
        .collect()
}

pub fn load_cjk_font(custom_font_path: Option<&Path>) -> Option<FontVec> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(p) = custom_font_path {
        candidates.push(p.to_path_buf());
    }
    // Windows CJK + Latin fonts
    for p in [
        "C:\\Windows\\Fonts\\Dengb.ttf",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\NotoSansSC-VF.ttf",
        "C:\\Windows\\Fonts\\msyhbd.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\arialbd.ttf",
        // Linux / Docker CJK + Latin fonts
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    ] {
        candidates.push(std::path::PathBuf::from(p));
    }

    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(font) = FontVec::try_from_vec_and_index(bytes, 0) {
                return Some(font);
            }
        }
    }
    None
}

fn measure_text_width(font: &FontVec, scale: PxScale, text: &str) -> f32 {
    let scaled = font.as_scaled(scale);
    let mut w = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            w += scaled.kern(p, gid);
        }
        w += scaled.h_advance(gid);
        prev = Some(gid);
    }
    w
}

fn draw_text_centered_in_zone(img: &mut RgbaImage, font: &FontVec, zone: &TextZone, text: &str) {
    let clean = text.trim();
    if clean.is_empty() || zone.width < 10 || zone.height < 10 {
        return;
    }

    // Auto-fit font size so text fits comfortably inside zone width & height
    let mut font_px = zone.max_font_px.min(zone.height as f32 * 0.82).max(14.0);
    let max_w = (zone.width as f32) * 0.94;
    while font_px > 14.0 {
        let tw = measure_text_width(font, PxScale::from(font_px), clean);
        if tw <= max_w {
            break;
        }
        font_px *= 0.88;
    }

    let scale = PxScale::from(font_px);
    let scaled = font.as_scaled(scale);
    let text_w = measure_text_width(font, scale, clean);
    let ascent = scaled.ascent();
    let descent = scaled.descent();
    let text_h = ascent - descent;

    let mut sub = RgbaImage::from_pixel(zone.width, zone.height, Rgba([0, 0, 0, 0]));
    let start_x = ((zone.width as f32 - text_w) / 2.0).max(2.0);
    let baseline_y = ((zone.height as f32 - text_h) / 2.0 + ascent).max(ascent);

    let mut caret_x = start_x;
    let mut prev = None;
    let [cr, cg, cb] = zone.color;

    for ch in clean.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            caret_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(caret_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as u32) < zone.width && (py as u32) < zone.height {
                    let alpha = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                    if alpha > 0 {
                        let dst = sub.get_pixel_mut(px as u32, py as u32);
                        let new_a = dst[3].max(alpha);
                        *dst = Rgba([cr, cg, cb, new_a]);
                    }
                }
            });
        }
        caret_x += scaled.h_advance(gid);
        prev = Some(gid);
    }

    let final_sub = if zone.rotated_180 {
        imageops::rotate180(&sub)
    } else {
        sub
    };
    imageops::overlay(img, &final_sub, zone.x as i64, zone.y as i64);
}

/// Renders one placard or badge PNG image by substituting all matching keys onto the loaded template.
pub fn render_item_image(
    template: &LoadedTemplate,
    font: Option<&FontVec>,
    values: &HashMap<String, String>,
) -> RgbaImage {
    let mut canvas = template.base_image.clone();
    if let Some(f) = font {
        for zone in &template.zones {
            let lookup_key = zone.key.strip_suffix("_BACK").unwrap_or(&zone.key);
            if let Some(val) = values.get(&zone.key).or_else(|| values.get(lookup_key)) {
                draw_text_centered_in_zone(&mut canvas, f, zone, val);
            }
        }
    }
    canvas
}

pub fn encode_png(img: &RgbaImage) -> AppResult<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut buf, ImageFormat::Png)
        .map_err(|e| AppError::internal(format!("PNG encode error: {e}")))?;
    Ok(buf.into_inner())
}

fn encode_jpeg(img: &RgbaImage) -> AppResult<Vec<u8>> {
    let rgb = DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut buf = Cursor::new(Vec::new());
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 92);
    enc.encode_image(&rgb)
        .map_err(|e| AppError::internal(format!("JPEG encode error: {e}")))?;
    Ok(buf.into_inner())
}

/// Packages multiple rendered PNGs into a downloadable ZIP archive.
pub fn bundle_pngs_to_zip(items: &[(String, RgbaImage)]) -> AppResult<Vec<u8>> {
    let cursor = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(cursor);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for (name, img) in items {
        let png = encode_png(img)?;
        zip.start_file(name, opts)
            .map_err(|e| AppError::internal(format!("ZIP start error: {e}")))?;
        zip.write_all(&png)?;
    }

    let finished = zip
        .finish()
        .map_err(|e| AppError::internal(format!("ZIP finish error: {e}")))?;
    Ok(finished.into_inner())
}

/// Builds a print-ready multi-page PDF 1.4 embedding each rendered page at exact physical dimensions (points).
pub fn bundle_images_to_pdf(
    images: &[RgbaImage],
    page_w_pt: f64,
    page_h_pt: f64,
) -> AppResult<Vec<u8>> {
    if images.is_empty() {
        return Err(AppError::bad_request("No items available to generate PDF"));
    }

    // Object numbering:
    // 1: Catalog
    // 2: Pages
    // For page i (0..n):
    //   page_obj = 3 + i*3
    //   content_obj = 4 + i*3
    //   image_obj = 5 + i*3
    let mut pdf: Vec<u8> = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<usize> = vec![0]; // 1-indexed placeholder at 0
    let push_obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };

    let n = images.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i * 3)).collect();

    push_obj(&mut pdf, &mut offsets, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        2,
        format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), n).as_bytes(),
    );

    for (i, img) in images.iter().enumerate() {
        let page_id = 3 + i * 3;
        let content_id = 4 + i * 3;
        let img_id = 5 + i * 3;

        let jpeg = encode_jpeg(img)?;
        let iw = img.width();
        let ih = img.height();

        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w_pt:.2} {page_h_pt:.2}] /Resources << /XObject << /Im0 {img_id} 0 R >> >> /Contents {content_id} 0 R >>"
        );
        push_obj(&mut pdf, &mut offsets, page_id, page_dict.as_bytes());

        let stream_cmd = format!("q\n{page_w_pt:.2} 0 0 {page_h_pt:.2} 0 0 cm\n/Im0 Do\nQ\n");
        let content_obj = format!(
            "<< /Length {} >>\nstream\n{}endstream",
            stream_cmd.len(),
            stream_cmd
        );
        push_obj(&mut pdf, &mut offsets, content_id, content_obj.as_bytes());

        let mut img_obj = format!(
            "<< /Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpeg.len()
        )
        .into_bytes();
        img_obj.extend_from_slice(&jpeg);
        img_obj.extend_from_slice(b"\nendstream");
        push_obj(&mut pdf, &mut offsets, img_id, &img_obj);
    }

    let xref_offset = pdf.len();
    let total_objs = offsets.len(); // includes obj 0
    pdf.extend_from_slice(format!("xref\n0 {total_objs}\n").as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {total_objs} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    );

    Ok(pdf)
}
