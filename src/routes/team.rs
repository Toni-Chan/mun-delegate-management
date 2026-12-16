use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::Utc;
use rand::Rng;
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::auth::{authenticate, hash_password, log_audit, AuthContext};
use crate::error::{AppError, AppResult};
use crate::notifications::{record_email, record_sms};
use crate::routes::delegate::{
    active_conference_fee_status, active_special_service_status, compute_refund_ratio,
    fee_for_delegate, generate_order_serial,
};
use crate::AppState;

/// Resolves the team ID that the current session (either team account OR designated team leader) manages.
fn resolve_managed_team_id(conn: &Connection, ctx: &AuthContext) -> AppResult<i64> {
    if ctx.is_team_account() {
        return Ok(ctx.principal_id);
    }
    if ctx.is_delegate() {
        let tid: i64 = conn
            .query_row(
                "SELECT id FROM teams WHERE leader_user_id = ?1",
                params![ctx.principal_id],
                |r| r.get(0),
            )
            .map_err(|_| AppError::forbidden("You are not the designated leader of any team"))?;
        return Ok(tid);
    }
    Err(AppError::forbidden("Team or Team Leader access required"))
}

/// Team.TeamCtrl dashboard (SRS 3.6)
pub async fn get_team_dashboard(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;

    let team = conn.query_row(
        "SELECT t.id, t.name, t.public_email, t.join_code, t.leader_user_id, d.name, u.email, t.created_at
         FROM teams t
         LEFT JOIN delegates d ON d.user_id = t.leader_user_id
         LEFT JOIN users u ON u.id = t.leader_user_id
         WHERE t.id = ?1",
        params![team_id],
        |r| {
            let leader_uid: Option<i64> = r.get(4)?;
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "public_email": r.get::<_, String>(2)?,
                "join_code": r.get::<_, String>(3)?,
                "leader_user_id": leader_uid,
                "leader_name": r.get::<_, Option<String>>(5)?,
                "leader_email": r.get::<_, Option<String>>(6)?,
                "needs_leader": leader_uid.is_none(),
                "created_at": r.get::<_, String>(7)?,
            }))
        },
    )?;

    let mut m_stmt = conn.prepare(
        "SELECT d.reg_no, d.user_id, d.name, d.gender, d.school, d.phone, u.email,
                d.delegate_type, d.is_dropped, d.drop_requested,
                c.name, s.seat_label
         FROM delegates d
         JOIN users u ON u.id = d.user_id
         LEFT JOIN committees c ON c.id = d.assigned_committee_id
         LEFT JOIN seats s ON s.id = d.assigned_seat_id
         WHERE d.team_id = ?1
         ORDER BY d.reg_no ASC",
    )?;
    let mut members: Vec<Value> = Vec::new();
    let raw_members: Vec<(i64, i64, String, String, String, String, String, String, i64, i64, Option<String>, Option<String>)> = m_stmt
        .query_map(params![team_id], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
            ))
        })?
        .collect::<Result<_, _>>()?;

    for (reg_no, uid, name, gender, school, phone, email, dtype, is_dropped, drop_req, cname, slabel) in raw_members {
        let (conf_fee, hotel_rate, _) = fee_for_delegate(&conn, uid)?;
        let mut oi_stmt = conn.prepare(
            "SELECT oi.id, oi.order_id, o.serial_no, oi.item_type, oi.service_id,
                    ss.title_zh, ss.title_en, oi.nights, oi.amount, oi.status
             FROM order_items oi
             JOIN orders o ON o.id = oi.order_id
             LEFT JOIN special_services ss ON ss.id = oi.service_id
             WHERE oi.delegate_user_id = ?1 ORDER BY oi.id DESC",
        )?;
        let items: Vec<Value> = oi_stmt
            .query_map(params![uid], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "order_id": r.get::<_, i64>(1)?,
                    "serial_no": r.get::<_, String>(2)?,
                    "item_type": r.get::<_, String>(3)?,
                    "service_id": r.get::<_, Option<i64>>(4)?,
                    "service_title_zh": r.get::<_, Option<String>>(5)?,
                    "service_title_en": r.get::<_, Option<String>>(6)?,
                    "nights": r.get::<_, i64>(7)?,
                    "amount": r.get::<_, f64>(8)?,
                    "status": r.get::<_, String>(9)?,
                }))
            })?
            .collect::<Result<_, _>>()?;

        let mut sp_stmt = conn.prepare(
            "SELECT e.service_id, s.title_zh, s.title_en, e.status
             FROM special_service_enrollments e
             JOIN special_services s ON s.id = e.service_id
             WHERE e.delegate_user_id = ?1",
        )?;
        let specials: Vec<Value> = sp_stmt
            .query_map(params![uid], |r| {
                Ok(json!({
                    "service_id": r.get::<_, i64>(0)?,
                    "title_zh": r.get::<_, String>(1)?,
                    "title_en": r.get::<_, String>(2)?,
                    "status": r.get::<_, String>(3)?,
                }))
            })?
            .collect::<Result<_, _>>()?;

        let conf_fee_status = active_conference_fee_status(&conn, uid)?;

        members.push(json!({
            "reg_no": reg_no,
            "user_id": uid,
            "name": name,
            "gender": gender,
            "school": school,
            "phone": phone,
            "email": email,
            "delegate_type": dtype,
            "is_dropped": is_dropped == 1,
            "drop_requested": drop_req == 1,
            "assigned_committee": cname,
            "assigned_seat": slabel,
            "conference_fee": conf_fee,
            "conference_fee_status": conf_fee_status.clone().unwrap_or_else(|| "none".to_string()),
            "can_pay_conference_fee": conf_fee_status.is_none(),
            "hotel_per_night": hotel_rate,
            "order_items": items,
            "special_enrollments": specials,
        }));
    }

    let mut ord_stmt = conn.prepare(
        "SELECT id, serial_no, total_amount, status, created_at
         FROM orders WHERE team_id = ?1 ORDER BY id DESC",
    )?;
    let team_orders: Vec<Value> = ord_stmt
        .query_map(params![team_id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "serial_no": r.get::<_, String>(1)?,
                "total_amount": r.get::<_, f64>(2)?,
                "status": r.get::<_, String>(3)?,
                "created_at": r.get::<_, String>(4)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({
        "team": team,
        "members": members,
        "orders": team_orders,
    })))
}

