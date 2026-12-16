use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::auth::{
    authenticate, create_session, default_permissions_for_role, hash_password, log_audit,
    make_session_cookie, AuthContext, ALL_PERMISSIONS, PERM_EDIT_COMMITTEE, PERM_EDIT_CONFERENCE,
    PERM_FORCE_LOGIN, PERM_MANAGE_ACCOUNTS, PERM_UPDATE_SYSTEM,
};
use crate::db::{generate_seats_for_delegations, reset_conference_settings_to_exemplary};
use crate::error::{AppError, AppResult};
use crate::excel::parse_spreadsheet;
use crate::AppState;

fn require_committee_edit_access(ctx: &AuthContext, committee_id: i64) -> AppResult<()> {
    if ctx.has_perm(PERM_EDIT_CONFERENCE) {
        return Ok(());
    }
    if ctx.has_perm(PERM_EDIT_COMMITTEE) {
        if ctx.mgmt_role.as_deref() == Some("dais") && ctx.assigned_committee_id != Some(committee_id) {
            return Err(AppError::forbidden(
                "Committee Dais can only edit their own assigned committee (委员会主席团仅可编辑本委员会信息与席位)",
            ));
        }
        return Ok(());
    }
    Err(AppError::forbidden(
        "Missing permission to edit committee details (缺少委员会编辑权限)",
    ))
}

#[derive(Deserialize)]
pub struct UpdateConferenceReq {
    pub title_zh: String,
    pub title_en: String,
    pub overview_zh: String,
    pub overview_en: String,
    pub guide_zh: String,
    pub guide_en: String,
    pub round1_deadline: String,
    pub round2_deadline: String,
    pub payment_deadline: String,
    pub full_refund_deadline: String,
    pub half_refund_deadline: String,
    pub conference_start: String,
    pub conference_end: String,
    pub bank_card_no: String,
    pub bank_name: String,
    pub bank_holder: String,
    pub alipay_qr_path: String,
    pub alipay_email: String,
    pub alipay_name: String,
    pub cash_address: String,
    pub cash_recipient: String,
    pub cash_postal_code: String,
    pub fee_normal: f64,
    pub fee_internal: f64,
    pub fee_leader: f64,
    pub fee_observer: f64,
    pub fee_faculty_advisor: f64,
    pub fee_hotel_per_night: f64,
    pub require_id_number: Option<bool>,
}

/// Admin.BasicInfo (SRS 3.7 - strictly restricted to Super User or Admin per Item 1)
pub async fn update_conference_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<UpdateConferenceReq>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.can_edit_conference_basic_info() {
        return Err(AppError::forbidden(
            "Only Super Team or Admin can edit conference basic information (仅最高权限团队或管理员可修改会议基本信息)",
        ));
    }

    let req_id_flag = if req.require_id_number.unwrap_or(true) { 1 } else { 0 };

    conn.execute(
        "UPDATE conference_settings SET
            title_zh = ?1, title_en = ?2, overview_zh = ?3, overview_en = ?4,
            guide_zh = ?5, guide_en = ?6,
            round1_deadline = ?7, round2_deadline = ?8, payment_deadline = ?9,
            full_refund_deadline = ?10, half_refund_deadline = ?11,
            conference_start = ?12, conference_end = ?13,
            bank_card_no = ?14, bank_name = ?15, bank_holder = ?16,
            alipay_qr_path = ?17, alipay_email = ?18, alipay_name = ?19,
            cash_address = ?20, cash_recipient = ?21, cash_postal_code = ?22,
            fee_normal = ?23, fee_internal = ?24, fee_leader = ?25,
            fee_observer = ?26, fee_faculty_advisor = ?27, fee_hotel_per_night = ?28,
            require_id_number = ?29
         WHERE id = 1",
        params![
            req.title_zh,
            req.title_en,
            req.overview_zh,
            req.overview_en,
            req.guide_zh,
            req.guide_en,
            req.round1_deadline,
            req.round2_deadline,
            req.payment_deadline,
            req.full_refund_deadline,
            req.half_refund_deadline,
            req.conference_start,
            req.conference_end,
            req.bank_card_no,
            req.bank_name,
            req.bank_holder,
            req.alipay_qr_path,
            req.alipay_email,
            req.alipay_name,
            req.cash_address,
            req.cash_recipient,
            req.cash_postal_code,
            req.fee_normal,
            req.fee_internal,
            req.fee_leader,
            req.fee_observer,
            req.fee_faculty_advisor,
            req.fee_hotel_per_night,
            req_id_flag,
        ],
    )?;

    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.BasicInfo",
        "conference_settings",
        "Updated conference basic info, deadlines, payment config, and fees",
    );

    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct CommitteeUpsertReq {
    pub name: String,
    pub topic1: String,
    pub topic2: Option<String>,
    pub delegation_count: i64,
    pub exec_type: String,      // regular | special | crisis_linked | mpc
    pub delegate_mode: String,  // single | double | multi | crisis_linked | mpc
    pub delegates_per_delegation: i64,
    pub round2_type: String,    // none | written | interview
    pub round1_prompt_path: Option<String>,
    pub round2_prompt_path: Option<String>,
    pub delegations: Option<Vec<String>>,
}

