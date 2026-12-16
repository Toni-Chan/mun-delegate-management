use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use chrono::Utc;
use rand::Rng;
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::auth::{
    authenticate, log_audit, mask_id_card, AuthContext, PERM_ASSIGN_COMMITTEE, PERM_ASSIGN_SEAT,
    PERM_DROP_DELEGATE, PERM_EDIT_DELEGATES, PERM_MANAGE_SPECIAL, PERM_PROCESS_REFUND,
    PERM_VERIFY_FA, PERM_VERIFY_INTERNAL, PERM_VERIFY_PAYMENT, PERM_VIEW_DELEGATES,
    PERM_VIEW_PAYMENTS,
};
use crate::crypto::{validate_identity_document, SensitiveDataCipher};
use crate::error::{AppError, AppResult};
use crate::excel::build_xlsx;
use crate::notifications::{record_email, record_sms, send_253_sms_if_configured};
use crate::AppState;

fn xlsx_response(filename: &str, bytes: Vec<u8>) -> AppResult<Response> {
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        )
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from(bytes))
        .map_err(|e| AppError::internal(format!("Failed to build response: {e}")))
}

/// Management.Initialize / Dashboard metrics (SRS 3.2)
pub async fn get_dashboard(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_management() {
        return Err(AppError::forbidden("Management account required"));
    }

    let total_registered: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE is_dropped = 0",
        [],
        |r| r.get(0),
    )?;
    let unassigned_committee: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates
         WHERE is_dropped = 0 AND delegate_type NOT IN ('observer', 'faculty_advisor')
           AND assigned_committee_id IS NULL",
        [],
        |r| r.get(0),
    )?;
    let committee_assigned_no_seat: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates
         WHERE is_dropped = 0 AND assigned_committee_id IS NOT NULL AND assigned_seat_id IS NULL",
        [],
        |r| r.get(0),
    )?;
    let seat_assigned: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE is_dropped = 0 AND assigned_seat_id IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    let dropped_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE is_dropped = 1",
        [],
        |r| r.get(0),
    )?;
    let drop_requests_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE is_dropped = 0 AND drop_requested = 1",
        [],
        |r| r.get(0),
    )?;

    let fee_normal: f64 = conn.query_row(
        "SELECT fee_normal FROM conference_settings WHERE id = 1",
        [],
        |r| r.get(0),
    )?;
    let (paid_count, paid_metric_type) = if fee_normal > 0.0 {
        let c: i64 = conn.query_row(
            "SELECT COUNT(DISTINCT oi.delegate_user_id)
             FROM order_items oi
             JOIN delegates d ON d.user_id = oi.delegate_user_id
             WHERE d.is_dropped = 0 AND oi.item_type = 'conference_fee' AND oi.status = 'paid'",
            [],
            |r| r.get(0),
        )?;
        (c, "conference_fee")
    } else {
        let c: i64 = conn.query_row(
            "SELECT COUNT(DISTINCT oi.delegate_user_id)
             FROM order_items oi
             JOIN delegates d ON d.user_id = oi.delegate_user_id
             WHERE d.is_dropped = 0 AND oi.item_type = 'hotel' AND oi.status = 'paid'",
            [],
            |r| r.get(0),
        )?;
        (c, "hotel_fee")
    };

    let pending_internal: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE is_dropped = 0 AND internal_status = 'pending'",
        [],
        |r| r.get(0),
    )?;
    let pending_fa: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE is_dropped = 0 AND fa_status = 'pending'",
        [],
        |r| r.get(0),
    )?;
    let pending_orders: i64 = conn.query_row(
        "SELECT COUNT(*) FROM orders WHERE status = 'pending'",
        [],
        |r| r.get(0),
    )?;
    let pending_refunds: i64 = conn.query_row(
        "SELECT COUNT(*) FROM refund_requests WHERE status = 'pending'",
        [],
        |r| r.get(0),
    )?;
    let team_count: i64 = conn.query_row("SELECT COUNT(*) FROM teams", [], |r| r.get(0))?;

    // Team statistics summary
    let mut team_stmt = conn.prepare(
        "SELECT t.id, t.name, t.public_email, t.join_code, ld.name,
                (SELECT COUNT(*) FROM delegates d WHERE d.team_id = t.id AND d.is_dropped = 0) AS member_count
         FROM teams t
         LEFT JOIN delegates ld ON ld.user_id = t.leader_user_id
         ORDER BY t.id ASC",
    )?;
    let teams: Vec<Value> = team_stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "public_email": r.get::<_, String>(2)?,
                "join_code": r.get::<_, String>(3)?,
                "leader_name": r.get::<_, Option<String>>(4)?,
                "member_count": r.get::<_, i64>(5)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({
        "stats": {
            "total_registered": total_registered,
            "unassigned_committee": unassigned_committee,
            "committee_assigned_no_seat": committee_assigned_no_seat,
            "seat_assigned": seat_assigned,
            "paid_count": paid_count,
            "paid_metric_type": paid_metric_type,
            "dropped_count": dropped_count,
            "drop_requests_count": drop_requests_count,
            "pending_internal": pending_internal,
            "pending_fa": pending_fa,
            "pending_orders": pending_orders,
            "pending_refunds": pending_refunds,
            "team_count": team_count,
        },
        "teams": teams,
    })))
}

#[derive(Deserialize)]
pub struct DelegateListQuery {
    pub dropped: Option<bool>,
    pub sort_by: Option<String>,
    pub sort_dir: Option<String>,
    pub q: Option<String>,
    pub committee_id: Option<i64>,
    pub priority_round2: Option<bool>,
    pub include_full_id: Option<bool>,
}