#[derive(Deserialize)]
pub struct SearchDelegateQuery {
    pub q: Option<String>,
}

/// Search registered delegates by name or school (SRS 3.6)
pub async fn search_delegates(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SearchDelegateQuery>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let _team_id = resolve_managed_team_id(&conn, &ctx)?;

    let pattern = format!("%{}%", query.q.unwrap_or_default().trim());
    let mut stmt = conn.prepare(
        "SELECT d.reg_no, d.user_id, d.name, d.school, d.delegate_type, d.team_id, t.name
         FROM delegates d
         LEFT JOIN teams t ON t.id = d.team_id
         WHERE d.is_dropped = 0 AND (d.name LIKE ?1 OR d.school LIKE ?1)
         ORDER BY d.reg_no ASC LIMIT 50",
    )?;
    let results: Vec<Value> = stmt
        .query_map(params![pattern], |r| {
            Ok(json!({
                "reg_no": r.get::<_, i64>(0)?,
                "user_id": r.get::<_, i64>(1)?,
                "name": r.get::<_, String>(2)?,
                "school": r.get::<_, String>(3)?,
                "delegate_type": r.get::<_, String>(4)?,
                "team_id": r.get::<_, Option<i64>>(5)?,
                "team_name": r.get::<_, Option<String>>(6)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({ "delegates": results })))
}

#[derive(Deserialize)]
pub struct AssignLeaderReq {
    pub delegate_user_id: i64,
}

/// First-time team login: designate an existing registered delegate as team leader (SRS 3.6)
pub async fn assign_initial_leader(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<AssignLeaderReq>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;

    let current_leader: Option<i64> = conn.query_row(
        "SELECT leader_user_id FROM teams WHERE id = ?1",
        params![team_id],
        |r| r.get(0),
    )?;
    if current_leader.is_some() {
        return Err(AppError::bad_request(
            "Team already has a leader; use transfer leadership instead",
        ));
    }

    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE user_id = ?1 AND is_dropped = 0",
        params![req.delegate_user_id],
        |r| r.get(0),
    )?;
    if exists == 0 {
        return Err(AppError::not_found("Delegate not found"));
    }

    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE teams SET leader_user_id = ?1 WHERE id = ?2",
        params![req.delegate_user_id, team_id],
    )?;
    tx.execute(
        "UPDATE delegates SET team_id = ?1, participation_mode = 'team' WHERE user_id = ?2",
        params![team_id, req.delegate_user_id],
    )?;
    log_audit(
        &tx,
        &ctx.account_kind,
        Some(ctx.principal_id),
        &ctx.email,
        "Team.AssignInitialLeader",
        &format!("team:{team_id}"),
        &format!("leader_user_id={}", req.delegate_user_id),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "leader_user_id": req.delegate_user_id })))
}

