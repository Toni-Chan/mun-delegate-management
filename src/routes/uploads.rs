use axum::body::Body;
use axum::extract::{Multipart, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::AppState;

/// SRS PE-4: Maximum single uploaded file size = 5 MB
pub const MAX_UPLOAD_BYTES: usize = 5 * 1024 * 1024;
/// Larger limit for Photoshop .psd print templates (25 MB)
pub const MAX_TEMPLATE_UPLOAD_BYTES: usize = 25 * 1024 * 1024;

pub fn save_uploaded_bytes(
    upload_dir: &std::path::Path,
    category: &str,
    original_name: &str,
    data: &[u8],
) -> AppResult<String> {
    save_uploaded_bytes_with_limit(upload_dir, category, original_name, data, MAX_UPLOAD_BYTES)
}

pub fn save_uploaded_bytes_with_limit(
    upload_dir: &std::path::Path,
    category: &str,
    original_name: &str,
    data: &[u8],
    max_bytes: usize,
) -> AppResult<String> {
    if data.is_empty() {
        return Err(AppError::bad_request("Uploaded file is empty"));
    }
    if data.len() > max_bytes {
        return Err(AppError::bad_request(format!(
            "File exceeds maximum allowed size of {}MB",
            max_bytes / (1024 * 1024)
        )));
    }

    let safe_cat: String = category
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let cat = if safe_cat.is_empty() {
        "misc".to_string()
    } else {
        safe_cat
    };

    let ext = PathBuf::from(original_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(10)
                .collect::<String>()
        })
        .unwrap_or_else(|| "bin".to_string());

    let filename = format!("{}.{}", Uuid::new_v4().simple(), ext);
    let dir = upload_dir.join(&cat);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(&filename), data)?;

    Ok(format!("/api/uploads/{cat}/{filename}"))
}

pub async fn upload_file(
    State(state): State<Arc<AppState>>,
    Path(category): Path<String>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(format!("Invalid multipart payload: {e}")))?
    {
        let filename = field
            .file_name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "upload.bin".to_string());
        let data = field
            .bytes()
            .await
            .map_err(|e| AppError::bad_request(format!("Failed reading upload: {e}")))?;

        let url = save_uploaded_bytes(&state.config.upload_dir, &category, &filename, &data)?;
        return Ok(Json(json!({
            "url": url,
            "filename": filename,
            "size": data.len(),
        })));
    }

    Err(AppError::bad_request("No file field provided"))
}

pub async fn serve_upload(
    State(state): State<Arc<AppState>>,
    Path((category, filename)): Path<(String, String)>,
    _headers: HeaderMap,
) -> AppResult<Response> {
    if category.contains("..")
        || filename.contains("..")
        || category.contains('/')
        || filename.contains('/')
        || category.contains('\\')
        || filename.contains('\\')
    {
        return Err(AppError::bad_request("Invalid file path"));
    }

    let path = state.config.upload_dir.join(&category).join(&filename);
    if !path.exists() {
        return Err(AppError::not_found("File not found"));
    }

    let bytes = std::fs::read(&path)?;
    let content_type = match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "csv" => "text/csv; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(
            header::CONTENT_DISPOSITION,
            format!("inline; filename=\"{filename}\""),
        )
        .body(Body::from(bytes))
        .map_err(|e| AppError::internal(format!("Response build error: {e}")))
}