fn query_delegates_list(
    conn: &Connection,
    cipher: &SensitiveDataCipher,
    ctx: &AuthContext,
    dropped: bool,
    q: Option<&str>,
    committee_filter: Option<i64>,
    sort_by: Option<&str>,
    sort_dir: Option<&str>,
    priority_round2: bool,
    include_full_id: bool,
) -> AppResult<Vec<Value>> {
    let can_reveal_id_card = ctx.can_view_id_card();
    let expose_full_id = include_full_id && can_reveal_id_card;
    let dir = if sort_dir.unwrap_or("asc").eq_ignore_ascii_case("desc") {
        "DESC"
    } else {
        "ASC"
    };
    let order_col = match sort_by.unwrap_or("reg_no") {
        "name" => "d.name",
        "school" => "d.school",
        "delegate_type" => "d.delegate_type",
        "committee" => "ac.name",
        "seat" => "s.seat_label",
        "paid" => "paid_total",
        "reviewed" => "CASE WHEN d.round1_review != '' THEN 1 ELSE 0 END",
        _ => "d.reg_no",
    };

    let priority_prefix = if priority_round2 {
        "CASE WHEN d.round2_submitted_at IS NOT NULL OR EXISTS(SELECT 1 FROM interview_slots is2 WHERE is2.delegate_user_id = d.user_id) THEN 0 ELSE 1 END ASC, "
    } else {
        ""
    };

    let sql = format!(
        "SELECT d.reg_no, d.user_id, u.email, u.email_verified, d.pending_email,
                d.name, d.gender, d.school, d.phone, d.id_card,
                d.delegate_type, d.participation_mode, d.team_id, t.name,
                d.first_choice_committee_id, c1.name,
                d.second_choice_committee_id, c2.name,
                d.student_id_photo, d.student_no, d.college, d.enrollment_year, d.internal_status,
                d.work_card_photo, d.fa_college, d.employee_no, d.fa_status,
                d.round1_file_path, d.round1_submitted_at, d.round1_review,
                d.assigned_committee_id, ac.name, ac.round2_type,
                d.round2_file_path, d.round2_submitted_at, d.round2_review,
                d.assigned_seat_id, s.seat_label,
                d.is_dropped, d.drop_requested,
                COALESCE((SELECT SUM(oi.amount) FROM order_items oi WHERE oi.delegate_user_id = d.user_id AND oi.status = 'paid'), 0.0) AS paid_total,
                COALESCE((SELECT SUM(oi.amount) FROM order_items oi WHERE oi.delegate_user_id = d.user_id AND oi.status = 'pending'), 0.0) AS pending_total,
                d.id_type,
                COALESCE((SELECT SUM(oi.nights) FROM order_items oi WHERE oi.delegate_user_id = d.user_id AND oi.item_type = 'hotel' AND oi.status != 'refunded'), 0) AS hotel_nights
         FROM delegates d
         JOIN users u ON u.id = d.user_id
         LEFT JOIN teams t ON t.id = d.team_id
         LEFT JOIN committees c1 ON c1.id = d.first_choice_committee_id
         LEFT JOIN committees c2 ON c2.id = d.second_choice_committee_id
         LEFT JOIN committees ac ON ac.id = d.assigned_committee_id
         LEFT JOIN seats s ON s.id = d.assigned_seat_id
         WHERE d.is_dropped = ?1
           AND (?2 IS NULL OR d.assigned_committee_id = ?2)
           AND (?3 = '' OR d.name LIKE ?4 OR d.school LIKE ?4 OR u.email LIKE ?4 OR d.phone LIKE ?4)
         ORDER BY {priority_prefix}{order_col} {dir}, d.reg_no ASC"
    );

    let search = q.unwrap_or("").trim().to_string();
    let pattern = format!("%{search}%");
    let mut stmt = conn.prepare(&sql)?;
    let mut out = Vec::new();
    let rows = stmt.query_map(
        params![if dropped { 1 } else { 0 }, committee_filter, search, pattern],
        |r| {
            let uid: i64 = r.get(1)?;
            let stored_id_card: String = r.get(9)?;
            let id_type: String = r.get(42)?;
            // Anti-leak defense-in-depth (Item 5): ALWAYS mask ID numbers in bulk lists & exports.
            // Authorized roles (delegate_control / super_team / admin) use audited reveal endpoint.
            let id_card = if stored_id_card.is_empty() || stored_id_card.starts_with("exempt:") {
                String::new()
            } else {
                let plain_id = cipher.decrypt(&stored_id_card).unwrap_or(stored_id_card);
                if expose_full_id {
                    plain_id
                } else {
                    mask_id_card(&plain_id)
                }
            };
            Ok((
                uid,
                json!({
                    "reg_no": r.get::<_, i64>(0)?,
                    "user_id": uid,
                    "email": r.get::<_, String>(2)?,
                    "email_verified": r.get::<_, i64>(3)? == 1,
                    "pending_email": r.get::<_, Option<String>>(4)?,
                    "name": r.get::<_, String>(5)?,
                    "gender": r.get::<_, String>(6)?,
                    "school": r.get::<_, String>(7)?,
                    "phone": r.get::<_, String>(8)?,
                    "id_type": id_type,
                    "id_card": id_card,
                    "can_reveal_id_card": can_reveal_id_card,
                    "hotel_nights": r.get::<_, i64>(43)?,
                    "delegate_type": r.get::<_, String>(10)?,
                    "participation_mode": r.get::<_, String>(11)?,
                    "team_id": r.get::<_, Option<i64>>(12)?,
                    "team_name": r.get::<_, Option<String>>(13)?,
                    "first_choice_committee_id": r.get::<_, Option<i64>>(14)?,
                    "first_choice_committee_name": r.get::<_, Option<String>>(15)?,
                    "second_choice_committee_id": r.get::<_, Option<i64>>(16)?,
                    "second_choice_committee_name": r.get::<_, Option<String>>(17)?,
                    "student_id_photo": r.get::<_, String>(18)?,
                    "student_no": r.get::<_, String>(19)?,
                    "college": r.get::<_, String>(20)?,
                    "enrollment_year": r.get::<_, String>(21)?,
                    "internal_status": r.get::<_, String>(22)?,
                    "work_card_photo": r.get::<_, String>(23)?,
                    "fa_college": r.get::<_, String>(24)?,
                    "employee_no": r.get::<_, String>(25)?,
                    "fa_status": r.get::<_, String>(26)?,
                    "round1_file_path": r.get::<_, String>(27)?,
                    "round1_submitted_at": r.get::<_, Option<String>>(28)?,
                    "round1_review": r.get::<_, String>(29)?,
                    "assigned_committee_id": r.get::<_, Option<i64>>(30)?,
                    "assigned_committee_name": r.get::<_, Option<String>>(31)?,
                    "assigned_committee_round2_type": r.get::<_, Option<String>>(32)?,
                    "round2_file_path": r.get::<_, String>(33)?,
                    "round2_submitted_at": r.get::<_, Option<String>>(34)?,
                    "round2_review": r.get::<_, String>(35)?,
                    "assigned_seat_id": r.get::<_, Option<i64>>(36)?,
                    "assigned_seat_label": r.get::<_, Option<String>>(37)?,
                    "is_dropped": r.get::<_, i64>(38)? == 1,
                    "drop_requested": r.get::<_, i64>(39)? == 1,
                    "paid_total": r.get::<_, f64>(40)?,
                    "pending_total": r.get::<_, f64>(41)?,
                }),
            ))
        },
    )?;

    for item in rows {
        let (uid, mut val) = item?;
        // Attach interview slots for academic/seat views
        let mut s_stmt = conn.prepare(
            "SELECT id, slot_index, start_time, end_time, status
             FROM interview_slots WHERE delegate_user_id = ?1 ORDER BY slot_index ASC",
        )?;
        let slots: Vec<Value> = s_stmt
            .query_map(params![uid], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "slot_index": r.get::<_, i64>(1)?,
                    "start_time": r.get::<_, String>(2)?,
                    "end_time": r.get::<_, String>(3)?,
                    "status": r.get::<_, String>(4)?,
                }))
            })?
            .collect::<Result<_, _>>()?;
        val["interview_slots"] = json!(slots);
        out.push(val);
    }

    Ok(out)
}

/// Management.DeleCtrl & Management.DropDeleCtrl (SRS 3.2)
pub async fn list_delegates(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<DelegateListQuery>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VIEW_DELEGATES)?;

    let effective_committee = if ctx.mgmt_role.as_deref() == Some("dais") && query.priority_round2.unwrap_or(false) {
        ctx.assigned_committee_id.or(query.committee_id)
    } else {
        query.committee_id
    };

    let list = query_delegates_list(
        &conn,
        &state.cipher,
        &ctx,
        query.dropped.unwrap_or(false),
        query.q.as_deref(),
        effective_committee,
        query.sort_by.as_deref(),
        query.sort_dir.as_deref(),
        query.priority_round2.unwrap_or(false),
        false,
    )?;
    Ok(Json(json!({ "delegates": list })))
}

