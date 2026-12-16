use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

use crate::auth::{
    authenticate, log_audit, PERM_EDIT_COMMITTEE, PERM_EDIT_CONFERENCE, PERM_VIEW_DELEGATES,
};
use crate::error::{AppError, AppResult};
use crate::print_gen::{
    bundle_images_to_pdf, bundle_pngs_to_zip, default_badge_zones, default_placard_zones,
    encode_png, encode_psd_template, load_cjk_font, load_template_from_bytes,
    render_default_badge_base, render_default_placard_base, render_item_image, LoadedTemplate,
    BADGE_PDF_H_PT, BADGE_PDF_W_PT, PLACARD_PDF_H_PT, PLACARD_PDF_W_PT,
};
use crate::routes::uploads::{save_uploaded_bytes_with_limit, MAX_TEMPLATE_UPLOAD_BYTES};
use crate::AppState;

fn binary_response(content_type: &str, filename: &str, bytes: Vec<u8>) -> AppResult<Response> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from(bytes))
        .map_err(|e| AppError::internal(format!("Response build error: {e}")))
}

/// Download built-in default Photoshop `.psd` template (`placard` = B4 folded in half, or `badge`)
pub async fn download_default_psd(Path(kind): Path<String>) -> AppResult<Response> {
    match kind.as_str() {
        "placard" => {
            let base = render_default_placard_base();
            let zones = default_placard_zones();
            let bytes = encode_psd_template(&base, &zones);
            binary_response(
                "image/vnd.adobe.photoshop",
                "default-b4-placard-template.psd",
                bytes,
            )
        }
        "badge" => {
            let base = render_default_badge_base();
            let zones = default_badge_zones();
            let bytes = encode_psd_template(&base, &zones);
            binary_response(
                "image/vnd.adobe.photoshop",
                "default-badge-template.psd",
                bytes,
            )
        }
        _ => Err(AppError::bad_request("Template kind must be 'placard' or 'badge'")),
    }
}

#[derive(Deserialize)]
pub struct TemplateUploadQuery {
    pub committee_id: Option<i64>,
}

/// Upload a Photoshop `.psd` (or `.png`/`.jpg`) placard or badge template,
/// auto-detecting named key layers like `{{COUNTRY}}`, `{{COMMITTEE}}`, `{{NAME}}`, `{{SEAT}}`, etc.
pub async fn upload_print_template(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(kind): Path<String>, // "placard" | "badge"
    Query(query): Query<TemplateUploadQuery>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    let is_placard = match kind.as_str() {
        "placard" => true,
        "badge" => false,
        _ => return Err(AppError::bad_request("Template kind must be 'placard' or 'badge'")),
    };

    let (actor_id, actor_email) = {
        let conn = state.db.lock().unwrap();
        let ctx = authenticate(&conn, &headers)?;
        if let Some(cid) = query.committee_id {
            if !ctx.has_perm(PERM_EDIT_CONFERENCE) {
                ctx.require_perm(PERM_EDIT_COMMITTEE)?;
                if ctx.mgmt_role.as_deref() == Some("dais") && ctx.assigned_committee_id != Some(cid)
                {
                    return Err(AppError::forbidden(
                        "Dais can only upload templates for their assigned committee",
                    ));
                }
            }
        } else if !ctx.can_edit_conference_basic_info() {
            return Err(AppError::forbidden(
                "Only Super Team or Admin can upload conference-wide print templates",
            ));
        }
        (ctx.principal_id, ctx.email)
    };

    let field = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(format!("Invalid upload: {e}")))?
        .ok_or_else(|| AppError::bad_request("Template file (.psd / .png / .jpg) required"))?;
    let filename = field
        .file_name()
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{kind}.psd"));
    let data = field
        .bytes()
        .await
        .map_err(|e| AppError::bad_request(format!("Read error: {e}")))?;

    // Validate & parse template immediately so we return detected keys to the UI
    let parsed = load_template_from_bytes(&filename, &data, is_placard)?;
    let url = save_uploaded_bytes_with_limit(
        &state.config.upload_dir,
        "templates",
        &filename,
        &data,
        MAX_TEMPLATE_UPLOAD_BYTES,
    )?;
    let zones_json = serde_json::to_string(&parsed.zones).unwrap();

    let conn = state.db.lock().unwrap();
    if let Some(cid) = query.committee_id {
        if is_placard {
            conn.execute(
                "UPDATE committees SET placard_template_path = ?1, placard_keys_json = ?2 WHERE id = ?3",
                params![url, zones_json, cid],
            )?;
        } else {
            conn.execute(
                "UPDATE committees SET badge_template_path = ?1, badge_keys_json = ?2 WHERE id = ?3",
                params![url, zones_json, cid],
            )?;
        }
    } else if is_placard {
        conn.execute(
            "UPDATE conference_settings SET placard_template_path = ?1, placard_keys_json = ?2 WHERE id = 1",
            params![url, zones_json],
        )?;
    } else {
        conn.execute(
            "UPDATE conference_settings SET badge_template_path = ?1, badge_keys_json = ?2 WHERE id = 1",
            params![url, zones_json],
        )?;
    }

    log_audit(
        &conn,
        "management",
        Some(actor_id),
        &actor_email,
        "Print.UploadTemplate",
        &format!("{kind}:{:?}", query.committee_id),
        &format!("file={filename}, zones={}", parsed.zones.len()),
    );

    Ok(Json(json!({
        "ok": true,
        "url": url,
        "width": parsed.base_image.width(),
        "height": parsed.base_image.height(),
        "detected_zones": parsed.zones,
    })))
}

