use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Duration, Utc};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::auth::{
    authenticate, create_session, generate_6digit_code, hash_password, log_audit,
    make_logout_cookie, make_session_cookie, verify_password,
};
use crate::crypto::validate_identity_document;
use crate::error::{AppError, AppResult};
use crate::notifications::record_email;
use crate::AppState;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct DelegateRegisterReq {
    pub name: String,
    pub gender: String,
    pub school: String,
    pub participation_mode: String, // "individual" | "team"
    pub team_join_code: Option<String>,
    pub phone: String,
    pub id_type: Option<String>, // "china_id" | "passport" | "other" | "none"
    pub id_card: Option<String>,
    pub email: String,
    pub first_choice_committee_id: Option<i64>,
    pub second_choice_committee_id: Option<i64>,
    pub password: String,
    pub delegate_type: String, // "normal" | "internal" | "observer" | "faculty_advisor"
    // Internal delegate fields
    pub student_id_photo: Option<String>,
    pub student_no: Option<String>,
    pub college: Option<String>,
    pub enrollment_year: Option<String>,
    // Faculty advisor fields
    pub work_card_photo: Option<String>,
    pub fa_college: Option<String>,
    pub employee_no: Option<String>,
}

/// Delegate.Register (SRS 3.1)
pub async fn register_delegate(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DelegateRegisterReq>,
) -> AppResult<Json<Value>> {
    let email = req.email.trim().to_lowercase();
    if email.is_empty() || !email.contains('@') {
        return Err(AppError::bad_request("Valid email is required"));
    }
    if req.name.trim().is_empty() || req.school.trim().is_empty() || req.phone.trim().is_empty() {
        return Err(AppError::bad_request("Name, school, and phone are required"));
    }
    if req.password.len() < 6 {
        return Err(AppError::bad_request("Password must be at least 6 characters"));
    }

    let dtype = req.delegate_type.as_str();
    if !matches!(dtype, "normal" | "internal" | "observer" | "faculty_advisor") {
        return Err(AppError::bad_request("Invalid delegate type"));
    }
    if dtype == "internal"
        && (req.student_no.as_deref().unwrap_or("").trim().is_empty()
            || req.college.as_deref().unwrap_or("").trim().is_empty())
    {
        return Err(AppError::bad_request(
            "Internal delegates must provide student ID number and college",
        ));
    }
    if dtype == "faculty_advisor"
        && (req.employee_no.as_deref().unwrap_or("").trim().is_empty()
            || req.fa_college.as_deref().unwrap_or("").trim().is_empty())
    {
        return Err(AppError::bad_request(
            "Faculty advisors must provide employee ID and college",
        ));
    }

    let pw_hash = hash_password(&req.password)?;
    let verify_code = generate_6digit_code();
    let now = Utc::now().to_rfc3339();

    let mut conn = state.db.lock().unwrap();
    let require_id: bool = conn
        .query_row(
            "SELECT require_id_number FROM conference_settings WHERE id = 1",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(1)
        == 1;

    let raw_id_card = req.id_card.as_deref().unwrap_or("").trim();
    let (id_type, enc_id_card, id_card_hash) = if raw_id_card.is_empty() {
        if require_id {
            return Err(AppError::bad_request(
                "Identity document number is required for this conference (本次会议要求填写证件号)",
            ));
        }
        (
            "none".to_string(),
            format!("exempt:{}", Uuid::new_v4().simple()),
            String::new(),
        )
    } else {
        let itype = req
            .id_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "none")
            .unwrap_or("china_id")
            .to_string();
        let normalized = validate_identity_document(&itype, raw_id_card)
            .map_err(AppError::bad_request)?;
        let enc = state.cipher.encrypt(&normalized)?;
        let bidx = state.cipher.blind_index(&itype, &normalized);
        (itype, enc, bidx)
    };

    let tx = conn.transaction()?;

    if !id_card_hash.is_empty() {
        let id_exists: i64 = tx.query_row(
            "SELECT COUNT(*) FROM delegates WHERE id_card_hash = ?1",
            params![id_card_hash],
            |r| r.get(0),
        )?;
        if id_exists > 0 {
            return Err(AppError::conflict(
                "This ID / Passport number is already registered (该证件号已被注册)",
            ));
        }
    }

    // Resolve team if team delegate
    let team_id: Option<i64> = if req.participation_mode == "team" {
        let code = req.team_join_code.as_deref().unwrap_or("").trim();
        if code.len() != 4 {
            return Err(AppError::bad_request(
                "4-digit team join code is required for team delegates",
            ));
        }
        let tid: i64 = tx
            .query_row(
                "SELECT id FROM teams WHERE join_code = ?1",
                params![code],
                |r| r.get(0),
            )
            .map_err(|_| AppError::bad_request("Invalid 4-digit team join code"))?;
        Some(tid)
    } else {
        None
    };

    // Observers & Faculty Advisors do not participate in committee choice
    let (c1, c2) = if dtype == "observer" || dtype == "faculty_advisor" {
        (None, None)
    } else {
        (req.first_choice_committee_id, req.second_choice_committee_id)
    };

    let internal_status = if dtype == "internal" { "pending" } else { "none" };
    let fa_status = if dtype == "faculty_advisor" { "pending" } else { "none" };

    tx.execute(
        "INSERT INTO users (email, password_hash, account_kind, is_active, email_verified, verify_code, created_at)
         VALUES (?1, ?2, 'delegate', 1, 0, ?3, ?4)",
        params![email, pw_hash, verify_code, now],
    )?;
    let user_id = tx.last_insert_rowid();

    tx.execute(
        "INSERT INTO delegates (
            user_id, name, gender, school, phone, id_card, id_card_hash, id_type, delegate_type, participation_mode,
            team_id, first_choice_committee_id, second_choice_committee_id,
            student_id_photo, student_no, college, enrollment_year, internal_status,
            work_card_photo, fa_college, employee_no, fa_status
        ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
            ?11, ?12, ?13,
            ?14, ?15, ?16, ?17, ?18,
            ?19, ?20, ?21, ?22
        )",
        params![
            user_id,
            req.name.trim(),
            req.gender.trim(),
            req.school.trim(),
            req.phone.trim(),
            enc_id_card,
            id_card_hash,
            id_type,
            dtype,
            if team_id.is_some() { "team" } else { "individual" },
            team_id,
            c1,
            c2,
            req.student_id_photo.unwrap_or_default(),
            req.student_no.unwrap_or_default(),
            req.college.unwrap_or_default(),
            req.enrollment_year.unwrap_or_default(),
            internal_status,
            req.work_card_photo.unwrap_or_default(),
            req.fa_college.unwrap_or_default(),
            req.employee_no.unwrap_or_default(),
            fa_status,
        ],
    )?;

    record_email(
        &tx,
        &email,
        "注册确认 / Registration Confirmation",
        &format!(
            "您好 {}，感谢注册模联代表管理系统！您的邮箱验证码为：{}",
            req.name.trim(),
            verify_code
        ),
        "system",
    );
    log_audit(
        &tx,
        "delegate",
        Some(user_id),
        &email,
        "Delegate.Register",
        &format!("user:{user_id}"),
        &format!("type={dtype}, school={}", req.school.trim()),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "user_id": user_id,
        "email": email,
        "verification_code_demo": verify_code,
        "message": "Registration successful. Confirmation email sent."
    })))
}

