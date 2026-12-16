use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use chrono::{NaiveDateTime, Timelike, Utc};
use rand::Rng;
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::auth::{authenticate, log_audit, mask_id_card};
use crate::error::{AppError, AppResult};
use crate::notifications::{record_email, record_sms};
use crate::AppState;

pub fn fee_for_delegate(conn: &Connection, user_id: i64) -> AppResult<(f64, f64, String)> {
    let (dtype, is_leader): (String, i64) = conn.query_row(
        "SELECT d.delegate_type,
                CASE WHEN EXISTS(SELECT 1 FROM teams t WHERE t.leader_user_id = d.user_id) THEN 1 ELSE 0 END
         FROM delegates d WHERE d.user_id = ?1",
        params![user_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let (f_norm, f_int, f_lead, f_obs, f_fa, f_hotel): (f64, f64, f64, f64, f64, f64) = conn
        .query_row(
            "SELECT fee_normal, fee_internal, fee_leader, fee_observer, fee_faculty_advisor, fee_hotel_per_night
             FROM conference_settings WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )?;

    let conf_fee = match dtype.as_str() {
        "observer" => f_obs,
        "faculty_advisor" => f_fa,
        "internal" => f_int,
        _ => {
            if is_leader == 1 {
                f_lead
            } else {
                f_norm
            }
        }
    };
    Ok((conf_fee, f_hotel, dtype))
}

pub fn active_conference_fee_status(conn: &Connection, user_id: i64) -> AppResult<Option<String>> {
    match conn.query_row(
        "SELECT status FROM order_items
         WHERE delegate_user_id = ?1 AND item_type = 'conference_fee' AND status != 'refunded'
         ORDER BY id DESC LIMIT 1",
        params![user_id],
        |r| r.get::<_, String>(0),
    ) {
        Ok(s) => Ok(Some(s)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn active_special_service_status(
    conn: &Connection,
    user_id: i64,
    service_id: i64,
) -> AppResult<Option<String>> {
    match conn.query_row(
        "SELECT status FROM order_items
         WHERE delegate_user_id = ?1 AND item_type = 'special_service'
           AND service_id = ?2 AND status != 'refunded'
         ORDER BY id DESC LIMIT 1",
        params![user_id, service_id],
        |r| r.get::<_, String>(0),
    ) {
        Ok(s) => Ok(Some(s)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn generate_order_serial(type_code: &str, seq_no: i64, delegate_type: &str) -> String {
    let ts = Utc::now().format("%Y%m%d%H%M%S");
    let dtype_short = match delegate_type {
        "internal" => "INT",
        "observer" => "OBS",
        "faculty_advisor" => "FAC",
        "team" => "TEM",
        _ => "NOR",
    };
    let rand_suffix: u16 = rand::thread_rng().gen_range(1000..9999);
    format!("{type_code}-D{seq_no:04}-{ts}-{dtype_short}-{rand_suffix}")
}

pub fn parse_deadline(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M"))
        .or_else(|_| NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%dT%H:%M:%S"))
        .ok()
}

pub fn compute_refund_ratio(conn: &Connection) -> AppResult<f64> {
    let (full_dl, half_dl): (String, String) = conn.query_row(
        "SELECT full_refund_deadline, half_refund_deadline FROM conference_settings WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let now = Utc::now().naive_utc();
    if let Some(full_dt) = parse_deadline(&full_dl) {
        if now <= full_dt {
            return Ok(1.0);
        }
    }
    if let Some(half_dt) = parse_deadline(&half_dl) {
        if now <= half_dt {
            return Ok(0.5);
        } else {
            return Err(AppError::bad_request(
                "Refund period has closed (past half-refund deadline / 已超过退半款截止时间，无法退费)",
            ));
        }
    }
    Ok(1.0)
}

/// Delegate.BasicInfo (SRS 3.4)
pub async fn get_dashboard(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_delegate() {
        return Err(AppError::forbidden("Delegate account required"));
    }

    let uid = ctx.principal_id;
    let profile = conn.query_row(
        "SELECT d.reg_no, d.user_id, u.email, u.email_verified, d.pending_email,
                d.name, d.gender, d.school, d.phone, d.id_card,
                d.delegate_type, d.participation_mode, d.team_id,
                t.name, t.join_code, t.leader_user_id,
                d.first_choice_committee_id, c1.name,
                d.second_choice_committee_id, c2.name,
                d.student_id_photo, d.student_no, d.college, d.enrollment_year, d.internal_status,
                d.work_card_photo, d.fa_college, d.employee_no, d.fa_status,
                d.round1_file_path, d.round1_submitted_at, d.round1_review,
                d.assigned_committee_id, ac.name, ac.round2_type, ac.round1_prompt_path, ac.round2_prompt_path,
                d.committee_assigned_at,
                d.round2_file_path, d.round2_submitted_at, d.round2_review,
                d.assigned_seat_id, s.seat_label, d.seat_assigned_at,
                d.is_dropped, d.drop_requested, d.id_type
         FROM delegates d
         JOIN users u ON u.id = d.user_id
         LEFT JOIN teams t ON t.id = d.team_id
         LEFT JOIN committees c1 ON c1.id = d.first_choice_committee_id
         LEFT JOIN committees c2 ON c2.id = d.second_choice_committee_id
         LEFT JOIN committees ac ON ac.id = d.assigned_committee_id
         LEFT JOIN seats s ON s.id = d.assigned_seat_id
         WHERE d.user_id = ?1",
        params![uid],
        |r| {
            let assigned_committee_id: Option<i64> = r.get(32)?;
            let assigned_seat_id: Option<i64> = r.get(41)?;
            let dtype: String = r.get(10)?;
            let allocation_status = if dtype == "observer" || dtype == "faculty_advisor" {
                "observer_exempt"
            } else if assigned_seat_id.is_some() {
                "seat_assigned"
            } else if assigned_committee_id.is_some() {
                "committee_assigned"
            } else {
                "unassigned"
            };
            let leader_uid: Option<i64> = r.get(15)?;
            let raw_id: String = r.get(9)?;
            let id_type: String = r.get(46)?;
            let masked_id = if raw_id.is_empty() || raw_id.starts_with("exempt:") {
                String::new()
            } else {
                let plain = state.cipher.decrypt(&raw_id).unwrap_or(raw_id);
                mask_id_card(&plain)
            };
            Ok(json!({
                "reg_no": r.get::<_, i64>(0)?,
                "user_id": r.get::<_, i64>(1)?,
                "email": r.get::<_, String>(2)?,
                "email_verified": r.get::<_, i64>(3)? == 1,
                "pending_email": r.get::<_, Option<String>>(4)?,
                "name": r.get::<_, String>(5)?,
                "gender": r.get::<_, String>(6)?,
                "school": r.get::<_, String>(7)?,
                "phone": r.get::<_, String>(8)?,
                "id_type": id_type,
                "id_card": masked_id,
                "delegate_type": dtype,
                "participation_mode": r.get::<_, String>(11)?,
                "team_id": r.get::<_, Option<i64>>(12)?,
                "team_name": r.get::<_, Option<String>>(13)?,
                "team_join_code": r.get::<_, Option<String>>(14)?,
                "is_team_leader": leader_uid == Some(uid),
                "first_choice_committee_id": r.get::<_, Option<i64>>(16)?,
                "first_choice_committee_name": r.get::<_, Option<String>>(17)?,
                "second_choice_committee_id": r.get::<_, Option<i64>>(18)?,
                "second_choice_committee_name": r.get::<_, Option<String>>(19)?,
                "student_id_photo": r.get::<_, String>(20)?,
                "student_no": r.get::<_, String>(21)?,
                "college": r.get::<_, String>(22)?,
                "enrollment_year": r.get::<_, String>(23)?,
                "internal_status": r.get::<_, String>(24)?,
                "work_card_photo": r.get::<_, String>(25)?,
                "fa_college": r.get::<_, String>(26)?,
                "employee_no": r.get::<_, String>(27)?,
                "fa_status": r.get::<_, String>(28)?,
                "round1_file_path": r.get::<_, String>(29)?,
                "round1_submitted_at": r.get::<_, Option<String>>(30)?,
                "round1_review": r.get::<_, String>(31)?,
                "assigned_committee_id": assigned_committee_id,
                "assigned_committee_name": r.get::<_, Option<String>>(33)?,
                "assigned_committee_round2_type": r.get::<_, Option<String>>(34)?,
                "assigned_committee_round1_prompt": r.get::<_, Option<String>>(35)?,
                "assigned_committee_round2_prompt": r.get::<_, Option<String>>(36)?,
                "committee_assigned_at": r.get::<_, Option<String>>(37)?,
                "round2_file_path": r.get::<_, String>(38)?,
                "round2_submitted_at": r.get::<_, Option<String>>(39)?,
                "round2_review": r.get::<_, String>(40)?,
                "assigned_seat_id": assigned_seat_id,
                "assigned_seat_label": r.get::<_, Option<String>>(42)?,
                "seat_assigned_at": r.get::<_, Option<String>>(43)?,
                "is_dropped": r.get::<_, i64>(44)? == 1,
                "drop_requested": r.get::<_, i64>(45)? == 1,
                "allocation_status": allocation_status,
            }))
        },
    )?;

    let (conf_fee, hotel_rate, _) = fee_for_delegate(&conn, uid)?;

    // Interview slots
    let mut slot_stmt = conn.prepare(
        "SELECT id, committee_id, slot_index, start_time, end_time, status, created_at
         FROM interview_slots WHERE delegate_user_id = ?1 ORDER BY slot_index ASC",
    )?;
    let interview_slots: Vec<Value> = slot_stmt
        .query_map(params![uid], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "committee_id": r.get::<_, i64>(1)?,
                "slot_index": r.get::<_, i64>(2)?,
                "start_time": r.get::<_, String>(3)?,
                "end_time": r.get::<_, String>(4)?,
                "status": r.get::<_, String>(5)?,
                "created_at": r.get::<_, String>(6)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    // Orders & items for this delegate
    let mut item_stmt = conn.prepare(
        "SELECT oi.id, oi.order_id, o.serial_no, o.status as order_status, o.created_at,
                oi.item_type, oi.service_id, ss.title_zh, ss.title_en, oi.nights, oi.amount, oi.status,
                o.team_id
         FROM order_items oi
         JOIN orders o ON o.id = oi.order_id
         LEFT JOIN special_services ss ON ss.id = oi.service_id
         WHERE oi.delegate_user_id = ?1
         ORDER BY o.id DESC, oi.id ASC",
    )?;
    let order_items: Vec<Value> = item_stmt
        .query_map(params![uid], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "order_id": r.get::<_, i64>(1)?,
                "serial_no": r.get::<_, String>(2)?,
                "order_status": r.get::<_, String>(3)?,
                "created_at": r.get::<_, String>(4)?,
                "item_type": r.get::<_, String>(5)?,
                "service_id": r.get::<_, Option<i64>>(6)?,
                "service_title_zh": r.get::<_, Option<String>>(7)?,
                "service_title_en": r.get::<_, Option<String>>(8)?,
                "nights": r.get::<_, i64>(9)?,
                "amount": r.get::<_, f64>(10)?,
                "status": r.get::<_, String>(11)?,
                "is_team_order": r.get::<_, Option<i64>>(12)?.is_some(),
            }))
        })?
        .collect::<Result<_, _>>()?;

    // Refunds
    let mut ref_stmt = conn.prepare(
        "SELECT id, refund_no, order_id, original_amount, refund_ratio, refund_amount,
                method, alipay_account, bank_name, bank_account, status, created_at
         FROM refund_requests WHERE delegate_user_id = ?1 ORDER BY id DESC",
    )?;
    let refunds: Vec<Value> = ref_stmt
        .query_map(params![uid], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "refund_no": r.get::<_, String>(1)?,
                "order_id": r.get::<_, i64>(2)?,
                "original_amount": r.get::<_, f64>(3)?,
                "refund_ratio": r.get::<_, f64>(4)?,
                "refund_amount": r.get::<_, f64>(5)?,
                "method": r.get::<_, String>(6)?,
                "alipay_account": r.get::<_, String>(7)?,
                "bank_name": r.get::<_, String>(8)?,
                "bank_account": r.get::<_, String>(9)?,
                "status": r.get::<_, String>(10)?,
                "created_at": r.get::<_, String>(11)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    // Special service enrollments
    let mut sp_stmt = conn.prepare(
        "SELECT e.id, e.service_id, s.title_zh, s.title_en, s.fee, e.status, e.created_at
         FROM special_service_enrollments e
         JOIN special_services s ON s.id = e.service_id
         WHERE e.delegate_user_id = ?1 ORDER BY e.id DESC",
    )?;
    let enrollments: Vec<Value> = sp_stmt
        .query_map(params![uid], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "service_id": r.get::<_, i64>(1)?,
                "title_zh": r.get::<_, String>(2)?,
                "title_en": r.get::<_, String>(3)?,
                "fee": r.get::<_, f64>(4)?,
                "status": r.get::<_, String>(5)?,
                "created_at": r.get::<_, String>(6)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    // First choice committee round1 prompt (so delegate can download Round 1 prompt before committee assignment)
    let first_choice_prompt: Option<String> = conn
        .query_row(
            "SELECT c.round1_prompt_path FROM delegates d
             LEFT JOIN committees c ON c.id = d.first_choice_committee_id
             WHERE d.user_id = ?1",
            params![uid],
            |r| r.get(0),
        )
        .ok()
        .flatten();

    let conf_fee_status = active_conference_fee_status(&conn, uid)?;

    Ok(Json(json!({
        "profile": profile,
        "first_choice_round1_prompt": first_choice_prompt.unwrap_or_default(),
        "my_fees": {
            "conference_fee": conf_fee,
            "hotel_per_night": hotel_rate,
            "conference_fee_status": conf_fee_status.clone().unwrap_or_else(|| "none".to_string()),
            "can_pay_conference_fee": conf_fee_status.is_none(),
        },
        "interview_slots": interview_slots,
        "order_items": order_items,
        "refunds": refunds,
        "special_enrollments": enrollments,
    })))
}

#[derive(Deserialize)]
pub struct EmailChangeReq {
    pub new_email: String,
}

/// Request email change (requires admin approval per SRS 3.1)
pub async fn request_email_change(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<EmailChangeReq>,
) -> AppResult<Json<Value>> {
    let new_email = req.new_email.trim().to_lowercase();
    if !new_email.contains('@') {
        return Err(AppError::bad_request("Valid email required"));
    }
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_delegate() {
        return Err(AppError::forbidden("Delegate account required"));
    }

    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM users WHERE email = ?1",
        params![new_email],
        |r| r.get(0),
    )?;
    if exists > 0 {
        return Err(AppError::conflict("This email is already registered"));
    }

    conn.execute(
        "UPDATE delegates SET pending_email = ?1 WHERE user_id = ?2",
        params![new_email, ctx.principal_id],
    )?;
    log_audit(
        &conn,
        "delegate",
        Some(ctx.principal_id),
        &ctx.email,
        "Delegate.EmailChangeRequest",
        &format!("user:{}", ctx.principal_id),
        &format!("requested={new_email}"),
    );

    Ok(Json(json!({
        "ok": true,
        "message": "Email change request submitted for administrator approval"
    })))
}

#[derive(Deserialize)]
pub struct IdentityProofReq {
    pub proof_type: String, // "internal" | "faculty_advisor"
    pub photo_url: String,
    pub student_no: Option<String>,
    pub college: Option<String>,
    pub enrollment_year: Option<String>,
    pub employee_no: Option<String>,
}

/// Upload or update Student ID / Faculty Work Card proof of identity after registration (Item 4)
pub async fn upload_identity_proof(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<IdentityProofReq>,
) -> AppResult<Json<Value>> {
    if req.photo_url.trim().is_empty() {
        return Err(AppError::bad_request("Identity proof image is required"));
    }
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_delegate() {
        return Err(AppError::forbidden("Delegate account required"));
    }

    match req.proof_type.as_str() {
        "internal" => {
            conn.execute(
                "UPDATE delegates
                 SET delegate_type = 'internal',
                     student_id_photo = ?1,
                     student_no = COALESCE(NULLIF(?2, ''), student_no),
                     college = COALESCE(NULLIF(?3, ''), college),
                     enrollment_year = COALESCE(NULLIF(?4, ''), enrollment_year),
                     internal_status = 'pending'
                 WHERE user_id = ?5",
                params![
                    req.photo_url.trim(),
                    req.student_no.as_deref().unwrap_or("").trim(),
                    req.college.as_deref().unwrap_or("").trim(),
                    req.enrollment_year.as_deref().unwrap_or("").trim(),
                    ctx.principal_id,
                ],
            )?;
        }
        "faculty_advisor" => {
            conn.execute(
                "UPDATE delegates
                 SET delegate_type = 'faculty_advisor',
                     work_card_photo = ?1,
                     fa_college = COALESCE(NULLIF(?2, ''), fa_college),
                     employee_no = COALESCE(NULLIF(?3, ''), employee_no),
                     fa_status = 'pending'
                 WHERE user_id = ?4",
                params![
                    req.photo_url.trim(),
                    req.college.as_deref().unwrap_or("").trim(),
                    req.employee_no.as_deref().unwrap_or("").trim(),
                    ctx.principal_id,
                ],
            )?;
        }
        _ => {
            return Err(AppError::bad_request(
                "proof_type must be 'internal' or 'faculty_advisor'",
            ));
        }
    }

    log_audit(
        &conn,
        "delegate",
        Some(ctx.principal_id),
        &ctx.email,
        "Delegate.IdentityProofUpload",
        &format!("user:{}", ctx.principal_id),
        &format!("type={}, url={}", req.proof_type, req.photo_url.trim()),
    );

    Ok(Json(json!({
        "ok": true,
        "message": "Identity proof uploaded and submitted for verification (身份证明已上传，等待组委审核)"
    })))
}

#[derive(Deserialize)]
pub struct TestUploadReq {
    pub file_url: String,
}

/// Delegate.FirstTest.Upload (SRS 3.3)
pub async fn submit_round1(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<TestUploadReq>,
) -> AppResult<Json<Value>> {
    if req.file_url.trim().is_empty() {
        return Err(AppError::bad_request("File URL is required"));
    }
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_delegate() {
        return Err(AppError::forbidden("Delegate account required"));
    }

    let dtype: String = conn.query_row(
        "SELECT delegate_type FROM delegates WHERE user_id = ?1",
        params![ctx.principal_id],
        |r| r.get(0),
    )?;
    if dtype == "observer" || dtype == "faculty_advisor" {
        return Err(AppError::bad_request(
            "Observers and faculty advisors do not submit committee allocation tests",
        ));
    }

    let r1_dl: String = conn.query_row(
        "SELECT round1_deadline FROM conference_settings WHERE id = 1",
        [],
        |r| r.get(0),
    )?;
    if let Some(dl) = parse_deadline(&r1_dl) {
        if Utc::now().naive_utc() > dl {
            return Err(AppError::bad_request(
                "Round 1 academic test submission deadline has passed",
            ));
        }
    }

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE delegates SET round1_file_path = ?1, round1_submitted_at = ?2 WHERE user_id = ?3",
        params![req.file_url.trim(), now, ctx.principal_id],
    )?;
    log_audit(
        &conn,
        "delegate",
        Some(ctx.principal_id),
        &ctx.email,
        "Delegate.FirstTest.Upload",
        &format!("user:{}", ctx.principal_id),
        req.file_url.trim(),
    );

    Ok(Json(json!({ "ok": true, "submitted_at": now })))
}

/// Delegate.SecondTest.Upload (SRS 3.3 - Written Round 2)
pub async fn submit_round2(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<TestUploadReq>,
) -> AppResult<Json<Value>> {
    if req.file_url.trim().is_empty() {
        return Err(AppError::bad_request("File URL is required"));
    }
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_delegate() {
        return Err(AppError::forbidden("Delegate account required"));
    }

    let (cid, r2_type): (Option<i64>, Option<String>) = conn.query_row(
        "SELECT d.assigned_committee_id, c.round2_type
         FROM delegates d LEFT JOIN committees c ON c.id = d.assigned_committee_id
         WHERE d.user_id = ?1",
        params![ctx.principal_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    if cid.is_none() {
        return Err(AppError::bad_request(
            "You have not been assigned to a committee yet",
        ));
    }
    if r2_type.as_deref() != Some("written") {
        return Err(AppError::bad_request(
            "Your assigned committee does not use a Round 2 written test",
        ));
    }

    let r2_dl: String = conn.query_row(
        "SELECT round2_deadline FROM conference_settings WHERE id = 1",
        [],
        |r| r.get(0),
    )?;
    if let Some(dl) = parse_deadline(&r2_dl) {
        if Utc::now().naive_utc() > dl {
            return Err(AppError::bad_request(
                "Round 2 academic test deadline has passed",
            ));
        }
    }

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE delegates SET round2_file_path = ?1, round2_submitted_at = ?2 WHERE user_id = ?3",
        params![req.file_url.trim(), now, ctx.principal_id],
    )?;
    log_audit(
        &conn,
        "delegate",
        Some(ctx.principal_id),
        &ctx.email,
        "Delegate.SecondTest.Upload",
        &format!("user:{}", ctx.principal_id),
        req.file_url.trim(),
    );

    Ok(Json(json!({ "ok": true, "submitted_at": now })))
}

#[derive(Deserialize)]
pub struct InterviewSlotInput {
    pub start_time: String, // YYYY-MM-DDTHH:MM (15-min increments)
    pub end_time: String,
}

#[derive(Deserialize)]
pub struct AppointInterviewReq {
    pub slots: Vec<InterviewSlotInput>,
}

/// Delegate.SecondTest.Appoint (SRS 3.3 - up to 3 interview time slots, 15-minute granularity)
pub async fn book_interview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<AppointInterviewReq>,
) -> AppResult<Json<Value>> {
    if req.slots.is_empty() || req.slots.len() > 3 {
        return Err(AppError::bad_request(
            "Please select between 1 and 3 interview time slots",
        ));
    }

    for slot in &req.slots {
        let start = parse_deadline(&slot.start_time)
            .ok_or_else(|| AppError::bad_request("Invalid start_time format (use YYYY-MM-DDTHH:MM)"))?;
        let end = parse_deadline(&slot.end_time)
            .ok_or_else(|| AppError::bad_request("Invalid end_time format (use YYYY-MM-DDTHH:MM)"))?;
        if end <= start {
            return Err(AppError::bad_request("Interview end time must be after start time"));
        }
        if start.minute() % 15 != 0 || end.minute() % 15 != 0 {
            return Err(AppError::bad_request(
                "Interview start and end times must be in 15-minute increments (精确到15分钟)",
            ));
        }
    }

    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_delegate() {
        return Err(AppError::forbidden("Delegate account required"));
    }

    let (cid, r2_type, dname, cname): (Option<i64>, Option<String>, String, Option<String>) = conn
        .query_row(
            "SELECT d.assigned_committee_id, c.round2_type, d.name, c.name
             FROM delegates d LEFT JOIN committees c ON c.id = d.assigned_committee_id
             WHERE d.user_id = ?1",
            params![ctx.principal_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;

    let committee_id =
        cid.ok_or_else(|| AppError::bad_request("You have not been assigned to a committee yet"))?;
    if r2_type.as_deref() != Some("interview") {
        return Err(AppError::bad_request(
            "Your assigned committee does not use a Round 2 interview",
        ));
    }

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM interview_slots WHERE delegate_user_id = ?1 AND committee_id = ?2",
        params![ctx.principal_id, committee_id],
    )?;

    for (idx, slot) in req.slots.iter().enumerate() {
        tx.execute(
            "INSERT INTO interview_slots (delegate_user_id, committee_id, slot_index, start_time, end_time, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6)",
            params![
                ctx.principal_id,
                committee_id,
                (idx + 1) as i64,
                slot.start_time.trim(),
                slot.end_time.trim(),
                now
            ],
        )?;
    }

    // Notify committee dais
    let mut dais_emails = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT email FROM users WHERE account_kind = 'management' AND is_active = 1
             AND (assigned_committee_id = ?1 OR mgmt_role IN ('academic', 'admin'))",
        )?;
        let rows = stmt.query_map(params![committee_id], |r| r.get::<_, String>(0))?;
        for e in rows.flatten() {
            dais_emails.push(e);
        }
    }
    let cname_str = cname.unwrap_or_else(|| format!("Committee #{committee_id}"));
    for email in &dais_emails {
        record_email(
            &tx,
            email,
            "代表预约面试通知 / Interview Booking Notification",
            &format!("代表 {} 已为 {} 预约了 {} 个第二轮面试时间段，请登录系统确认。", dname, cname_str, req.slots.len()),
            &ctx.email,
        );
    }
    record_sms(
        &tx,
        &format!("dais:committee:{committee_id}"),
        &format!("【模联学术】代表 {} 已预约 {} 面试时间，请尽快确认。", dname, cname_str),
        None,
        &ctx.email,
        "simulated",
    );

    log_audit(
        &tx,
        "delegate",
        Some(ctx.principal_id),
        &ctx.email,
        "Delegate.SecondTest.Appoint",
        &format!("committee:{committee_id}"),
        &format!("slots={}", req.slots.len()),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "message": "Interview slots booked. Committee Dais has been notified."
    })))
}

#[derive(Deserialize)]
pub struct CreateOrderReq {
    pub pay_conference_fee: bool,
    pub hotel_nights: i64,
    pub special_service_ids: Vec<i64>,
}

/// Delegate.Pay (SRS 3.4)
pub async fn create_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateOrderReq>,
) -> AppResult<Json<Value>> {
    if !req.pay_conference_fee && req.hotel_nights <= 0 && req.special_service_ids.is_empty() {
        return Err(AppError::bad_request("Select at least one payment item"));
    }

    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_delegate() {
        return Err(AppError::forbidden("Delegate account required"));
    }

    let uid = ctx.principal_id;
    let (conf_fee, hotel_rate, dtype) = fee_for_delegate(&conn, uid)?;
    let reg_no: i64 = conn.query_row(
        "SELECT reg_no FROM delegates WHERE user_id = ?1",
        params![uid],
        |r| r.get(0),
    )?;

    let mut type_code = String::new();
    if req.pay_conference_fee {
        type_code.push('C');
    }
    if req.hotel_nights > 0 {
        type_code.push('H');
    }
    if !req.special_service_ids.is_empty() {
        type_code.push('S');
    }
    let serial_no = generate_order_serial(&type_code, reg_no, &dtype);
    let now = Utc::now().to_rfc3339();

    let tx = conn.transaction()?;
    let mut total = 0.0f64;
    let mut items_to_insert: Vec<(String, Option<i64>, i64, f64)> = Vec::new();

    if req.pay_conference_fee {
        if let Some(existing_status) = active_conference_fee_status(&tx, uid)? {
            return Err(AppError::conflict(format!(
                "Admission/conference fee already has an active order (status: {existing_status}). Each delegate only pays the admission fee once (会费已缴纳或已有待确认订单，每位代表仅需缴纳一次会费)."
            )));
        }
        total += conf_fee;
        items_to_insert.push(("conference_fee".to_string(), None, 0, conf_fee));
    }
    if req.hotel_nights > 0 {
        let hotel_amt = hotel_rate * (req.hotel_nights as f64);
        total += hotel_amt;
        items_to_insert.push(("hotel".to_string(), None, req.hotel_nights, hotel_amt));
    }
    let mut seen_services = std::collections::HashSet::new();
    for sid in &req.special_service_ids {
        if !seen_services.insert(*sid) {
            continue;
        }
        if let Some(existing_status) = active_special_service_status(&tx, uid, *sid)? {
            return Err(AppError::conflict(format!(
                "Special service #{sid} already has an active order (status: {existing_status}) (该特殊服务已报名或有待确认订单，不可重复缴费)."
            )));
        }
        let fee: f64 = tx
            .query_row(
                "SELECT fee FROM special_services WHERE id = ?1 AND is_active = 1",
                params![sid],
                |r| r.get(0),
            )
            .map_err(|_| AppError::bad_request(format!("Special service #{sid} not found")))?;
        total += fee;
        items_to_insert.push(("special_service".to_string(), Some(*sid), 0, fee));
    }

    tx.execute(
        "INSERT INTO orders (serial_no, payer_user_id, total_amount, status, created_at)
         VALUES (?1, ?2, ?3, 'pending', ?4)",
        params![serial_no, uid, total, now],
    )?;
    let order_id = tx.last_insert_rowid();

    for (item_type, sid, nights, amount) in &items_to_insert {
        tx.execute(
            "INSERT INTO order_items (order_id, delegate_user_id, item_type, service_id, nights, amount, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending')",
            params![order_id, uid, item_type, sid, nights, amount],
        )?;
        if item_type == "special_service" {
            if let Some(service_id) = sid {
                tx.execute(
                    "INSERT INTO special_service_enrollments (delegate_user_id, service_id, status, order_id, created_at)
                     VALUES (?1, ?2, 'pending_payment', ?3, ?4)
                     ON CONFLICT(delegate_user_id, service_id) DO UPDATE SET status = 'pending_payment', order_id = ?3",
                    params![uid, service_id, order_id, now],
                )?;
            }
        }
    }

    log_audit(
        &tx,
        "delegate",
        Some(uid),
        &ctx.email,
        "Delegate.Pay",
        &format!("order:{order_id}"),
        &format!("serial={serial_no}, total={total:.2}"),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "order_id": order_id,
        "serial_no": serial_no,
        "total_amount": total,
        "message": "Order generated. Please include the transaction serial number in your transfer memo."
    })))
}