fn load_effective_template(
    state: &AppState,
    committee_id: Option<i64>,
    is_placard: bool,
) -> AppResult<LoadedTemplate> {
    let conn = state.db.lock().unwrap();
    let mut tpl_url = String::new();
    if let Some(cid) = committee_id {
        let col = if is_placard {
            "placard_template_path"
        } else {
            "badge_template_path"
        };
        if let Ok(u) = conn.query_row(
            &format!("SELECT {col} FROM committees WHERE id = ?1"),
            params![cid],
            |r| r.get::<_, String>(0),
        ) {
            tpl_url = u;
        }
    }
    if tpl_url.is_empty() {
        let col = if is_placard {
            "placard_template_path"
        } else {
            "badge_template_path"
        };
        if let Ok(u) = conn.query_row(
            &format!("SELECT {col} FROM conference_settings WHERE id = 1"),
            [],
            |r| r.get::<_, String>(0),
        ) {
            tpl_url = u;
        }
    }

    if let Some(rel) = tpl_url.strip_prefix("/api/uploads/") {
        let disk_path = state.config.upload_dir.join(rel);
        if disk_path.exists() {
            let bytes = std::fs::read(&disk_path)?;
            let fname = disk_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("template.psd");
            return load_template_from_bytes(fname, &bytes, is_placard);
        }
    }

    // Built-in default template
    if is_placard {
        Ok(LoadedTemplate {
            base_image: render_default_placard_base(),
            zones: default_placard_zones(),
        })
    } else {
        Ok(LoadedTemplate {
            base_image: render_default_badge_base(),
            zones: default_badge_zones(),
        })
    }
}

#[derive(Deserialize)]
pub struct GeneratePrintQuery {
    pub committee_id: Option<i64>,
    pub format: Option<String>, // "pdf" (default) | "png" (zip) | "preview_png" (first item single PNG)
}

fn sanitize_filename(s: &str) -> String {
    let clean: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "item".to_string()
    } else {
        clean.chars().take(48).collect()
    }
}