#[derive(Deserialize)]
pub struct VerifyEmailReq {
    pub email: String,
    pub code: String,
}

/// Delegate.Register.Verify (SRS 3.1)
pub async fn verify_delegate_email(
    State(state): State<Arc<AppState>>,
    Json(req): Json<VerifyEmailReq>,
) -> AppResult<Json<Value>> {
    let email = req.email.trim().to_lowercase();
    let conn = state.db.lock().unwrap();
    let (user_id, stored_code): (i64, Option<String>) = conn
        .query_row(
            "SELECT id, verify_code FROM users WHERE email = ?1 AND account_kind = 'delegate'",
            params![email],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| AppError::not_found("Account not found"))?;

    if stored_code.as_deref() != Some(req.code.trim()) {
        return Err(AppError::bad_request("Invalid verification code"));
    }

    conn.execute(
        "UPDATE users SET email_verified = 1, verify_code = NULL WHERE id = ?1",
        params![user_id],
    )?;
    log_audit(
        &conn,
        "delegate",
        Some(user_id),
        &email,
        "Delegate.Register.Verify",
        &format!("user:{user_id}"),
        "Email verified",
    );

    Ok(Json(json!({ "ok": true, "message": "Email verified successfully" })))
}

#[derive(Deserialize)]
pub struct LoginReq {
    pub email: String,
    pub password: String,
    pub portal: Option<String>, // "delegate" | "management" | "team"
}