/// Admin.BasicInfo.CommitteeInfo - Create committee + auto-generate seats (SRS 3.7)
pub async fn create_committee(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CommitteeUpsertReq>,
) -> AppResult<Json<Value>> {
    if req.name.trim().is_empty() || req.topic1.trim().is_empty() {
        return Err(AppError::bad_request("Committee name and Topic 1 are required"));
    }
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_EDIT_CONFERENCE)?;

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO committees (
            name, topic1, topic2, delegation_count, exec_type, delegate_mode,
            delegates_per_delegation, round2_type, round1_prompt_path, round2_prompt_path, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            req.name.trim(),
            req.topic1.trim(),
            req.topic2.unwrap_or_default().trim(),
            req.delegation_count.max(1),
            req.exec_type,
            req.delegate_mode,
            req.delegates_per_delegation.max(1),
            req.round2_type,
            req.round1_prompt_path.unwrap_or_default(),
            req.round2_prompt_path.unwrap_or_default(),
            now,
        ],
    )?;
    let cid = tx.last_insert_rowid();

    let mut seats_created = 0usize;
    if let Some(dels) = &req.delegations {
        seats_created = generate_seats_for_delegations(
            &tx,
            cid,
            &req.exec_type,
            &req.delegate_mode,
            req.delegates_per_delegation,
            dels,
        )?;
    }
    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.BasicInfo.CommitteeInfo",
        &format!("committee:{cid}"),
        &format!("Created {} with {} seats", req.name.trim(), seats_created),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "committee_id": cid, "seats_created": seats_created })))
}

/// Admin.BasicInfo.CommitteeInfo - Update committee (accessible by Admin, Super Team, or scoped Dais per Item 6)
pub async fn update_committee(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(committee_id): Path<i64>,
    Json(req): Json<CommitteeUpsertReq>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    require_committee_edit_access(&ctx, committee_id)?;

    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE committees SET
            name = ?1, topic1 = ?2, topic2 = ?3, delegation_count = ?4,
            exec_type = ?5, delegate_mode = ?6, delegates_per_delegation = ?7,
            round2_type = ?8,
            round1_prompt_path = COALESCE(?9, round1_prompt_path),
            round2_prompt_path = COALESCE(?10, round2_prompt_path)
         WHERE id = ?11",
        params![
            req.name.trim(),
            req.topic1.trim(),
            req.topic2.unwrap_or_default().trim(),
            req.delegation_count.max(1),
            req.exec_type,
            req.delegate_mode,
            req.delegates_per_delegation.max(1),
            req.round2_type,
            req.round1_prompt_path,
            req.round2_prompt_path,
            committee_id,
        ],
    )?;

    let mut seats_created = 0usize;
    if let Some(dels) = &req.delegations {
        seats_created = generate_seats_for_delegations(
            &tx,
            committee_id,
            &req.exec_type,
            &req.delegate_mode,
            req.delegates_per_delegation,
            dels,
        )?;
    }

    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.BasicInfo.CommitteeInfo",
        &format!("committee:{committee_id}"),
        &format!("Updated committee; added {seats_created} seats"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "seats_created": seats_created })))
}