#[derive(Deserialize)]
pub struct UpdateTeamInfoReq {
    pub name: String,
    pub public_email: String,
    pub password: Option<String>,
    pub join_code: Option<String>,
}

/// Team.TeamCtrl.ModifyInfo (SRS 3.6 - notifies Organizing Committee if name or email changes)
pub async fn update_team_info(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<UpdateTeamInfoReq>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;

    let (old_name, old_email, old_code): (String, String, String) = conn.query_row(
        "SELECT name, public_email, join_code FROM teams WHERE id = ?1",
        params![team_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;

    let new_name = req.name.trim().to_string();
    let new_email = req.public_email.trim().to_lowercase();
    let new_code = req
        .join_code
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(old_code);

    if new_name.is_empty() || !new_email.contains('@') {
        return Err(AppError::bad_request("Valid team name and email are required"));
    }
    if new_code.len() != 4 {
        return Err(AppError::bad_request("Team join code must be 4 characters"));
    }

    if let Some(pw) = req.password.as_deref().filter(|p| !p.is_empty()) {
        if pw.len() < 6 {
            return Err(AppError::bad_request("Password must be at least 6 characters"));
        }
        let pw_hash = hash_password(pw)?;
        conn.execute(
            "UPDATE teams SET name = ?1, public_email = ?2, join_code = ?3, password_hash = ?4 WHERE id = ?5",
            params![new_name, new_email, new_code, pw_hash, team_id],
        )?;
    } else {
        conn.execute(
            "UPDATE teams SET name = ?1, public_email = ?2, join_code = ?3 WHERE id = ?4",
            params![new_name, new_email, new_code, team_id],
        )?;
    }

    let mut changes = Vec::new();
    if new_name != old_name {
        changes.push(format!("团队名称: {old_name} -> {new_name}"));
    }
    if new_email != old_email {
        changes.push(format!("团队邮箱: {old_email} -> {new_email}"));
    }
    let change_msg = if changes.is_empty() {
        format!("团队 {new_name} 更新了基本信息（名称和邮箱未变动）。")
    } else {
        format!("团队信息发生变更：{}", changes.join("；"))
    };
    record_email(
        &conn,
        "committee@zjumun.org",
        "团队信息变更通知 / Team Info Updated",
        &change_msg,
        &ctx.email,
    );
    log_audit(
        &conn,
        &ctx.account_kind,
        Some(ctx.principal_id),
        &ctx.email,
        "Team.TeamCtrl.ModifyInfo",
        &format!("team:{team_id}"),
        &change_msg,
    );

    Ok(Json(json!({ "ok": true, "message": "Team info updated" })))
}

#[derive(Deserialize)]
pub struct MemberIdsReq {
    pub delegate_user_ids: Vec<i64>,
    pub confirm_delete_team: Option<bool>,
}

/// Add multiple delegates to team (SRS 3.6)
pub async fn add_members(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<MemberIdsReq>,
) -> AppResult<Json<Value>> {
    if req.delegate_user_ids.is_empty() {
        return Err(AppError::bad_request("Select at least one delegate"));
    }
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;

    let tx = conn.transaction()?;
    let mut added = 0usize;
    for uid in &req.delegate_user_ids {
        added += tx.execute(
            "UPDATE delegates SET team_id = ?1, participation_mode = 'team' WHERE user_id = ?2 AND is_dropped = 0",
            params![team_id, uid],
        )?;
    }
    log_audit(
        &tx,
        &ctx.account_kind,
        Some(ctx.principal_id),
        &ctx.email,
        "Team.AddMembers",
        &format!("team:{team_id}"),
        &format!("added={added}"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "added": added })))
}