fn login_response(token: String, body: Value) -> AppResult<Response> {
    let mut resp = (StatusCode::OK, Json(body)).into_response();
    let cookie = make_session_cookie(&token);
    resp.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie)
            .map_err(|e| AppError::internal(format!("Cookie header error: {e}")))?,
    );
    Ok(resp)
}

/// Delegate.Login, Management.Login, Team.Login (SRS 3.1 & 3.6)
pub async fn login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LoginReq>,
) -> AppResult<Response> {
    let email = req.email.trim().to_lowercase();
    let portal = req.portal.as_deref().unwrap_or("delegate");
    state
        .rate_limiter
        .check_and_record(&format!("login:{portal}:{email}"))?;
    let conn = state.db.lock().unwrap();

    if portal == "team" {
        let (team_id, name, pw_hash, leader_id): (i64, String, String, Option<i64>) = conn
            .query_row(
                "SELECT id, name, password_hash, leader_user_id FROM teams WHERE public_email = ?1",
                params![email],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|_| AppError::unauthorized("Invalid team email or password"))?;

        if !verify_password(&req.password, &pw_hash) {
            return Err(AppError::unauthorized("Invalid team email or password"));
        }

        let token = create_session(&conn, "team", team_id, None)?;
        log_audit(
            &conn,
            "team",
            Some(team_id),
            &email,
            "Team.Login",
            &format!("team:{team_id}"),
            &format!("Team {name} logged in"),
        );

        return login_response(
            token.clone(),
            json!({
                "ok": true,
                "token": token,
                "account_kind": "team",
                "team_id": team_id,
                "team_name": name,
                "needs_leader": leader_id.is_none(),
            }),
        );
    }

    let expected_kind = if portal == "management" {
        "management"
    } else {
        "delegate"
    };

    let (user_id, pw_hash, is_active, mgmt_role): (i64, String, i64, Option<String>) = conn
        .query_row(
            "SELECT id, password_hash, is_active, mgmt_role FROM users WHERE email = ?1 AND account_kind = ?2",
            params![email, expected_kind],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|_| AppError::unauthorized("Invalid email or password"))?;

    if is_active == 0 {
        return Err(AppError::forbidden("Account has been disabled"));
    }

    if !verify_password(&req.password, &pw_hash) {
        return Err(AppError::unauthorized("Invalid email or password"));
    }

    let token = create_session(&conn, "user", user_id, None)?;
    let action = if expected_kind == "management" {
        "Management.Login"
    } else {
        "Delegate.Login"
    };
    log_audit(
        &conn,
        expected_kind,
        Some(user_id),
        &email,
        action,
        &format!("user:{user_id}"),
        "Login succeeded",
    );

    login_response(
        token.clone(),
        json!({
            "ok": true,
            "token": token,
            "account_kind": expected_kind,
            "user_id": user_id,
            "mgmt_role": mgmt_role,
        }),
    )
}

#[derive(Deserialize)]
pub struct TeamRegisterReq {
    pub name: String,
    pub public_email: String,
    pub password: String,
    pub join_code: String,
}