/// Audited on-demand reveal of a single delegate's decrypted National ID / Passport (Item 5 & SRS 5.4.7 SE-1)
pub async fn reveal_delegate_id_card(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.can_view_id_card() {
        return Err(AppError::forbidden(
            "Only Delegate Control, Super Team, or Admin may view full ID numbers (仅代表控制、最高权限团队及管理员可查看完整证件号)",
        ));
    }

    let (name, id_type, stored): (String, String, String) = conn
        .query_row(
            "SELECT name, id_type, id_card FROM delegates WHERE user_id = ?1",
            params![user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| AppError::not_found("Delegate not found"))?;
    let plain = if stored.is_empty() || stored.starts_with("exempt:") {
        String::new()
    } else {
        state.cipher.decrypt(&stored)?
    };

    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Security.RevealIdCard",
        &format!("delegate:{user_id}"),
        &format!("Revealed {id_type} ID for {name}"),
    );

    Ok(Json(json!({
        "user_id": user_id,
        "id_type": id_type,
        "id_card": plain
    })))
}

#[derive(Deserialize)]
pub struct UpdateDelegateReq {
    pub name: String,
    pub gender: String,
    pub school: String,
    pub phone: String,
    pub id_type: Option<String>,
    pub id_card: Option<String>,
    pub delegate_type: String,
    pub approve_pending_email: Option<bool>,
    pub email: Option<String>,
    pub student_no: Option<String>,
    pub college: Option<String>,
    pub enrollment_year: Option<String>,
    pub fa_college: Option<String>,
    pub employee_no: Option<String>,
}

/// Management.DeleCtrl.Details (SRS 3.2 - edit every field, approve email change)
pub async fn update_delegate_details(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Json(req): Json<UpdateDelegateReq>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_EDIT_DELEGATES)?;

    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE delegates
         SET name = ?1, gender = ?2, school = ?3, phone = ?4, delegate_type = ?5,
             student_no = COALESCE(?6, student_no),
             college = COALESCE(?7, college),
             enrollment_year = COALESCE(?8, enrollment_year),
             fa_college = COALESCE(?9, fa_college),
             employee_no = COALESCE(?10, employee_no)
         WHERE user_id = ?11",
        params![
            req.name.trim(),
            req.gender.trim(),
            req.school.trim(),
            req.phone.trim(),
            req.delegate_type.trim(),
            req.student_no,
            req.college,
            req.enrollment_year,
            req.fa_college,
            req.employee_no,
            user_id,
        ],
    )?;

    if let Some(id_card) = req.id_card.as_deref().filter(|s| !s.trim().is_empty() && !s.contains('*')) {
        if !ctx.can_view_id_card() {
            return Err(AppError::forbidden(
                "Your role is not permitted to modify National ID / Passport numbers",
            ));
        }
        let itype = req
            .id_type
            .as_deref()
            .filter(|s| !s.trim().is_empty() && *s != "none")
            .unwrap_or("china_id");
        let normalized =
            validate_identity_document(itype, id_card).map_err(AppError::bad_request)?;
        let enc = state.cipher.encrypt(&normalized)?;
        let hash = state.cipher.blind_index(itype, &normalized);
        tx.execute(
            "UPDATE delegates SET id_type = ?1, id_card = ?2, id_card_hash = ?3 WHERE user_id = ?4",
            params![itype, enc, hash, user_id],
        )?;
    }

    if req.approve_pending_email.unwrap_or(false) {
        let pending: Option<String> = tx
            .query_row(
                "SELECT pending_email FROM delegates WHERE user_id = ?1",
                params![user_id],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        if let Some(new_email) = pending {
            tx.execute(
                "UPDATE users SET email = ?1 WHERE id = ?2",
                params![new_email, user_id],
            )?;
            tx.execute(
                "UPDATE delegates SET pending_email = NULL WHERE user_id = ?1",
                params![user_id],
            )?;
        }
    } else if let Some(email) = req.email.as_deref().filter(|e| e.contains('@')) {
        tx.execute(
            "UPDATE users SET email = ?1 WHERE id = ?2",
            params![email.trim().to_lowercase(), user_id],
        )?;
    }

    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.DeleCtrl.Details",
        &format!("delegate:{user_id}"),
        &format!("Updated details for {}", req.name.trim()),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true })))
}

/// Management.DeleCtrl.Drop (SRS 3.2 - releases assigned seat cleanly too)
pub async fn drop_delegate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_DROP_DELEGATE)?;

    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE seats SET assigned_delegate_id = NULL WHERE assigned_delegate_id = ?1",
        params![user_id],
    )?;
    tx.execute(
        "UPDATE delegates SET is_dropped = 1, drop_requested = 0, assigned_seat_id = NULL WHERE user_id = ?1",
        params![user_id],
    )?;
    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.DeleCtrl.Drop",
        &format!("delegate:{user_id}"),
        "Delegate marked as dropped",
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true })))
}

/// Management.DropDeleCtrl.Restore (SRS 3.2)
pub async fn restore_delegate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_DROP_DELEGATE)?;

    conn.execute(
        "UPDATE delegates SET is_dropped = 0, drop_requested = 0 WHERE user_id = ?1",
        params![user_id],
    )?;
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.DropDeleCtrl.Restore",
        &format!("delegate:{user_id}"),
        "Delegate restored from dropped list",
    );

    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct VerifyDecisionReq {
    pub approved: bool,
}

/// Management.IntDeleCtrl.Approve / Decline (SRS 3.2)
pub async fn review_internal_delegate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Json(req): Json<VerifyDecisionReq>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VERIFY_INTERNAL)?;

    let (status, dtype, action) = if req.approved {
        ("approved", "internal", "Management.IntDeleCtrl.Approve")
    } else {
        ("declined", "normal", "Management.IntDeleCtrl.Decline")
    };

    conn.execute(
        "UPDATE delegates SET internal_status = ?1, delegate_type = ?2 WHERE user_id = ?3",
        params![status, dtype, user_id],
    )?;
    if let Ok(email) = conn.query_row("SELECT email FROM users WHERE id = ?1", params![user_id], |r| r.get::<_, String>(0)) {
        record_email(
            &conn,
            &email,
            "校内代表资格审核结果 / Internal Delegate Review",
            if req.approved {
                "您的校内代表身份审核已通过。"
            } else {
                "您的校内代表身份审核未通过，已转为普通代表类型。"
            },
            &ctx.email,
        );
    }
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        action,
        &format!("delegate:{user_id}"),
        &format!("status={status}"),
    );

    Ok(Json(json!({ "ok": true, "status": status })))
}