/// Remove multiple delegates from team; deletes team if all members removed and confirmed (SRS 3.6)
pub async fn remove_members(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<MemberIdsReq>,
) -> AppResult<Json<Value>> {
    if req.delegate_user_ids.is_empty() {
        return Err(AppError::bad_request("Select at least one member"));
    }
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;

    let total_members: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE team_id = ?1",
        params![team_id],
        |r| r.get(0),
    )?;
    let all_selected = req.delegate_user_ids.len() as i64 >= total_members;

    if all_selected && !req.confirm_delete_team.unwrap_or(false) {
        return Ok(Json(json!({
            "ok": false,
            "requires_confirm_delete_team": true,
            "message": "Removing all members will delete the team. Confirm to proceed."
        })));
    }

    let tx = conn.transaction()?;
    for uid in &req.delegate_user_ids {
        tx.execute(
            "UPDATE delegates SET team_id = NULL, participation_mode = 'individual' WHERE user_id = ?1 AND team_id = ?2",
            params![uid, team_id],
        )?;
    }

    let remaining: i64 = tx.query_row(
        "SELECT COUNT(*) FROM delegates WHERE team_id = ?1",
        params![team_id],
        |r| r.get(0),
    )?;
    let mut team_deleted = false;
    if remaining == 0 {
        tx.execute("DELETE FROM teams WHERE id = ?1", params![team_id])?;
        team_deleted = true;
        log_audit(
            &tx,
            &ctx.account_kind,
            Some(ctx.principal_id),
            &ctx.email,
            "Team.TeamCtrl.DeleteTeam",
            &format!("team:{team_id}"),
            "All members removed; team deleted",
        );
    } else {
        log_audit(
            &tx,
            &ctx.account_kind,
            Some(ctx.principal_id),
            &ctx.email,
            "Team.RemoveMembers",
            &format!("team:{team_id}"),
            &format!("removed={}", req.delegate_user_ids.len()),
        );
    }
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "team_deleted": team_deleted })))
}

#[derive(Deserialize)]
pub struct TransferLeaderReq {
    pub new_leader_user_id: Option<i64>,
    pub confirm_dissolve: Option<bool>,
}

/// Team.TeamCtrl.DropLeader (SRS 3.6 - transfer to another member, or dissolve team if none left)
pub async fn transfer_leader(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<TransferLeaderReq>,
) -> AppResult<Json<Value>> {
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;

    let current_leader: Option<i64> = conn.query_row(
        "SELECT leader_user_id FROM teams WHERE id = ?1",
        params![team_id],
        |r| r.get(0),
    )?;

    let other_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE team_id = ?1 AND user_id != COALESCE(?2, -1)",
        params![team_id, current_leader],
        |r| r.get(0),
    )?;

    if other_count == 0 {
        if !req.confirm_dissolve.unwrap_or(false) {
            return Ok(Json(json!({
                "ok": false,
                "requires_confirm_dissolve": true,
                "message": "No other members remain. Transferring leadership will dissolve the team."
            })));
        }
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE delegates SET team_id = NULL, participation_mode = 'individual' WHERE team_id = ?1",
            params![team_id],
        )?;
        tx.execute("DELETE FROM teams WHERE id = ?1", params![team_id])?;
        log_audit(
            &tx,
            &ctx.account_kind,
            Some(ctx.principal_id),
            &ctx.email,
            "Team.TeamCtrl.DeleteTeam",
            &format!("team:{team_id}"),
            "Leader stepped down with no remaining members; team dissolved",
        );
        tx.commit()?;
        return Ok(Json(json!({ "ok": true, "team_dissolved": true })));
    }

    let new_lid = req
        .new_leader_user_id
        .ok_or_else(|| AppError::bad_request("Select a team member to transfer leadership to"))?;
    let in_team: i64 = conn.query_row(
        "SELECT COUNT(*) FROM delegates WHERE user_id = ?1 AND team_id = ?2",
        params![new_lid, team_id],
        |r| r.get(0),
    )?;
    if in_team == 0 {
        return Err(AppError::bad_request("Selected user is not a member of this team"));
    }

    conn.execute(
        "UPDATE teams SET leader_user_id = ?1 WHERE id = ?2",
        params![new_lid, team_id],
    )?;
    log_audit(
        &conn,
        &ctx.account_kind,
        Some(ctx.principal_id),
        &ctx.email,
        "Team.TeamCtrl.DropLeader",
        &format!("team:{team_id}"),
        &format!("new_leader_user_id={new_lid}"),
    );

    Ok(Json(json!({
        "ok": true,
        "team_dissolved": false,
        "new_leader_user_id": new_lid
    })))
}