/// Team.Register (SRS 3.6)
pub async fn register_team(
    State(state): State<Arc<AppState>>,
    Json(req): Json<TeamRegisterReq>,
) -> AppResult<Json<Value>> {
    let email = req.public_email.trim().to_lowercase();
    let code = req.join_code.trim();
    if req.name.trim().is_empty() || !email.contains('@') {
        return Err(AppError::bad_request("Team name and valid email are required"));
    }
    if req.password.len() < 6 {
        return Err(AppError::bad_request("Password must be at least 6 characters"));
    }
    if code.len() != 4 || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(AppError::bad_request(
            "Team join code must be exactly 4 alphanumeric characters",
        ));
    }

    let pw_hash = hash_password(&req.password)?;
    let now = Utc::now().to_rfc3339();
    let conn = state.db.lock().unwrap();
    conn.execute(
        "INSERT INTO teams (name, public_email, password_hash, join_code, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![req.name.trim(), email, pw_hash, code, now],
    )?;
    let team_id = conn.last_insert_rowid();

    record_email(
        &conn,
        &email,
        "团队注册成功 / Team Registration Successful",
        &format!("团队 {} 已创建成功，4位加入口令为 {}。", req.name.trim(), code),
        "system",
    );
    log_audit(
        &conn,
        "team",
        Some(team_id),
        &email,
        "Team.Register",
        &format!("team:{team_id}"),
        &format!("join_code={code}"),
    );

    Ok(Json(json!({
        "ok": true,
        "team_id": team_id,
        "join_code": code,
        "message": "Team registered successfully"
    })))
}

#[derive(Deserialize)]
pub struct PasswordResetRequest {
    pub email: String,
    pub portal: Option<String>, // "delegate" | "management" | "team"
}

/// Delegate.Reset / Team.Reset / Management.Reset (SRS 3.1 & 3.6)
pub async fn request_password_reset(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PasswordResetRequest>,
) -> AppResult<Json<Value>> {
    let email = req.email.trim().to_lowercase();
    let portal = req.portal.as_deref().unwrap_or("delegate");
    state
        .rate_limiter
        .check_and_record(&format!("reset:{portal}:{email}"))?;
    let code = generate_6digit_code();
    let expires = (Utc::now() + Duration::minutes(30)).to_rfc3339();
    let conn = state.db.lock().unwrap();

    if portal == "team" {
        let updated = conn.execute(
            "UPDATE teams SET reset_code = ?1, reset_expires_at = ?2 WHERE public_email = ?3",
            params![code, expires, email],
        )?;
        if updated == 0 {
            return Err(AppError::not_found("Team email not found"));
        }
        record_email(
            &conn,
            &email,
            "团队密码重置验证码 / Team Password Reset Code",
            &format!("您的团队密码重置验证码为：{}（30分钟内有效）", code),
            "system",
        );
        return Ok(Json(json!({
            "ok": true,
            "reset_code_demo": code,
            "message": "Reset verification code sent to team email"
        })));
    }

    let kind = if portal == "management" {
        "management"
    } else {
        "delegate"
    };
    let updated = conn.execute(
        "UPDATE users SET reset_code = ?1, reset_expires_at = ?2 WHERE email = ?3 AND account_kind = ?4",
        params![code, expires, email, kind],
    )?;
    if updated == 0 {
        return Err(AppError::not_found("Email not found"));
    }

    record_email(
        &conn,
        &email,
        "密码重置验证码 / Password Reset Code",
        &format!("您的密码重置验证码为：{}（30分钟内有效）", code),
        "system",
    );

    Ok(Json(json!({
        "ok": true,
        "reset_code_demo": code,
        "message": "Reset verification code sent to email"
    })))
}

#[derive(Deserialize)]
pub struct PasswordResetConfirm {
    pub email: String,
    pub code: String,
    pub new_password: String,
    pub portal: Option<String>,
}