/// Management.FACtrl.Approve / Decline (SRS 3.2)
pub async fn review_faculty_advisor(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Json(req): Json<VerifyDecisionReq>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VERIFY_FA)?;

    let (status, dtype, action) = if req.approved {
        ("approved", "faculty_advisor", "Management.FACtrl.Approve")
    } else {
        ("declined", "normal", "Management.FACtrl.Decline")
    };

    conn.execute(
        "UPDATE delegates SET fa_status = ?1, delegate_type = ?2 WHERE user_id = ?3",
        params![status, dtype, user_id],
    )?;
    if let Ok(email) = conn.query_row("SELECT email FROM users WHERE id = ?1", params![user_id], |r| r.get::<_, String>(0)) {
        record_email(
            &conn,
            &email,
            "指导教师资格审核结果 / Faculty Advisor Review",
            if req.approved {
                "您的指导教师身份审核已通过。"
            } else {
                "您的指导教师身份审核未通过，已转为普通代表类型。"
            },
            &ctx.email,
        );
    }
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        action,
        &format!("delegate:{user_id}"),
        &format!("status={status}"),
    );

    Ok(Json(json!({ "ok": true, "status": status })))
}

/// Management.PayCtrl (SRS 3.2)
pub async fn list_payments_and_refunds(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VIEW_PAYMENTS)?;

    let mut ord_stmt = conn.prepare(
        "SELECT o.id, o.serial_no, o.payer_user_id, d.reg_no, d.name, d.school, d.phone, d.delegate_type,
                o.team_id, t.name, o.total_amount, o.status, o.verified_at, o.created_at
         FROM orders o
         LEFT JOIN delegates d ON d.user_id = o.payer_user_id
         LEFT JOIN teams t ON t.id = COALESCE(o.team_id, d.team_id)
         ORDER BY o.id DESC",
    )?;
    let raw_orders: Vec<Value> = ord_stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "serial_no": r.get::<_, String>(1)?,
                "payer_user_id": r.get::<_, Option<i64>>(2)?,
                "reg_no": r.get::<_, Option<i64>>(3)?,
                "delegate_name": r.get::<_, Option<String>>(4)?,
                "school": r.get::<_, Option<String>>(5)?,
                "phone": r.get::<_, Option<String>>(6)?,
                "delegate_type": r.get::<_, Option<String>>(7)?,
                "team_id": r.get::<_, Option<i64>>(8)?,
                "team_name": r.get::<_, Option<String>>(9)?,
                "total_amount": r.get::<_, f64>(10)?,
                "status": r.get::<_, String>(11)?,
                "verified_at": r.get::<_, Option<String>>(12)?,
                "created_at": r.get::<_, String>(13)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    let mut orders = Vec::new();
    for mut ord in raw_orders {
        let oid = ord["id"].as_i64().unwrap();
        let mut i_stmt = conn.prepare(
            "SELECT oi.id, oi.delegate_user_id, d.name, oi.item_type, ss.title_zh, oi.nights, oi.amount, oi.status
             FROM order_items oi
             JOIN delegates d ON d.user_id = oi.delegate_user_id
             LEFT JOIN special_services ss ON ss.id = oi.service_id
             WHERE oi.order_id = ?1",
        )?;
        let items: Vec<Value> = i_stmt
            .query_map(params![oid], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "delegate_user_id": r.get::<_, i64>(1)?,
                    "delegate_name": r.get::<_, String>(2)?,
                    "item_type": r.get::<_, String>(3)?,
                    "service_title": r.get::<_, Option<String>>(4)?,
                    "nights": r.get::<_, i64>(5)?,
                    "amount": r.get::<_, f64>(6)?,
                    "status": r.get::<_, String>(7)?,
                }))
            })?
            .collect::<Result<_, _>>()?;
        ord["items"] = json!(items);
        orders.push(ord);
    }

    let mut ref_stmt = conn.prepare(
        "SELECT rr.id, rr.refund_no, rr.order_id, o.serial_no, rr.delegate_user_id, d.name, d.school,
                rr.team_id, t.name, rr.original_amount, rr.refund_ratio, rr.refund_amount,
                rr.method, rr.alipay_account, rr.bank_name, rr.bank_account, rr.status, rr.created_at
         FROM refund_requests rr
         JOIN orders o ON o.id = rr.order_id
         LEFT JOIN delegates d ON d.user_id = rr.delegate_user_id
         LEFT JOIN teams t ON t.id = rr.team_id
         ORDER BY rr.id DESC",
    )?;
    let refunds: Vec<Value> = ref_stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "refund_no": r.get::<_, String>(1)?,
                "order_id": r.get::<_, i64>(2)?,
                "order_serial_no": r.get::<_, String>(3)?,
                "delegate_user_id": r.get::<_, Option<i64>>(4)?,
                "delegate_name": r.get::<_, Option<String>>(5)?,
                "school": r.get::<_, Option<String>>(6)?,
                "team_id": r.get::<_, Option<i64>>(7)?,
                "team_name": r.get::<_, Option<String>>(8)?,
                "original_amount": r.get::<_, f64>(9)?,
                "refund_ratio": r.get::<_, f64>(10)?,
                "refund_amount": r.get::<_, f64>(11)?,
                "method": r.get::<_, String>(12)?,
                "alipay_account": r.get::<_, String>(13)?,
                "bank_name": r.get::<_, String>(14)?,
                "bank_account": r.get::<_, String>(15)?,
                "status": r.get::<_, String>(16)?,
                "created_at": r.get::<_, String>(17)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({ "orders": orders, "refunds": refunds })))
}

/// Management.PayCtrl.Verify (SRS 3.2 & 3.4 - confirms order & activates special service enrollments)
pub async fn verify_payment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(order_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VERIFY_PAYMENT)?;

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    let serial: String = tx
        .query_row(
            "SELECT serial_no FROM orders WHERE id = ?1",
            params![order_id],
            |r| r.get(0),
        )
        .map_err(|_| AppError::not_found("Order not found"))?;

    tx.execute(
        "UPDATE orders SET status = 'paid', verified_by = ?1, verified_at = ?2 WHERE id = ?3",
        params![ctx.principal_id, now, order_id],
    )?;
    tx.execute(
        "UPDATE order_items SET status = 'paid' WHERE order_id = ?1",
        params![order_id],
    )?;
    tx.execute(
        "UPDATE special_service_enrollments SET status = 'enrolled' WHERE order_id = ?1",
        params![order_id],
    )?;

    // Notify involved delegates
    let mut emails = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT DISTINCT u.email FROM order_items oi JOIN users u ON u.id = oi.delegate_user_id WHERE oi.order_id = ?1",
        )?;
        let rows = stmt.query_map(params![order_id], |r| r.get::<_, String>(0))?;
        for e in rows.flatten() {
            emails.push(e);
        }
    }
    for email in emails {
        record_email(
            &tx,
            &email,
            "缴费确认通知 / Payment Confirmed",
            &format!("您的订单 {} 已由会务财务组确认收款。", serial),
            &ctx.email,
        );
    }
    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.PayCtrl.Verify",
        &format!("order:{order_id}"),
        &format!("serial={serial}"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true })))
}