pub async fn delete_committee(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(committee_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_EDIT_CONFERENCE)?;

    conn.execute("DELETE FROM committees WHERE id = ?1", params![committee_id])?;
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.BasicInfo.CommitteeInfo",
        &format!("committee:{committee_id}"),
        "Deleted committee",
    );
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct AddDelegationsReq {
    pub delegations: Vec<String>,
}

/// Add delegations manually -> auto-generate seats according to committee mode (SRS 3.7 & Item 6)
pub async fn add_committee_delegations(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(committee_id): Path<i64>,
    Json(req): Json<AddDelegationsReq>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    require_committee_edit_access(&ctx, committee_id)?;

    let (exec_type, delegate_mode, per_del): (String, String, i64) = conn.query_row(
        "SELECT exec_type, delegate_mode, delegates_per_delegation FROM committees WHERE id = ?1",
        params![committee_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;

    let tx = conn.transaction()?;
    let created = generate_seats_for_delegations(
        &tx,
        committee_id,
        &exec_type,
        &delegate_mode,
        per_del,
        &req.delegations,
    )?;
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "delegations_received": req.delegations.len(),
        "seats_created": created,
    })))
}

/// Upload Excel/CSV delegation roster for a committee -> auto-generate seats (SRS 3.7 & Item 6)
pub async fn import_committee_delegations_excel(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(committee_id): Path<i64>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    let (actor_id, actor_email, exec_type, delegate_mode, per_del) = {
        let conn = state.db.lock().unwrap();
        let ctx = authenticate(&conn, &headers)?;
        require_committee_edit_access(&ctx, committee_id)?;
        let (et, dm, pd): (String, String, i64) = conn.query_row(
            "SELECT exec_type, delegate_mode, delegates_per_delegation FROM committees WHERE id = ?1",
            params![committee_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        (ctx.principal_id, ctx.email, et, dm, pd)
    };

    let field = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(format!("Invalid upload: {e}")))?
        .ok_or_else(|| AppError::bad_request("Excel/CSV file required"))?;

    let filename = field
        .file_name()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "delegations.xlsx".to_string());
    let data = field
        .bytes()
        .await
        .map_err(|e| AppError::bad_request(format!("Read error: {e}")))?;

    let rows = parse_spreadsheet(&filename, &data)?;
    let mut delegations = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        if let Some(first) = row.first() {
            let trimmed = first.trim();
            if idx == 0
                && (trimmed.eq_ignore_ascii_case("delegation")
                    || trimmed.eq_ignore_ascii_case("country")
                    || trimmed == "代表团"
                    || trimmed == "国家")
            {
                continue;
            }
            if !trimmed.is_empty() {
                delegations.push(trimmed.to_string());
            }
        }
    }

    let mut conn = state.db.lock().unwrap();
    let tx = conn.transaction()?;
    let created = generate_seats_for_delegations(
        &tx,
        committee_id,
        &exec_type,
        &delegate_mode,
        per_del,
        &delegations,
    )?;
    log_audit(
        &tx,
        "management",
        Some(actor_id),
        &actor_email,
        "Admin.BasicInfo.CommitteeInfo",
        &format!("committee:{committee_id}"),
        &format!("Imported {} delegations from {filename}, created {created} seats", delegations.len()),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "delegations": delegations,
        "seats_created": created,
    })))
}

#[derive(Deserialize)]
pub struct AddSeatReq {
    pub delegation_name: String,
    pub seat_label: Option<String>,
    pub role_type: Option<String>, // delegate | editor_in_chief | journalist | observer
}

