use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
}

impl AppError {
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "BAD_REQUEST".to_string(),
            message: msg.into(),
        }
    }

    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "UNAUTHORIZED".to_string(),
            message: msg.into(),
        }
    }

    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "FORBIDDEN".to_string(),
            message: msg.into(),
        }
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "NOT_FOUND".to_string(),
            message: msg.into(),
        }
    }

    pub fn conflict(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code: "CONFLICT".to_string(),
            message: msg.into(),
        }
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "INTERNAL_ERROR".to_string(),
            message: msg.into(),
        }
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        match &err {
            rusqlite::Error::SqliteFailure(e, msg)
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                let detail = msg.clone().unwrap_or_else(|| err.to_string());
                if detail.contains("id_card") {
                    return AppError::conflict("ID card number is already registered (身份证号已被注册)");
                }
                if detail.contains("email") {
                    return AppError::conflict("Email is already registered (邮箱已被注册)");
                }
                if detail.contains("join_code") {
                    return AppError::conflict("4-digit team join code is already in use (团队口令已被占用)");
                }
                if detail.contains("assigned_delegate_id") || detail.contains("seats") {
                    return AppError::conflict("Seat is already assigned to another delegate (席位已被分配，不可重复)");
                }
                if detail.contains("order_items") {
                    return AppError::conflict("Duplicate active fee item detected for this delegate (该费用项目已缴纳或存在待确认订单，不可重复下单)");
                }
                AppError::conflict(format!("Data constraint violation: {detail}"))
            }
            rusqlite::Error::QueryReturnedNoRows => AppError::not_found("Record not found"),
            _ => {
                tracing::error!("Database error: {:?}", err);
                AppError::internal(format!("Database error: {err}"))
            }
        }
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        tracing::error!("IO error: {:?}", err);
        AppError::internal(format!("IO error: {err}"))
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = Json(json!({
            "error": {
                "code": self.code,
                "message": self.message,
            }
        }));
        (self.status, body).into_response()
    }
}

pub type AppResult<T> = Result<T, AppError>;