/// Management.PayCtrl.VerifyRefund (SRS 3.2 & 3.4)
pub async fn verify_refund(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(refund_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_PROCESS_REFUND)?;

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    let (refund_no, order_id, items_json): (String, i64, String) = tx
        .query_row(
            "SELECT refund_no, order_id, order_item_ids_json FROM refund_requests WHERE id = ?1",
            params![refund_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| AppError::not_found("Refund request not found"))?;

    tx.execute(
        "UPDATE refund_requests SET status = 'completed', processed_by = ?1, processed_at = ?2 WHERE id = ?3",
        params![ctx.principal_id, now, refund_id],
    )?;

    let item_ids: Vec<i64> = serde_json::from_str(&items_json).unwrap_or_default();
    for iid in &item_ids {
        tx.execute(
            "UPDATE order_items SET status = 'refunded' WHERE id = ?1",
            params![iid],
        )?;
        if let Ok((uid, Some(sid))) = tx.query_row(
            "SELECT delegate_user_id, service_id FROM order_items WHERE id = ?1",
            params![iid],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
        ) {
            let _ = tx.execute(
                "UPDATE special_service_enrollments SET status = 'dropped' WHERE delegate_user_id = ?1 AND service_id = ?2",
                params![uid, sid],
            );
        }
    }

    // If all items of the order are refunded, mark order refunded
    let unpaid_or_paid_left: i64 = tx.query_row(
        "SELECT COUNT(*) FROM order_items WHERE order_id = ?1 AND status != 'refunded'",
        params![order_id],
        |r| r.get(0),
    )?;
    if unpaid_or_paid_left == 0 {
        tx.execute(
            "UPDATE orders SET status = 'refunded' WHERE id = ?1",
            params![order_id],
        )?;
    }

    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.PayCtrl.VerifyRefund",
        &refund_no,
        &format!("refund_id={refund_id}"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true })))
}

/// Management.SpecialCtrl (SRS 3.2)
pub async fn list_special_enrollments(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_SPECIAL)?;

    let mut stmt = conn.prepare(
        "SELECT e.id, e.delegate_user_id, d.reg_no, d.name, d.school, t.name, d.phone, d.delegate_type,
                e.service_id, s.title_zh, s.title_en, s.fee, e.status, e.order_id, e.created_at
         FROM special_service_enrollments e
         JOIN delegates d ON d.user_id = e.delegate_user_id
         JOIN special_services s ON s.id = e.service_id
         LEFT JOIN teams t ON t.id = d.team_id
         ORDER BY d.reg_no ASC, e.id ASC",
    )?;
    let list: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "delegate_user_id": r.get::<_, i64>(1)?,
                "reg_no": r.get::<_, i64>(2)?,
                "delegate_name": r.get::<_, String>(3)?,
                "school": r.get::<_, String>(4)?,
                "team_name": r.get::<_, Option<String>>(5)?,
                "phone": r.get::<_, String>(6)?,
                "delegate_type": r.get::<_, String>(7)?,
                "service_id": r.get::<_, i64>(8)?,
                "service_title_zh": r.get::<_, String>(9)?,
                "service_title_en": r.get::<_, String>(10)?,
                "fee": r.get::<_, f64>(11)?,
                "status": r.get::<_, String>(12)?,
                "order_id": r.get::<_, Option<i64>>(13)?,
                "created_at": r.get::<_, String>(14)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({ "enrollments": list })))
}

/// Management.SpecialCtrl.Drop (SRS 3.2 & 3.4 - removes from service and initiates refund if paid)
pub async fn drop_special_enrollment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(enrollment_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_SPECIAL)?;

    let tx = conn.transaction()?;
    let (uid, sid, oid): (i64, i64, Option<i64>) = tx
        .query_row(
            "SELECT delegate_user_id, service_id, order_id FROM special_service_enrollments WHERE id = ?1",
            params![enrollment_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| AppError::not_found("Enrollment not found"))?;

    tx.execute(
        "UPDATE special_service_enrollments SET status = 'dropped' WHERE id = ?1",
        params![enrollment_id],
    )?;

    let mut refund_initiated = false;
    if let Some(order_id) = oid {
        if let Ok((item_id, amount, status)) = tx.query_row(
            "SELECT id, amount, status FROM order_items
             WHERE order_id = ?1 AND delegate_user_id = ?2 AND service_id = ?3",
            params![order_id, uid, sid],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, String>(2)?)),
        ) {
            if status == "paid" {
                let refund_no = format!(
                    "SRF-{}-{}",
                    Utc::now().format("%Y%m%d%H%M%S"),
                    rand::thread_rng().gen_range(1000..9999)
                );
                let now = Utc::now().to_rfc3339();
                tx.execute(
                    "UPDATE order_items SET status = 'refund_requested' WHERE id = ?1",
                    params![item_id],
                )?;
                tx.execute(
                    "INSERT INTO refund_requests (
                        refund_no, order_id, delegate_user_id, order_item_ids_json,
                        original_amount, refund_ratio, refund_amount,
                        method, status, created_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, 1.0, ?5, 'cash_onsite', 'pending', ?6)",
                    params![
                        refund_no,
                        order_id,
                        uid,
                        serde_json::to_string(&vec![item_id]).unwrap(),
                        amount,
                        now
                    ],
                )?;
                refund_initiated = true;
            }
        }
    }

    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.SpecialCtrl.Drop",
        &format!("enrollment:{enrollment_id}"),
        &format!("refund_initiated={refund_initiated}"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "refund_initiated": refund_initiated })))
}

#[derive(Deserialize)]
pub struct AllocateCommitteeReq {
    pub committee_id: i64,
    pub review: String,
}

/// Management.FirstTest.Allocate (SRS 3.3)
pub async fn allocate_committee(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Json(req): Json<AllocateCommitteeReq>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_ASSIGN_COMMITTEE)?;

    let cname: String = conn
        .query_row(
            "SELECT name FROM committees WHERE id = ?1",
            params![req.committee_id],
            |r| r.get(0),
        )
        .map_err(|_| AppError::not_found("Committee not found"))?;

    let (email, phone, name): (String, String, String) = conn.query_row(
        "SELECT u.email, d.phone, d.name FROM delegates d JOIN users u ON u.id = d.user_id WHERE d.user_id = ?1",
        params![user_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE delegates
         SET assigned_committee_id = ?1, round1_review = ?2, committee_assigned_at = ?3
         WHERE user_id = ?4",
        params![req.committee_id, req.review.trim(), now, user_id],
    )?;

    let msg = format!(
        "您好 {}，您已被分配至委员会「{}」。学术评价：{}",
        name,
        cname,
        req.review.trim()
    );
    record_email(&conn, &email, "委员会分配通知 / Committee Allocation", &msg, &ctx.email);
    record_sms(&conn, &phone, &msg, None, &ctx.email, "simulated");
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.FirstTest.Allocate",
        &format!("delegate:{user_id}"),
        &format!("committee={} ({cname})", req.committee_id),
    );

    Ok(Json(json!({ "ok": true, "committee_name": cname })))
}