/// Add a single position/seat to a committee (Item 6 - Dais / Super Team / Admin)
pub async fn add_committee_seat(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(committee_id): Path<i64>,
    Json(req): Json<AddSeatReq>,
) -> AppResult<Json<Value>> {
    let dname = req.delegation_name.trim();
    if dname.is_empty() {
        return Err(AppError::bad_request("Delegation / Country name is required"));
    }
    let label = req
        .seat_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(dname);
    let rtype = req
        .role_type
        .as_deref()
        .filter(|r| matches!(*r, "delegate" | "editor_in_chief" | "journalist" | "observer"))
        .unwrap_or("delegate");

    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    require_committee_edit_access(&ctx, committee_id)?;

    conn.execute(
        "INSERT INTO seats (committee_id, delegation_name, seat_label, role_type)
         VALUES (?1, ?2, ?3, ?4)",
        params![committee_id, dname, label, rtype],
    )?;
    let seat_id = conn.last_insert_rowid();
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Committee.AddSeat",
        &format!("committee:{committee_id}"),
        &format!("seat_id={seat_id}, label={label}"),
    );

    Ok(Json(json!({ "ok": true, "seat_id": seat_id, "seat_label": label })))
}

/// Remove a single position/seat from a committee (Item 6 - Dais / Super Team / Admin)
pub async fn delete_committee_seat(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((committee_id, seat_id)): Path<(i64, i64)>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    require_committee_edit_access(&ctx, committee_id)?;

    let tx = conn.transaction()?;
    let label: String = tx
        .query_row(
            "SELECT seat_label FROM seats WHERE id = ?1 AND committee_id = ?2",
            params![seat_id, committee_id],
            |r| r.get(0),
        )
        .map_err(|_| AppError::not_found("Seat not found in this committee"))?;

    tx.execute(
        "UPDATE delegates SET assigned_seat_id = NULL WHERE assigned_seat_id = ?1",
        params![seat_id],
    )?;
    tx.execute(
        "DELETE FROM seats WHERE id = ?1 AND committee_id = ?2",
        params![seat_id, committee_id],
    )?;
    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Committee.DeleteSeat",
        &format!("committee:{committee_id}"),
        &format!("seat_id={seat_id}, label={label}"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SpecialServiceReq {
    pub title_zh: String,
    pub title_en: String,
    pub fee: f64,
    pub description_zh: String,
    pub description_en: String,
    pub media_url: Option<String>,
}

pub async fn create_special_service(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SpecialServiceReq>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_EDIT_CONFERENCE)?;

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO special_services (title_zh, title_en, fee, description_zh, description_en, media_url, is_active, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)",
        params![
            req.title_zh.trim(),
            req.title_en.trim(),
            req.fee,
            req.description_zh,
            req.description_en,
            req.media_url.unwrap_or_default(),
            now,
        ],
    )?;
    let id = conn.last_insert_rowid();
    Ok(Json(json!({ "ok": true, "id": id })))
}

pub async fn delete_special_service(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_EDIT_CONFERENCE)?;
    conn.execute("UPDATE special_services SET is_active = 0 WHERE id = ?1", params![id])?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct AccountSearchQuery {
    pub q: Option<String>,
    pub kind: Option<String>,
}