/// Generate all Placards (B4 folded in half) for a committee or entire conference in PDF or PNG (ZIP) format (Item 7)
pub async fn generate_placards(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<GeneratePrintQuery>,
) -> AppResult<Response> {
    let (cid, conf_title, rows) = {
        let conn = state.db.lock().unwrap();
        let ctx = authenticate(&conn, &headers)?;
        ctx.require_perm(PERM_VIEW_DELEGATES)?;

        let eff_cid = if ctx.mgmt_role.as_deref() == Some("dais") {
            ctx.assigned_committee_id.or(query.committee_id)
        } else {
            query.committee_id
        };

        let conf_title: String = conn.query_row(
            "SELECT title_zh FROM conference_settings WHERE id = 1",
            [],
            |r| r.get(0),
        )?;

        // Unique delegations per committee (1 placard per delegation/country seat group)
        let mut stmt = conn.prepare(
            "SELECT DISTINCT c.name, s.delegation_name
             FROM seats s
             JOIN committees c ON c.id = s.committee_id
             WHERE (?1 IS NULL OR s.committee_id = ?1)
               AND s.role_type != 'observer'
             ORDER BY c.id ASC, s.delegation_name ASC",
        )?;
        let list: Vec<(String, String)> = stmt
            .query_map(params![eff_cid], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        (eff_cid, conf_title, list)
    };

    if rows.is_empty() {
        return Err(AppError::bad_request(
            "No delegations/seats found to generate placards (未找到可生成国家牌的席位)",
        ));
    }

    let tpl = load_effective_template(&state, cid, true)?;
    let font = load_cjk_font(state.config.font_path.as_deref());
    let fmt = query.format.as_deref().unwrap_or("pdf").to_lowercase();

    if fmt == "preview_png" {
        let (cname, country) = &rows[0];
        let mut vals = HashMap::new();
        vals.insert("CONFERENCE".into(), conf_title);
        vals.insert("COMMITTEE".into(), cname.clone());
        vals.insert("COUNTRY".into(), country.clone());
        let img = render_item_image(&tpl, font.as_ref(), &vals);
        let png = encode_png(&img)?;
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .body(Body::from(png))
            .map_err(|e| AppError::internal(format!("Preview error: {e}")));
    }

    let mut rendered: Vec<(String, image::RgbaImage)> = Vec::with_capacity(rows.len());
    for (idx, (cname, country)) in rows.iter().enumerate() {
        let mut vals = HashMap::new();
        vals.insert("CONFERENCE".into(), conf_title.clone());
        vals.insert("COMMITTEE".into(), cname.clone());
        vals.insert("COUNTRY".into(), country.clone());
        let img = render_item_image(&tpl, font.as_ref(), &vals);
        let fname = format!(
            "{:03}_{}_{}.png",
            idx + 1,
            sanitize_filename(cname),
            sanitize_filename(country)
        );
        rendered.push((fname, img));
    }

    if fmt == "png" || fmt == "zip" {
        let zip_bytes = bundle_pngs_to_zip(&rendered)?;
        binary_response("application/zip", "placards-b4-png.zip", zip_bytes)
    } else {
        let imgs: Vec<_> = rendered.into_iter().map(|(_, i)| i).collect();
        let pdf_bytes = bundle_images_to_pdf(&imgs, PLACARD_PDF_W_PT, PLACARD_PDF_H_PT)?;
        binary_response("application/pdf", "placards-b4.pdf", pdf_bytes)
    }
}

/// Generate all Delegate Badges for a committee or entire conference in PDF or PNG (ZIP) format (Item 7)
pub async fn generate_badges(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<GeneratePrintQuery>,
) -> AppResult<Response> {
    let (cid, conf_title, rows) = {
        let conn = state.db.lock().unwrap();
        let ctx = authenticate(&conn, &headers)?;
        ctx.require_perm(PERM_VIEW_DELEGATES)?;

        let eff_cid = if ctx.mgmt_role.as_deref() == Some("dais") {
            ctx.assigned_committee_id.or(query.committee_id)
        } else {
            query.committee_id
        };

        let conf_title: String = conn.query_row(
            "SELECT title_zh FROM conference_settings WHERE id = 1",
            [],
            |r| r.get(0),
        )?;

        let mut stmt = conn.prepare(
            "SELECT d.reg_no, d.name, d.school, d.delegate_type,
                    COALESCE(c.name, 'Unassigned'), COALESCE(s.seat_label, 'Unassigned')
             FROM delegates d
             LEFT JOIN committees c ON c.id = d.assigned_committee_id
             LEFT JOIN seats s ON s.id = d.assigned_seat_id
             WHERE d.is_dropped = 0 AND (?1 IS NULL OR d.assigned_committee_id = ?1)
             ORDER BY COALESCE(c.id, 999999), d.reg_no ASC",
        )?;
        let list: Vec<(i64, String, String, String, String, String)> = stmt
            .query_map(params![eff_cid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })?
            .collect::<Result<_, _>>()?;
        (eff_cid, conf_title, list)
    };

    if rows.is_empty() {
        return Err(AppError::bad_request(
            "No active delegates found to generate badges (未找到可生成代表证的代表)",
        ));
    }

    let tpl = load_effective_template(&state, cid, false)?;
    let font = load_cjk_font(state.config.font_path.as_deref());
    let fmt = query.format.as_deref().unwrap_or("pdf").to_lowercase();

    let role_label = |dtype: &str| match dtype {
        "observer" => "OBSERVER / 观察员".to_string(),
        "faculty_advisor" => "FACULTY ADVISOR / 指导教师".to_string(),
        "internal" => "DELEGATE / 校内代表".to_string(),
        _ => "DELEGATE / 代表".to_string(),
    };

    if fmt == "preview_png" {
        let (reg_no, name, school, dtype, cname, seat) = &rows[0];
        let mut vals = HashMap::new();
        vals.insert("CONFERENCE".into(), conf_title);
        vals.insert("ROLE".into(), role_label(dtype));
        vals.insert("NAME".into(), name.clone());
        vals.insert("SEAT".into(), seat.clone());
        vals.insert("COMMITTEE".into(), cname.clone());
        vals.insert("SCHOOL".into(), school.clone());
        vals.insert("REG_NO".into(), format!("NO. #{reg_no:04}"));
        let img = render_item_image(&tpl, font.as_ref(), &vals);
        let png = encode_png(&img)?;
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .body(Body::from(png))
            .map_err(|e| AppError::internal(format!("Preview error: {e}")));
    }

    let mut rendered: Vec<(String, image::RgbaImage)> = Vec::with_capacity(rows.len());
    for (reg_no, name, school, dtype, cname, seat) in &rows {
        let mut vals = HashMap::new();
        vals.insert("CONFERENCE".into(), conf_title.clone());
        vals.insert("ROLE".into(), role_label(dtype));
        vals.insert("NAME".into(), name.clone());
        vals.insert("SEAT".into(), seat.clone());
        vals.insert("COMMITTEE".into(), cname.clone());
        vals.insert("SCHOOL".into(), school.clone());
        vals.insert("REG_NO".into(), format!("NO. #{reg_no:04}"));
        let img = render_item_image(&tpl, font.as_ref(), &vals);
        let fname = format!("badge_{:04}_{}.png", reg_no, sanitize_filename(name));
        rendered.push((fname, img));
    }

    if fmt == "png" || fmt == "zip" {
        let zip_bytes = bundle_pngs_to_zip(&rendered)?;
        binary_response("application/zip", "delegate-badges-png.zip", zip_bytes)
    } else {
        let imgs: Vec<_> = rendered.into_iter().map(|(_, i)| i).collect();
        let pdf_bytes = bundle_images_to_pdf(&imgs, BADGE_PDF_W_PT, BADGE_PDF_H_PT)?;
        binary_response("application/pdf", "delegate-badges.pdf", pdf_bytes)
    }
}