/// List seats for a committee (for Dais / Academic seat assignment)
pub async fn list_committee_seats(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(committee_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VIEW_DELEGATES)?;

    let mut stmt = conn.prepare(
        "SELECT s.id, s.delegation_name, s.seat_label, s.role_type, s.assigned_delegate_id, d.name
         FROM seats s
         LEFT JOIN delegates d ON d.user_id = s.assigned_delegate_id
         WHERE s.committee_id = ?1
         ORDER BY CASE WHEN s.role_type = 'observer' THEN 1 ELSE 0 END, s.id ASC",
    )?;
    let seats: Vec<Value> = stmt
        .query_map(params![committee_id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "delegation_name": r.get::<_, String>(1)?,
                "seat_label": r.get::<_, String>(2)?,
                "role_type": r.get::<_, String>(3)?,
                "assigned_delegate_id": r.get::<_, Option<i64>>(4)?,
                "assigned_delegate_name": r.get::<_, Option<String>>(5)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({ "seats": seats })))
}

/// Confirm one interview slot (SRS 3.3)
pub async fn confirm_interview_slot(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(slot_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_ASSIGN_SEAT)?;

    let (uid, cid, start_time, end_time): (i64, i64, String, String) = conn
        .query_row(
            "SELECT delegate_user_id, committee_id, start_time, end_time FROM interview_slots WHERE id = ?1",
            params![slot_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|_| AppError::not_found("Interview slot not found"))?;

    if ctx.mgmt_role.as_deref() == Some("dais") && ctx.assigned_committee_id != Some(cid) {
        return Err(AppError::forbidden(
            "Committee Dais can only confirm interviews for their assigned committee",
        ));
    }

    let (email, name): (String, String) = conn.query_row(
        "SELECT u.email, d.name FROM delegates d JOIN users u ON u.id = d.user_id WHERE d.user_id = ?1",
        params![uid],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE interview_slots SET status = 'rejected' WHERE delegate_user_id = ?1 AND committee_id = ?2",
        params![uid, cid],
    )?;
    tx.execute(
        "UPDATE interview_slots SET status = 'confirmed' WHERE id = ?1",
        params![slot_id],
    )?;
    record_email(
        &tx,
        &email,
        "面试时间确认通知 / Interview Time Confirmed",
        &format!("您好 {}，您的第二轮面试时间已确认为：{} 至 {}。", name, start_time, end_time),
        &ctx.email,
    );
    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.SecondTest.ConfirmInterview",
        &format!("slot:{slot_id}"),
        &format!("delegate={uid}, {start_time}..{end_time}"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct AllocateSeatReq {
    pub seat_id: Option<i64>,
    pub assign_as_observer: Option<bool>,
    pub review: Option<String>,
}

/// Management.SecondTest.Allocate (SRS 3.3, 5.4.4 IN-1 no duplicate seats, 5.4.5 RO-1 atomic tx)
pub async fn allocate_seat(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Json(req): Json<AllocateSeatReq>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_ASSIGN_SEAT)?;

    let (reg_no, assigned_cid, email, phone, name): (i64, Option<i64>, String, String, String) = conn
        .query_row(
            "SELECT d.reg_no, d.assigned_committee_id, u.email, d.phone, d.name
             FROM delegates d JOIN users u ON u.id = d.user_id WHERE d.user_id = ?1",
            params![user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;

    let cid = assigned_cid
        .ok_or_else(|| AppError::bad_request("Delegate must be assigned a committee first"))?;
    if ctx.mgmt_role.as_deref() == Some("dais") && ctx.assigned_committee_id != Some(cid) {
        return Err(AppError::forbidden(
            "Committee Dais can only allocate seats within their own committee",
        ));
    }

    let cname: String = conn.query_row(
        "SELECT name FROM committees WHERE id = ?1",
        params![cid],
        |r| r.get(0),
    )?;

    let now = Utc::now().to_rfc3339();
    let review_text = req.review.unwrap_or_default();

    let tx = conn.transaction()?;

    // Release delegate's previously assigned seat if re-allocating
    tx.execute(
        "UPDATE seats SET assigned_delegate_id = NULL WHERE assigned_delegate_id = ?1",
        params![user_id],
    )?;

    let is_observer_target = if req.assign_as_observer.unwrap_or(false) {
        true
    } else if let Some(sid) = req.seat_id {
        let rtype: String = tx
            .query_row(
                "SELECT role_type FROM seats WHERE id = ?1 AND committee_id = ?2",
                params![sid, cid],
                |r| r.get(0),
            )
            .map_err(|_| AppError::not_found("Seat not found in this committee"))?;
        rtype == "observer"
    } else {
        return Err(AppError::bad_request("Either seat_id or assign_as_observer is required"));
    };

    let (final_seat_id, seat_label) = if is_observer_target {
        // SRS 3.3: Choosing observer seat automatically converts delegate role to observer
        let obs_label = format!("观察员 / Observer #{reg_no}");
        tx.execute(
            "INSERT INTO seats (committee_id, delegation_name, seat_label, role_type, assigned_delegate_id)
             VALUES (?1, 'Observer', ?2, 'observer', ?3)",
            params![cid, obs_label, user_id],
        )?;
        let sid = tx.last_insert_rowid();
        tx.execute(
            "UPDATE delegates SET delegate_type = 'observer' WHERE user_id = ?1",
            params![user_id],
        )?;
        (sid, obs_label)
    } else {
        let sid = req.seat_id.unwrap();
        let (label, existing_holder): (String, Option<i64>) = tx.query_row(
            "SELECT seat_label, assigned_delegate_id FROM seats WHERE id = ?1 AND committee_id = ?2",
            params![sid, cid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if existing_holder.is_some() && existing_holder != Some(user_id) {
            return Err(AppError::conflict(
                "Seat is already assigned to another delegate (不可重复分配席位)",
            ));
        }
        tx.execute(
            "UPDATE seats SET assigned_delegate_id = ?1 WHERE id = ?2",
            params![user_id, sid],
        )?;
        (sid, label)
    };

    tx.execute(
        "UPDATE delegates
         SET assigned_seat_id = ?1, round2_review = ?2, seat_assigned_at = ?3
         WHERE user_id = ?4",
        params![final_seat_id, review_text.trim(), now, user_id],
    )?;

    let msg = format!(
        "您好 {}，您在「{}」的席位已分配为：{}。{}",
        name,
        cname,
        seat_label,
        if is_observer_target {
            "（您的身份已自动转为观察员）"
        } else {
            ""
        }
    );
    record_email(&tx, &email, "席位分配通知 / Seat Allocation", &msg, &ctx.email);
    record_sms(&tx, &phone, &msg, None, &ctx.email, "simulated");
    log_audit(
        &tx,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.SecondTest.Allocate",
        &format!("delegate:{user_id}"),
        &format!("committee={cid}, seat={seat_label}, observer={is_observer_target}"),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "seat_id": final_seat_id,
        "seat_label": seat_label,
        "converted_to_observer": is_observer_target,
    })))
}

#[derive(Deserialize)]
pub struct SmsPushReq {
    pub template_type: Option<String>, // custom | payment_reminder | travel | nearby_services | feedback
    pub message: String,
    pub scheduled_for: Option<String>,
    pub committee_id: Option<i64>,
}

/// Management.SMSPush (SRS 3.2 - 253 SMS gateway broadcast + scheduled reminder logging)
pub async fn push_sms_broadcast(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SmsPushReq>,
) -> AppResult<Json<Value>> {
    if req.message.trim().is_empty() {
        return Err(AppError::bad_request("SMS message cannot be empty"));
    }

    let (actor_id, actor_email, phones) = {
        let conn = state.db.lock().unwrap();
        let ctx = authenticate(&conn, &headers)?;
        if !ctx.is_management() {
            return Err(AppError::forbidden("Management account required"));
        }
        let mut stmt = conn.prepare(
            "SELECT phone FROM delegates
             WHERE is_dropped = 0 AND TRIM(phone) != ''
               AND (?1 IS NULL OR assigned_committee_id = ?1)",
        )?;
        let list: Vec<String> = stmt
            .query_map(params![req.committee_id], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        (ctx.principal_id, ctx.email, list)
    };

    let status = if req.scheduled_for.as_deref().unwrap_or("").trim().is_empty() {
        send_253_sms_if_configured(&state.config, &phones, req.message.trim()).await
    } else {
        "scheduled".to_string()
    };

    {
        let conn = state.db.lock().unwrap();
        let sched = req
            .scheduled_for
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        for phone in &phones {
            record_sms(&conn, phone, req.message.trim(), sched, &actor_email, &status);
        }
        log_audit(
            &conn,
            "management",
            Some(actor_id),
            &actor_email,
            "Management.SMSPush",
            &format!("recipients:{}", phones.len()),
            &format!(
                "template={}, status={}, scheduled={:?}",
                req.template_type.as_deref().unwrap_or("custom"),
                status,
                sched
            ),
        );
    }

    Ok(Json(json!({
        "ok": true,
        "recipient_count": phones.len(),
        "provider_status": status,
    })))
}

/// View recent SMS/Email notification log
pub async fn list_notifications(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_management() {
        return Err(AppError::forbidden("Management account required"));
    }

    let mut stmt = conn.prepare(
        "SELECT id, channel, recipient, subject, content, provider_status, scheduled_for, created_by, created_at
         FROM notifications ORDER BY id DESC LIMIT 100",
    )?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "channel": r.get::<_, String>(1)?,
                "recipient": r.get::<_, String>(2)?,
                "subject": r.get::<_, String>(3)?,
                "content": r.get::<_, String>(4)?,
                "provider_status": r.get::<_, String>(5)?,
                "scheduled_for": r.get::<_, Option<String>>(6)?,
                "created_by": r.get::<_, String>(7)?,
                "created_at": r.get::<_, String>(8)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({ "notifications": rows })))
}

/// Management.DeleCtrl.Output / Academic exports (Excel .xlsx)
/// Pass `?include_full_id=true` (strictly for Delegate Control / Super Team / Admin, audited)
/// when generating Excel rosters for hotel management batch check-in.
pub async fn export_delegates_xlsx(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<DelegateListQuery>,
) -> AppResult<Response> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VIEW_DELEGATES)?;

    let want_full_id = query.include_full_id.unwrap_or(false);
    if want_full_id && !ctx.can_view_id_card() {
        return Err(AppError::forbidden(
            "Only Delegate Control, Super Team, or Admin may export unmasked ID / Passport numbers (仅代表控制、最高权限团队及管理员可导出完整证件号)",
        ));
    }

    let effective_committee = if ctx.mgmt_role.as_deref() == Some("dais") {
        ctx.assigned_committee_id.or(query.committee_id)
    } else {
        query.committee_id
    };

    let list = query_delegates_list(
        &conn,
        &state.cipher,
        &ctx,
        query.dropped.unwrap_or(false),
        query.q.as_deref(),
        effective_committee,
        query.sort_by.as_deref(),
        query.sort_dir.as_deref(),
        query.priority_round2.unwrap_or(false),
        want_full_id,
    )?;

    let cols = [
        "RegNo",
        "Name",
        "Gender",
        "School",
        "Email",
        "Phone",
        "ID Type",
        if want_full_id {
            "ID / Passport Number"
        } else {
            "ID Card (Masked)"
        },
        "Type",
        "Team",
        "1st Choice",
        "2nd Choice",
        "Assigned Committee",
        "Assigned Seat",
        "Hotel Nights",
        "R1 Review",
        "R2 Review",
        "Paid (CNY)",
        "Pending (CNY)",
    ];
    let rows: Vec<Vec<String>> = list
        .iter()
        .map(|d| {
            vec![
                d["reg_no"].to_string(),
                d["name"].as_str().unwrap_or("").to_string(),
                d["gender"].as_str().unwrap_or("").to_string(),
                d["school"].as_str().unwrap_or("").to_string(),
                d["email"].as_str().unwrap_or("").to_string(),
                d["phone"].as_str().unwrap_or("").to_string(),
                d["id_type"].as_str().unwrap_or("").to_string(),
                d["id_card"].as_str().unwrap_or("").to_string(),
                d["delegate_type"].as_str().unwrap_or("").to_string(),
                d["team_name"].as_str().unwrap_or("").to_string(),
                d["first_choice_committee_name"].as_str().unwrap_or("").to_string(),
                d["second_choice_committee_name"].as_str().unwrap_or("").to_string(),
                d["assigned_committee_name"].as_str().unwrap_or("").to_string(),
                d["assigned_seat_label"].as_str().unwrap_or("").to_string(),
                d["hotel_nights"].to_string(),
                d["round1_review"].as_str().unwrap_or("").to_string(),
                d["round2_review"].as_str().unwrap_or("").to_string(),
                format!("{:.2}", d["paid_total"].as_f64().unwrap_or(0.0)),
                format!("{:.2}", d["pending_total"].as_f64().unwrap_or(0.0)),
            ]
        })
        .collect();

    let bytes = build_xlsx("Delegates", &cols, &rows)?;
    let (action, filename) = if want_full_id {
        (
            "Security.ExportDelegatesWithFullId",
            "delegates-hotel-full-id.xlsx",
        )
    } else {
        ("Management.DeleCtrl.Output", "delegates.xlsx")
    };
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        action,
        filename,
        &format!("rows={}, full_id={want_full_id}", rows.len()),
    );
    xlsx_response(filename, bytes)
}