/// Delegate.Reset.Verify / Team.Reset.Verify / Management.Reset confirm
pub async fn confirm_password_reset(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PasswordResetConfirm>,
) -> AppResult<Json<Value>> {
    if req.new_password.len() < 6 {
        return Err(AppError::bad_request("Password must be at least 6 characters"));
    }
    let email = req.email.trim().to_lowercase();
    let portal = req.portal.as_deref().unwrap_or("delegate");
    let new_hash = hash_password(&req.new_password)?;
    let conn = state.db.lock().unwrap();

    if portal == "team" {
        let (tid, stored_code, exp): (i64, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT id, reset_code, reset_expires_at FROM teams WHERE public_email = ?1",
                params![email],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| AppError::not_found("Team email not found"))?;
        if stored_code.as_deref() != Some(req.code.trim()) {
            return Err(AppError::bad_request("Invalid reset code"));
        }
        if let Some(exp_str) = exp {
            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&exp_str) {
                if dt < Utc::now() {
                    return Err(AppError::bad_request("Reset code expired"));
                }
            }
        }
        conn.execute(
            "UPDATE teams SET password_hash = ?1, reset_code = NULL, reset_expires_at = NULL WHERE id = ?2",
            params![new_hash, tid],
        )?;
        log_audit(&conn, "team", Some(tid), &email, "Team.Reset.Verify", &format!("team:{tid}"), "Password reset");
        return Ok(Json(json!({ "ok": true, "message": "Team password updated" })));
    }

    let kind = if portal == "management" {
        "management"
    } else {
        "delegate"
    };
    let (uid, stored_code, exp): (i64, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT id, reset_code, reset_expires_at FROM users WHERE email = ?1 AND account_kind = ?2",
            params![email, kind],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| AppError::not_found("Account not found"))?;

    if stored_code.as_deref() != Some(req.code.trim()) {
        return Err(AppError::bad_request("Invalid reset code"));
    }
    if let Some(exp_str) = exp {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&exp_str) {
            if dt < Utc::now() {
                return Err(AppError::bad_request("Reset code expired"));
            }
        }
    }

    conn.execute(
        "UPDATE users SET password_hash = ?1, reset_code = NULL, reset_expires_at = NULL WHERE id = ?2",
        params![new_hash, uid],
    )?;
    log_audit(
        &conn,
        kind,
        Some(uid),
        &email,
        if kind == "management" { "Management.Reset" } else { "Delegate.Reset.Verify" },
        &format!("user:{uid}"),
        "Password reset",
    );

    Ok(Json(json!({ "ok": true, "message": "Password updated successfully" })))
}

pub async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let conn = state.db.lock().unwrap();
    if let Ok(ctx) = authenticate(&conn, &headers) {
        let _ = conn.execute(
            "DELETE FROM sessions WHERE token = ?1",
            params![ctx.session_token],
        );
    }
    let mut resp = (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&make_logout_cookie()).unwrap(),
    );
    Ok(resp)
}

/// Returns current logged-in session details, plus team leadership flag if delegate
pub async fn me(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;

    let mut extra = json!({});
    if ctx.is_delegate() {
        let leader_team_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM teams WHERE leader_user_id = ?1",
                params![ctx.principal_id],
                |r| r.get(0),
            )
            .ok();
        let (name, reg_no, delegate_type, is_dropped): (String, i64, String, i64) = conn
            .query_row(
                "SELECT name, reg_no, delegate_type, is_dropped FROM delegates WHERE user_id = ?1",
                params![ctx.principal_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        extra = json!({
            "name": name,
            "reg_no": reg_no,
            "delegate_type": delegate_type,
            "is_dropped": is_dropped == 1,
            "is_team_leader": leader_team_id.is_some(),
            "leader_team_id": leader_team_id,
        });
    } else if ctx.is_team_account() {
        let (name, join_code, leader_user_id): (String, String, Option<i64>) = conn.query_row(
            "SELECT name, join_code, leader_user_id FROM teams WHERE id = ?1",
            params![ctx.principal_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        extra = json!({
            "team_name": name,
            "join_code": join_code,
            "leader_user_id": leader_user_id,
            "needs_leader": leader_user_id.is_none(),
        });
    }

    Ok(Json(json!({
        "authenticated": true,
        "principal_kind": ctx.principal_kind,
        "principal_id": ctx.principal_id,
        "email": ctx.email,
        "account_kind": ctx.account_kind,
        "mgmt_role": ctx.mgmt_role,
        "assigned_committee_id": ctx.assigned_committee_id,
        "permissions": ctx.permissions,
        "impersonated_by_user_id": ctx.impersonated_by_user_id,
        "extra": extra,
    })))
}

/// Exit ForceLogin impersonation back to original admin session
pub async fn exit_impersonation(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let admin_id = ctx
        .impersonated_by_user_id
        .ok_or_else(|| AppError::bad_request("Not currently impersonating another user"))?;

    let _ = conn.execute(
        "DELETE FROM sessions WHERE token = ?1",
        params![ctx.session_token],
    );
    let new_token = create_session(&conn, "user", admin_id, None)?;
    login_response(
        new_token.clone(),
        json!({ "ok": true, "token": new_token, "restored_admin_id": admin_id }),
    )
}