#[derive(Deserialize)]
pub struct RefundReq {
    pub order_item_ids: Vec<i64>,
    pub method: String, // "cash_onsite" | "alipay" | "bank"
    pub alipay_account: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account: Option<String>,
}

/// Delegate.Refund (SRS 3.4)
pub async fn request_refund(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<RefundReq>,
) -> AppResult<Json<Value>> {
    if req.order_item_ids.is_empty() {
        return Err(AppError::bad_request("Select at least one paid item to refund"));
    }
    if !matches!(req.method.as_str(), "cash_onsite" | "alipay" | "bank") {
        return Err(AppError::bad_request("Invalid refund method"));
    }
    if req.method == "alipay" && req.alipay_account.as_deref().unwrap_or("").trim().is_empty() {
        return Err(AppError::bad_request("Alipay account is required"));
    }
    if req.method == "bank"
        && (req.bank_name.as_deref().unwrap_or("").trim().is_empty()
            || req.bank_account.as_deref().unwrap_or("").trim().is_empty())
    {
        return Err(AppError::bad_request("Bank name and account number are required"));
    }

    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    if !ctx.is_delegate() {
        return Err(AppError::forbidden("Delegate account required"));
    }

    let ratio = compute_refund_ratio(&conn)?;
    let dname: String = conn.query_row(
        "SELECT name FROM delegates WHERE user_id = ?1",
        params![ctx.principal_id],
        |r| r.get(0),
    )?;

    let tx = conn.transaction()?;
    let mut original_total = 0.0f64;
    let mut first_order_id = 0i64;
    let mut all_special = true;

    for item_id in &req.order_item_ids {
        let (oid, item_type, amount, status): (i64, String, f64, String) = tx
            .query_row(
                "SELECT order_id, item_type, amount, status FROM order_items
                 WHERE id = ?1 AND delegate_user_id = ?2",
                params![item_id, ctx.principal_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|_| AppError::not_found(format!("Order item #{item_id} not found")))?;
        if status != "paid" {
            return Err(AppError::bad_request("Only paid items can be refunded"));
        }
        if item_type != "special_service" {
            all_special = false;
        }
        if first_order_id == 0 {
            first_order_id = oid;
        }
        original_total += amount;
    }

    if req.method == "cash_onsite" && !all_special {
        return Err(AppError::bad_request(
            "On-site cash refund is only available for special services (会场现金退费仅限特殊活动)",
        ));
    }

    let refund_amount = (original_total * ratio * 100.0).round() / 100.0;
    let refund_no = format!(
        "RF-{}-{}",
        Utc::now().format("%Y%m%d%H%M%S"),
        rand::thread_rng().gen_range(1000..9999)
    );
    let now = Utc::now().to_rfc3339();

    tx.execute(
        "INSERT INTO refund_requests (
            refund_no, order_id, delegate_user_id, order_item_ids_json,
            original_amount, refund_ratio, refund_amount,
            method, alipay_account, bank_name, bank_account, status, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'pending', ?12)",
        params![
            refund_no,
            first_order_id,
            ctx.principal_id,
            serde_json::to_string(&req.order_item_ids).unwrap(),
            original_total,
            ratio,
            refund_amount,
            req.method,
            req.alipay_account.unwrap_or_default(),
            req.bank_name.unwrap_or_default(),
            req.bank_account.unwrap_or_default(),
            now,
        ],
    )?;

    for item_id in &req.order_item_ids {
        tx.execute(
            "UPDATE order_items SET status = 'refund_requested' WHERE id = ?1",
            params![item_id],
        )?;
    }

    // SRS 3.4: SMS Finance team with refund applicant, refund serial no, and refund amount
    record_sms(
        &tx,
        "finance_team",
        &format!(
            "【退费申请】退款人：{}，退款单号：{}，应退金额：¥{:.2}（比例 {:.0}%）。",
            dname,
            refund_no,
            refund_amount,
            ratio * 100.0
        ),
        None,
        &ctx.email,
        "simulated",
    );
    log_audit(
        &tx,
        "delegate",
        Some(ctx.principal_id),
        &ctx.email,
        "Delegate.Refund",
        &refund_no,
        &format!("amount={refund_amount:.2}, ratio={ratio}"),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "refund_no": refund_no,
        "original_amount": original_total,
        "refund_ratio": ratio,
        "refund_amount": refund_amount,
        "message": "Refund request submitted and Finance team notified."
    })))
}