/// Management.SpecialCtrl.Download (Excel .xlsx)
pub async fn export_special_xlsx(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_MANAGE_SPECIAL)?;

    let mut stmt = conn.prepare(
        "SELECT d.reg_no, d.name, d.school, COALESCE(t.name, ''), d.phone, d.delegate_type,
                s.title_zh, s.fee, e.status
         FROM special_service_enrollments e
         JOIN delegates d ON d.user_id = e.delegate_user_id
         JOIN special_services s ON s.id = e.service_id
         LEFT JOIN teams t ON t.id = d.team_id
         ORDER BY s.id ASC, d.reg_no ASC",
    )?;
    let rows: Vec<Vec<String>> = stmt
        .query_map([], |r| {
            Ok(vec![
                r.get::<_, i64>(0)?.to_string(),
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                format!("{:.2}", r.get::<_, f64>(7)?),
                r.get::<_, String>(8)?,
            ])
        })?
        .collect::<Result<_, _>>()?;

    let cols = [
        "RegNo",
        "Name",
        "School",
        "Team",
        "Phone",
        "Type",
        "Special Service",
        "Fee (CNY)",
        "Status",
    ];
    let bytes = build_xlsx("SpecialServices", &cols, &rows)?;
    log_audit(
        &conn,
        "management",
        Some(ctx.principal_id),
        &ctx.email,
        "Management.SpecialCtrl.Download",
        "special_services.xlsx",
        &format!("rows={}", rows.len()),
    );
    xlsx_response("special_services.xlsx", bytes)
}