#[derive(Deserialize)]
pub struct TeamOrderMemberInput {
    pub delegate_user_id: i64,
    pub pay_conference_fee: bool,
    pub hotel_nights: i64,
    pub special_service_ids: Vec<i64>,
}

#[derive(Deserialize)]
pub struct CreateTeamOrderReq {
    pub items: Vec<TeamOrderMemberInput>,
}

/// Team.Pay & Team.TeamCtrl.SpecialEnroll (SRS 3.6)
pub async fn create_team_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateTeamOrderReq>,
) -> AppResult<Json<Value>> {
    if req.items.is_empty() {
        return Err(AppError::bad_request("Select at least one member item"));
    }

    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;

    let tx = conn.transaction()?;
    let mut total = 0.0f64;
    let mut has_c = false;
    let mut has_h = false;
    let mut has_s = false;
    let mut to_insert: Vec<(i64, String, Option<i64>, i64, f64)> = Vec::new();

    let mut seen_conf_users = std::collections::HashSet::new();
    let mut seen_user_services = std::collections::HashSet::new();

    for entry in &req.items {
        let member_name: String = tx
            .query_row(
                "SELECT name FROM delegates WHERE user_id = ?1 AND team_id = ?2",
                params![entry.delegate_user_id, team_id],
                |r| r.get(0),
            )
            .map_err(|_| AppError::bad_request("One or more delegates are not in this team"))?;
        let (conf_fee, hotel_rate, _) = fee_for_delegate(&tx, entry.delegate_user_id)?;
        if entry.pay_conference_fee {
            if !seen_conf_users.insert(entry.delegate_user_id) {
                return Err(AppError::conflict(format!(
                    "Duplicate admission/conference fee in batch order for {member_name} (同一订单中重复为 {member_name} 勾选了会费)."
                )));
            }
            if let Some(existing_status) = active_conference_fee_status(&tx, entry.delegate_user_id)? {
                return Err(AppError::conflict(format!(
                    "Delegate {member_name} already has an active admission/conference fee order (status: {existing_status}) (代表 {member_name} 的会费已缴纳或有待确认订单，不可重复缴费)."
                )));
            }
            has_c = true;
            total += conf_fee;
            to_insert.push((
                entry.delegate_user_id,
                "conference_fee".to_string(),
                None,
                0,
                conf_fee,
            ));
        }
        if entry.hotel_nights > 0 {
            has_h = true;
            let amt = hotel_rate * (entry.hotel_nights as f64);
            total += amt;
            to_insert.push((
                entry.delegate_user_id,
                "hotel".to_string(),
                None,
                entry.hotel_nights,
                amt,
            ));
        }
        for sid in &entry.special_service_ids {
            if !seen_user_services.insert((entry.delegate_user_id, *sid)) {
                continue;
            }
            if let Some(existing_status) =
                active_special_service_status(&tx, entry.delegate_user_id, *sid)?
            {
                return Err(AppError::conflict(format!(
                    "Delegate {member_name} already has an active order for special service #{sid} (status: {existing_status}) (代表 {member_name} 已报名该特殊服务或存在待确认订单)."
                )));
            }
            has_s = true;
            let fee: f64 = tx.query_row(
                "SELECT fee FROM special_services WHERE id = ?1 AND is_active = 1",
                params![sid],
                |r| r.get(0),
            )?;
            total += fee;
            to_insert.push((
                entry.delegate_user_id,
                "special_service".to_string(),
                Some(*sid),
                0,
                fee,
            ));
        }
    }

    if to_insert.is_empty() {
        return Err(AppError::bad_request("No payable items selected"));
    }

    let mut code = String::from("T");
    if has_c {
        code.push('C');
    }
    if has_h {
        code.push('H');
    }
    if has_s {
        code.push('S');
    }
    let serial_no = generate_order_serial(&code, team_id, "team");
    let now = Utc::now().to_rfc3339();
    let payer_uid = if ctx.is_delegate() {
        Some(ctx.principal_id)
    } else {
        None
    };

    tx.execute(
        "INSERT INTO orders (serial_no, payer_user_id, team_id, total_amount, status, created_at)
         VALUES (?1, ?2, ?3, ?4, 'pending', ?5)",
        params![serial_no, payer_uid, team_id, total, now],
    )?;
    let order_id = tx.last_insert_rowid();

    for (uid, itype, sid, nights, amt) in &to_insert {
        tx.execute(
            "INSERT INTO order_items (order_id, delegate_user_id, item_type, service_id, nights, amount, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending')",
            params![order_id, uid, itype, sid, nights, amt],
        )?;
        if itype == "special_service" {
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
        &ctx.account_kind,
        Some(ctx.principal_id),
        &ctx.email,
        "Team.Pay",
        &format!("order:{order_id}"),
        &format!("team={team_id}, serial={serial_no}, total={total:.2}"),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "order_id": order_id,
        "serial_no": serial_no,
        "total_amount": total,
    })))
}