/// Admin.AccountCtrl (SRS 3.7)
pub async fn list_accounts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AccountSearchQuery>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_ACCOUNTS)?;

    let search = query.q.unwrap_or_default().trim().to_string();
    let pattern = format!("%{search}%");
    let kind = query.kind.unwrap_or_default();

    let mut stmt = conn.prepare(
        "SELECT u.id, u.email, u.account_kind, u.is_active, u.mgmt_role,
                u.assigned_committee_id, c.name, u.permissions_json, d.name, u.created_at
         FROM users u
         LEFT JOIN committees c ON c.id = u.assigned_committee_id
         LEFT JOIN delegates d ON d.user_id = u.id
         WHERE (?1 = '' OR u.account_kind = ?1)
           AND (?2 = '' OR u.email LIKE ?3 OR COALESCE(d.name, '') LIKE ?3 OR COALESCE(u.mgmt_role, '') LIKE ?3)
         ORDER BY u.id ASC",
    )?;
    let accounts: Vec<Value> = stmt
        .query_map(params![kind, search, pattern], |r| {
            let perms_str: Option<String> = r.get(7)?;
            let perms: Vec<String> = perms_str
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "email": r.get::<_, String>(1)?,
                "account_kind": r.get::<_, String>(2)?,
                "is_active": r.get::<_, i64>(3)? == 1,
                "mgmt_role": r.get::<_, Option<String>>(4)?,
                "assigned_committee_id": r.get::<_, Option<i64>>(5)?,
                "assigned_committee_name": r.get::<_, Option<String>>(6)?,
                "permissions": perms,
                "delegate_name": r.get::<_, Option<String>>(8)?,
                "created_at": r.get::<_, String>(9)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({
        "accounts": accounts,
        "all_permissions": ALL_PERMISSIONS,
    })))
}

#[derive(Deserialize)]
pub struct CreateAccountEntry {
    pub email: String,
    pub password: String,
    pub role: String,
    pub assigned_committee_id: Option<i64>,
    pub permissions: Option<Vec<String>>,
}

#[derive(Deserialize)]
pub struct BatchCreateAccountsReq {
    pub accounts: Vec<CreateAccountEntry>,
}

/// Admin.AccountCtrl.Add (single or batch, SRS 3.7)
pub async fn create_accounts_batch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<BatchCreateAccountsReq>,
) -> AppResult<Json<Value>> {
    if req.accounts.is_empty() {
        return Err(AppError::bad_request("Provide at least one account"));
    }
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_ACCOUNTS)?;

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    let mut created = 0usize;
    for acc in &req.accounts {
        let email = acc.email.trim().to_lowercase();
        if !email.contains('@') || acc.password.len() < 6 {
            return Err(AppError::bad_request(format!(
                "Invalid email or password (min 6 chars) for {email}"
            )));
        }
        let pw_hash = hash_password(&acc.password)?;
        let perms = acc
            .permissions
            .clone()
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| default_permissions_for_role(&acc.role));
        let perms_json = serde_json::to_string(&perms).unwrap();
        tx.execute(
            "INSERT INTO users (email, password_hash, account_kind, is_active, email_verified, mgmt_role, assigned_committee_id, permissions_json, created_at)
             VALUES (?1, ?2, 'management', 1, 1, ?3, ?4, ?5, ?6)",
            params![email, pw_hash, acc.role, acc.assigned_committee_id, perms_json, now],
        )?;
        created += 1;
    }

    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.AccountCtrl.Add",
        "users",
        &format!("Created {created} management account(s)"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "created": created })))
}

/// Admin.AccountCtrl.Add via Excel/CSV upload (columns: email, password, role, [committee_id])
pub async fn import_accounts_excel(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    let (actor_id, actor_email) = {
        let conn = state.db.lock().unwrap();
        let ctx = authenticate(&conn, &headers)?;
        ctx.require_perm(PERM_MANAGE_ACCOUNTS)?;
        (ctx.principal_id, ctx.email)
    };

    let field = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(format!("Invalid upload: {e}")))?
        .ok_or_else(|| AppError::bad_request("Excel/CSV file required"))?;
    let filename = field
        .file_name()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "accounts.xlsx".to_string());
    let data = field
        .bytes()
        .await
        .map_err(|e| AppError::bad_request(format!("Read error: {e}")))?;

    let rows = parse_spreadsheet(&filename, &data)?;
    let now = Utc::now().to_rfc3339();
    let mut conn = state.db.lock().unwrap();
    let tx = conn.transaction()?;
    let mut created = 0usize;

    for (idx, row) in rows.iter().enumerate() {
        if row.len() < 3 {
            continue;
        }
        let email = row[0].trim().to_lowercase();
        if idx == 0 && (email == "email" || email == "邮箱") {
            continue;
        }
        let password = row[1].trim();
        let role = row[2].trim();
        let cid = row.get(3).and_then(|s| s.trim().parse::<i64>().ok());
        if !email.contains('@') || password.len() < 6 {
            continue;
        }
        let pw_hash = hash_password(password)?;
        let perms_json = serde_json::to_string(&default_permissions_for_role(role)).unwrap();
        let res = tx.execute(
            "INSERT OR IGNORE INTO users (email, password_hash, account_kind, is_active, email_verified, mgmt_role, assigned_committee_id, permissions_json, created_at)
             VALUES (?1, ?2, 'management', 1, 1, ?3, ?4, ?5, ?6)",
            params![email, pw_hash, role, cid, perms_json, now],
        )?;
        created += res;
    }

    log_audit(
        &tx,
        "management",
        Some(actor_id),
        &actor_email,
        "Admin.AccountCtrl.Add",
        &filename,
        &format!("Imported {created} management accounts"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "created": created })))
}