fn csv_response(filename: &str, csv_body: String) -> AppResult<Response> {
    // Prefix UTF-8 BOM so Microsoft Excel renders Chinese characters properly
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(csv_body.as_bytes());
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from(bytes))
        .map_err(|e| AppError::internal(format!("CSV response build error: {e}")))
}

#[derive(Deserialize)]
pub struct CsvExportQuery {
    pub committee_id: Option<i64>,
    pub include_full_id: Option<bool>,
}

/// Export Delegate List as CSV (Item 7).
/// - Default (and always for Dais): omits ID columns completely so committee CSVs never leak IDs.
/// - Optional `?include_full_id=true` (strictly for Delegate Control / Super Team / Admin, audited):
///   includes decrypted ID Type, ID Number, and Hotel Nights for hotel check-in batch import.
pub async fn export_delegates_csv(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<CsvExportQuery>,
) -> AppResult<Response> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VIEW_DELEGATES)?;

    let want_full_id = query.include_full_id.unwrap_or(false);
    if want_full_id && !ctx.can_view_id_card() {
        return Err(AppError::forbidden(
            "Only Delegate Control, Super Team, or Admin may export unmasked ID / Passport numbers (仅代表控制、最高权限团队及管理员可导出完整证件号)",
        ));
    }

    let cid = if ctx.mgmt_role.as_deref() == Some("dais") {
        ctx.assigned_committee_id.or(query.committee_id)
    } else {
        query.committee_id
    };

    let mut stmt = conn.prepare(
        "SELECT d.reg_no, d.name, d.gender, d.school, d.delegate_type,
                COALESCE(c.name, ''), COALESCE(s.delegation_name, ''), COALESCE(s.seat_label, ''),
                COALESCE(s.role_type, ''), u.email, d.phone, COALESCE(t.name, ''),
                d.id_type, d.id_card,
                COALESCE((SELECT SUM(oi.nights) FROM order_items oi WHERE oi.delegate_user_id = d.user_id AND oi.item_type = 'hotel' AND oi.status != 'refunded'), 0) AS hotel_nights
         FROM delegates d
         JOIN users u ON u.id = d.user_id
         LEFT JOIN committees c ON c.id = d.assigned_committee_id
         LEFT JOIN seats s ON s.id = d.assigned_seat_id
         LEFT JOIN teams t ON t.id = d.team_id
         WHERE d.is_dropped = 0 AND (?1 IS NULL OR d.assigned_committee_id = ?1)
         ORDER BY COALESCE(c.id, 999999), d.reg_no ASC",
    )?;

    let mut wtr = csv::Writer::from_writer(Vec::new());
    if want_full_id {
        wtr.write_record([
            "reg_no",
            "name",
            "gender",
            "school",
            "delegate_type",
            "committee",
            "delegation",
            "seat_label",
            "role_type",
            "email",
            "phone",
            "team",
            "id_type",
            "id_number",
            "hotel_nights",
        ])
        .map_err(|e| AppError::internal(format!("CSV write error: {e}")))?;
    } else {
        wtr.write_record([
            "reg_no",
            "name",
            "gender",
            "school",
            "delegate_type",
            "committee",
            "delegation",
            "seat_label",
            "role_type",
            "email",
            "phone",
            "team",
        ])
        .map_err(|e| AppError::internal(format!("CSV write error: {e}")))?;
    }

    let mut row_count = 0usize;
    let rows = stmt.query_map(params![cid], |r| {
        let mut rec = vec![
            r.get::<_, i64>(0)?.to_string(),
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, String>(10)?,
            r.get::<_, String>(11)?,
        ];
        if want_full_id {
            let id_type: String = r.get(12)?;
            let stored_id: String = r.get(13)?;
            let plain_id = if stored_id.is_empty() || stored_id.starts_with("exempt:") {
                String::new()
            } else {
                state.cipher.decrypt(&stored_id).unwrap_or(stored_id)
            };
            let hotel_nights: i64 = r.get(14)?;
            rec.push(id_type);
            rec.push(plain_id);
            rec.push(hotel_nights.to_string());
        }
        Ok(rec)
    })?;
    for row in rows {
        let rec = row?;
        row_count += 1;
        wtr.write_record(&rec)
            .map_err(|e| AppError::internal(format!("CSV write error: {e}")))?;
    }
    let csv_bytes = wtr
        .into_inner()
        .map_err(|e| AppError::internal(format!("CSV finalize error: {e}")))?;
    let csv_str = String::from_utf8_lossy(&csv_bytes).to_string();

    let filename = if want_full_id {
        log_audit(
            &conn,
            "management",
            Some(ctx.principal_id),
            &ctx.email,
            "Security.ExportDelegatesCsvWithFullId",
            "delegates-hotel-full-id.csv",
            &format!("rows={row_count}"),
        );
        "delegates-hotel-full-id.csv"
    } else {
        "delegates.csv"
    };
    csv_response(filename, csv_str)
}

/// Export Country / Delegation List CSV for external conference speaking-order & voting systems (Item 7)
pub async fn export_countries_csv(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<CsvExportQuery>,
) -> AppResult<Response> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    ctx.require_perm(PERM_VIEW_DELEGATES)?;

    let cid = if ctx.mgmt_role.as_deref() == Some("dais") {
        ctx.assigned_committee_id.or(query.committee_id)
    } else {
        query.committee_id
    };

    let mut stmt = conn.prepare(
        "SELECT c.name, s.delegation_name, s.seat_label, s.role_type,
                COALESCE(d.name, ''), COALESCE(d.school, ''),
                CASE WHEN s.role_type = 'observer' THEN 'no' ELSE 'yes' END AS voting_rights
         FROM seats s
         JOIN committees c ON c.id = s.committee_id
         LEFT JOIN delegates d ON d.user_id = s.assigned_delegate_id
         WHERE (?1 IS NULL OR s.committee_id = ?1)
           AND NOT (s.role_type = 'observer' AND s.assigned_delegate_id IS NULL)
         ORDER BY c.id ASC, s.delegation_name ASC, s.id ASC",
    )?;

    let mut wtr = csv::Writer::from_writer(Vec::new());
    wtr.write_record([
        "committee",
        "country_delegation",
        "seat_label",
        "role_type",
        "delegate_name",
        "school",
        "voting_rights",
    ])
    .map_err(|e| AppError::internal(format!("CSV write error: {e}")))?;

    let rows = stmt.query_map(params![cid], |r| {
        Ok(vec![
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ])
    })?;
    for row in rows {
        let rec = row?;
        wtr.write_record(&rec)
            .map_err(|e| AppError::internal(format!("CSV write error: {e}")))?;
    }
    let csv_bytes = wtr
        .into_inner()
        .map_err(|e| AppError::internal(format!("CSV finalize error: {e}")))?;
    let csv_str = String::from_utf8_lossy(&csv_bytes).to_string();
    csv_response("countries.csv", csv_str)
}