#[derive(Deserialize)]
pub struct TeamRefundReq {
    pub order_item_ids: Vec<i64>,
    pub method: String,
    pub alipay_account: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account: Option<String>,
}

/// Team.Refund (SRS 3.6)
pub async fn request_team_refund(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<TeamRefundReq>,
) -> AppResult<Json<Value>> {
    if req.order_item_ids.is_empty() {
        return Err(AppError::bad_request("Select at least one paid item"));
    }
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;
    let ratio = compute_refund_ratio(&conn)?;

    let team_name: String = conn.query_row(
        "SELECT name FROM teams WHERE id = ?1",
        params![team_id],
        |r| r.get(0),
    )?;

    let tx = conn.transaction()?;
    let mut orig_total = 0.0f64;
    let mut first_order_id = 0i64;
    let mut all_special = true;

    for item_id in &req.order_item_ids {
        let (oid, itype, amount, status): (i64, String, f64, String) = tx
            .query_row(
                "SELECT oi.order_id, oi.item_type, oi.amount, oi.status
                 FROM order_items oi
                 JOIN delegates d ON d.user_id = oi.delegate_user_id
                 WHERE oi.id = ?1 AND d.team_id = ?2",
                params![item_id, team_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|_| AppError::not_found(format!("Team order item #{item_id} not found")))?;
        if status != "paid" {
            return Err(AppError::bad_request("Only paid items can be refunded"));
        }
        if itype != "special_service" {
            all_special = false;
        }
        if first_order_id == 0 {
            first_order_id = oid;
        }
        orig_total += amount;
    }

    if req.method == "cash_onsite" && !all_special {
        return Err(AppError::bad_request(
            "On-site cash refund is only available for special services",
        ));
    }

    let refund_amount = (orig_total * ratio * 100.0).round() / 100.0;
    let refund_no = format!(
        "TRF-{}-{}",
        Utc::now().format("%Y%m%d%H%M%S"),
        rand::thread_rng().gen_range(1000..9999)
    );
    let now = Utc::now().to_rfc3339();

    tx.execute(
        "INSERT INTO refund_requests (
            refund_no, order_id, team_id, order_item_ids_json,
            original_amount, refund_ratio, refund_amount,
            method, alipay_account, bank_name, bank_account, status, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'pending', ?12)",
        params![
            refund_no,
            first_order_id,
            team_id,
            serde_json::to_string(&req.order_item_ids).unwrap(),
            orig_total,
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

    record_sms(
        &tx,
        "finance_team",
        &format!(
            "【团队退费申请】团队：{}，退款单号：{}，应退金额：¥{:.2}。",
            team_name, refund_no, refund_amount
        ),
        None,
        &ctx.email,
        "simulated",
    );
    log_audit(
        &tx,
        &ctx.account_kind,
        Some(ctx.principal_id),
        &ctx.email,
        "Team.Refund",
        &refund_no,
        &format!("team={team_id}, amount={refund_amount:.2}"),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "refund_no": refund_no,
        "refund_amount": refund_amount,
        "refund_ratio": ratio,
    })))
}