#[derive(Deserialize)]
pub struct UpdatePermissionsReq {
    pub role: Option<String>,
    pub assigned_committee_id: Option<i64>,
    pub permissions: Vec<String>,
    pub is_active: Option<bool>,
}

/// Update granular permissions / reactivate account (SRS Section 2.3 & SE-1, Admin protected per Item 2)
pub async fn update_account_permissions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Json(req): Json<UpdatePermissionsReq>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_ACCOUNTS)?;

    let existing_role: Option<String> = conn
        .query_row(
            "SELECT mgmt_role FROM users WHERE id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .map_err(|_| AppError::not_found("Account not found"))?;

    if existing_role.as_deref() == Some("admin") {
        if req.is_active == Some(false) {
            return Err(AppError::forbidden(
                "Administrator accounts cannot be deactivated (管理员账户不可停用)",
            ));
        }
        if let Some(new_role) = req.role.as_deref() {
            if new_role != "admin" {
                return Err(AppError::forbidden(
                    "Administrator accounts cannot be demoted (管理员角色不可降级)",
                ));
            }
        }
        if !req.permissions.iter().any(|p| p == PERM_MANAGE_ACCOUNTS) {
            return Err(AppError::forbidden(
                "Cannot strip manage_accounts permission from an Administrator account",
            ));
        }
    }

    let perms_json = serde_json::to_string(&req.permissions).unwrap();
    conn.execute(
        "UPDATE users
         SET mgmt_role = COALESCE(?1, mgmt_role),
             assigned_committee_id = ?2,
             permissions_json = ?3,
             is_active = COALESCE(?4, is_active)
         WHERE id = ?5",
        params![
            req.role,
            req.assigned_committee_id,
            perms_json,
            req.is_active.map(|b| if b { 1 } else { 0 }),
            user_id,
        ],
    )?;
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.AccountCtrl.UpdatePerms",
        &format!("user:{user_id}"),
        &perms_json,
    );
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct DeleteAccountsReq {
    pub user_ids: Vec<i64>,
}

/// Admin.AccountCtrl.Delete (SRS 3.7 - protects ALL Admin accounts per Item 2)
pub async fn deactivate_accounts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<DeleteAccountsReq>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_ACCOUNTS)?;

    // Item 2: Reject if any target account is an admin
    for uid in &req.user_ids {
        let role: Option<String> = conn
            .query_row(
                "SELECT mgmt_role FROM users WHERE id = ?1",
                params![uid],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        if role.as_deref() == Some("admin") {
            return Err(AppError::forbidden(
                "Administrator accounts cannot be deleted or deactivated (管理员账户受保护，不可删除或停用)",
            ));
        }
    }

    let tx = conn.transaction()?;
    let mut count = 0usize;
    for uid in &req.user_ids {
        if *uid == ctx.principal_id {
            continue;
        }
        count += tx.execute(
            "UPDATE users SET is_active = 0 WHERE id = ?1 AND COALESCE(mgmt_role, '') != 'admin'",
            params![uid],
        )?;
        tx.execute(
            "DELETE FROM sessions WHERE principal_kind = 'user' AND principal_id = ?1",
            params![uid],
        )?;
    }
    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.AccountCtrl.Delete",
        "users",
        &format!("Deactivated {count} account(s)"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "deactivated": count })))
}

#[derive(Deserialize)]
pub struct BatchDeactivateScopeReq {
    pub scope: String, // "delegates" | "non_admin_staff" | "all_non_admin"
}

/// Batch deactivate accounts by scope while always protecting Admin accounts (Item 3)
pub async fn batch_deactivate_by_scope(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<BatchDeactivateScopeReq>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_ACCOUNTS)?;

    let tx = conn.transaction()?;
    let deactivated = match req.scope.as_str() {
        "delegates" => tx.execute(
            "UPDATE users SET is_active = 0 WHERE account_kind = 'delegate' AND is_active = 1",
            [],
        )?,
        "non_admin_staff" => tx.execute(
            "UPDATE users SET is_active = 0
             WHERE account_kind = 'management' AND COALESCE(mgmt_role, '') != 'admin' AND is_active = 1",
            [],
        )?,
        "all_non_admin" => tx.execute(
            "UPDATE users SET is_active = 0
             WHERE COALESCE(mgmt_role, '') != 'admin' AND is_active = 1",
            [],
        )?,
        _ => {
            return Err(AppError::bad_request(
                "Invalid scope; use delegates, non_admin_staff, or all_non_admin",
            ));
        }
    };

    tx.execute(
        "DELETE FROM sessions
         WHERE principal_kind = 'team'
            OR (principal_kind = 'user' AND principal_id IN (SELECT id FROM users WHERE is_active = 0))",
        [],
    )?;

    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.AccountCtrl.BatchDeactivate",
        &req.scope,
        &format!("Batch deactivated {deactivated} non-admin account(s)"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "deactivated": deactivated })))
}

#[derive(Deserialize)]
pub struct ResetSystemReq {
    pub confirm: String,
}

/// Reset the entire system to a fresh state: exemplary basic info and ONLY the current admin account (Item 3)
pub async fn reset_system(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<ResetSystemReq>,
) -> AppResult<Json<Value>> {
    if req.confirm.trim() != "RESET" {
        return Err(AppError::bad_request(
            "Type RESET to confirm full system reset (请输入 RESET 以确认重置系统)",
        ));
    }

    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_UPDATE_SYSTEM)?;
    if ctx.mgmt_role.as_deref() != Some("admin") {
        return Err(AppError::forbidden(
            "Only Administrator accounts can reset the system (仅管理员可执行系统重置)",
        ));
    }

    let tx = conn.transaction()?;
    tx.execute("DELETE FROM refund_requests", [])?;
    tx.execute("DELETE FROM order_items", [])?;
    tx.execute("DELETE FROM special_service_enrollments", [])?;
    tx.execute("DELETE FROM orders", [])?;
    tx.execute("DELETE FROM interview_slots", [])?;
    tx.execute("DELETE FROM delegates", [])?;
    tx.execute("DELETE FROM teams", [])?;
    tx.execute("DELETE FROM seats", [])?;
    tx.execute("DELETE FROM committees", [])?;
    tx.execute("DELETE FROM special_services", [])?;
    tx.execute("DELETE FROM notifications", [])?;
    tx.execute(
        "DELETE FROM sessions WHERE token != ?1",
        params![ctx.session_token],
    )?;
    // Keep ONLY the active admin account
    tx.execute(
        "UPDATE users SET assigned_committee_id = NULL WHERE id = ?1",
        params![ctx.principal_id],
    )?;
    tx.execute("DELETE FROM users WHERE id != ?1", params![ctx.principal_id])?;
    reset_conference_settings_to_exemplary(&tx)?;
    tx.execute("DELETE FROM audit_logs", [])?;
    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.ResetSystem",
        "system",
        "System reset to fresh exemplary state; only admin account preserved",
    );
    tx.commit()?;

    // Clean uploaded files (keeping .gitkeep)
    if let Ok(entries) = std::fs::read_dir(&state.config.upload_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().and_then(|n| n.to_str()) == Some(".gitkeep") {
                continue;
            }
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    Ok(Json(json!({
        "ok": true,
        "message": "System reset to fresh state. Basic info is exemplary text and only the admin account exists."
    })))
}