/// Team.TeamCtrl.DropReq (SRS 3.6)
pub async fn request_drop_members(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<MemberIdsReq>,
) -> AppResult<Json<Value>> {
    if req.delegate_user_ids.is_empty() {
        return Err(AppError::bad_request("Select at least one member"));
    }
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;
    let team_name: String = conn.query_row(
        "SELECT name FROM teams WHERE id = ?1",
        params![team_id],
        |r| r.get(0),
    )?;

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    let mut names = Vec::new();
    for uid in &req.delegate_user_ids {
        if let Ok(name) = tx.query_row(
            "SELECT name FROM delegates WHERE user_id = ?1 AND team_id = ?2",
            params![uid, team_id],
            |r| r.get::<_, String>(0),
        ) {
            names.push(name);
            tx.execute(
                "UPDATE delegates SET drop_requested = 1, drop_requested_at = ?1 WHERE user_id = ?2",
                params![now, uid],
            )?;
        }
    }

    record_sms(
        &tx,
        "delegate_control_team",
        &format!(
            "【团队退会申请】团队 {} 申请为代表 [{}] 办理退会，请组委处理。",
            team_name,
            names.join("、")
        ),
        None,
        &ctx.email,
        "simulated",
    );
    log_audit(
        &tx,
        &ctx.account_kind,
        Some(ctx.principal_id),
        &ctx.email,
        "Team.TeamCtrl.DropReq",
        &format!("team:{team_id}"),
        &names.join(","),
    );
    tx.commit()?;

    Ok(Json(json!({
        "ok": true,
        "message": "Drop request submitted to Organizing Committee."
    })))
}

#[derive(Deserialize)]
pub struct SpecialDropReq {
    pub delegate_user_ids: Vec<i64>,
    pub service_id: i64,
}

/// Team.TeamCtrl.SpecialDropReq (SRS 3.6)
pub async fn request_special_drop(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SpecialDropReq>,
) -> AppResult<Json<Value>> {
    if req.delegate_user_ids.is_empty() {
        return Err(AppError::bad_request("Select at least one member"));
    }
    let mut conn = state.db.lock().unwrap();
    let ctx = authenticate(&conn, &headers)?;
    let team_id = resolve_managed_team_id(&conn, &ctx)?;
    let team_name: String = conn.query_row(
        "SELECT name FROM teams WHERE id = ?1",
        params![team_id],
        |r| r.get(0),
    )?;
    let service_name: String = conn.query_row(
        "SELECT title_zh FROM special_services WHERE id = ?1",
        params![req.service_id],
        |r| r.get(0),
    )?;

    let tx = conn.transaction()?;
    let mut updated = 0usize;
    for uid in &req.delegate_user_ids {
        updated += tx.execute(
            "UPDATE special_service_enrollments SET status = 'drop_requested'
             WHERE delegate_user_id = ?1 AND service_id = ?2
               AND delegate_user_id IN (SELECT user_id FROM delegates WHERE team_id = ?3)",
            params![uid, req.service_id, team_id],
        )?;
    }
    record_sms(
        &tx,
        "delegate_control_team",
        &format!(
            "【特殊服务退出申请】团队 {} 申请 {} 位代表退出特殊服务「{}」。",
            team_name, updated, service_name
        ),
        None,
        &ctx.email,
        "simulated",
    );
    log_audit(
        &tx,
        &ctx.account_kind,
        Some(ctx.principal_id),
        &ctx.email,
        "Team.TeamCtrl.SpecialDropReq",
        &format!("service:{}", req.service_id),
        &format!("team={team_id}, count={updated}"),
    );
    tx.commit()?;

    Ok(Json(json!({ "ok": true, "updated": updated })))
}