#[derive(Deserialize)]
pub struct ForceLoginReq {
    pub email: String,
    pub portal: Option<String>, // "user" (default) | "team"
}

/// Admin.ForceLogin (SRS 3.7 - standalone hidden feature, login without password)
pub async fn force_login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<ForceLoginReq>,
) -> AppResult<Response> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_FORCE_LOGIN)?;

    let email = req.email.trim().to_lowercase();
    let is_team = req.portal.as_deref() == Some("team");

    let (target_kind, target_id, account_kind) = if is_team {
        let tid: i64 = conn
            .query_row(
                "SELECT id FROM teams WHERE public_email = ?1",
                params![email],
                |r| r.get(0),
            )
            .map_err(|_| AppError::not_found("Team email not found"))?;
        ("team", tid, "team".to_string())
    } else {
        let (uid, akind): (i64, String) = conn
            .query_row(
                "SELECT id, account_kind FROM users WHERE email = ?1",
                params![email],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| AppError::not_found("User email not found"))?;
        ("user", uid, akind)
    };

    let token = create_session(&conn, target_kind, target_id, Some(ctx.principal_id))?;
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.ForceLogin",
        &format!("{target_kind}:{target_id}"),
        &format!("Force logged in as {email}"),
    );

    let mut resp = (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "token": token,
            "target_email": email,
            "account_kind": account_kind,
        })),
    )
        .into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&make_session_cookie(&token)).unwrap(),
    );
    Ok(resp)
}

#[derive(Deserialize)]
pub struct SystemUpdateReq {
    pub system_version: String,
    pub maintenance_notice: String,
}

/// Admin.Update (SRS 3.7)
pub async fn update_system_info(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SystemUpdateReq>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_UPDATE_SYSTEM)?;

    conn.execute(
        "UPDATE conference_settings SET system_version = ?1, maintenance_notice = ?2 WHERE id = 1",
        params![req.system_version.trim(), req.maintenance_notice.trim()],
    )?;
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.Update",
        "system",
        &format!("version={}, notice={}", req.system_version.trim(), req.maintenance_notice.trim()),
    );

    Ok(Json(json!({ "ok": true })))
}

/// Audit log viewer (SRS SE-3)
pub async fn list_audit_logs(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_ACCOUNTS)?;

    let mut stmt = conn.prepare(
        "SELECT id, actor_kind, actor_id, actor_email, action, target, details, created_at
         FROM audit_logs ORDER BY id DESC LIMIT 200",
    )?;
    let logs: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "actor_kind": r.get::<_, String>(1)?,
                "actor_id": r.get::<_, Option<i64>>(2)?,
                "actor_email": r.get::<_, String>(3)?,
                "action": r.get::<_, String>(4)?,
                "target": r.get::<_, String>(5)?,
                "details": r.get::<_, String>(6)?,
                "created_at": r.get::<_, String>(7)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({ "logs": logs })))
}

/// Download consistent SQLite database backup file (SRS SA-1 / IN-2)
pub async fn download_db_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_UPDATE_SYSTEM)?;

    let backup_dir = state
        .config
        .database_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("data"))
        .join("backups");
    std::fs::create_dir_all(&backup_dir)?;
    let stamp = Utc::now().format("%Y%m%d-%H%M%S");
    let filename = format!("mun-backup-{stamp}.db");
    let dest_path = backup_dir.join(&filename);
    let dest_str = dest_path.to_string_lossy().replace('\'', "''");

    conn.execute_batch(&format!("VACUUM INTO '{dest_str}';"))?;
    let bytes = std::fs::read(&dest_path)?;

    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Admin.Backup",
        &filename,
        &format!("size={} bytes", bytes.len()),
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/x-sqlite3")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from(bytes))
        .map_err(|e| AppError::internal(format!("Backup response error: {e}")))
}
