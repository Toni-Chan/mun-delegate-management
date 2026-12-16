use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::error::AppResult;
use crate::AppState;

pub async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "mun-delegate-management" }))
}

pub async fn get_conference_info(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let settings = conn.query_row(
        "SELECT title_zh, title_en, overview_zh, overview_en, guide_zh, guide_en,
                system_version, maintenance_notice,
                round1_deadline, round2_deadline, payment_deadline,
                full_refund_deadline, half_refund_deadline, conference_start, conference_end,
                bank_card_no, bank_name, bank_holder,
                alipay_qr_path, alipay_email, alipay_name,
                cash_address, cash_recipient, cash_postal_code,
                fee_normal, fee_internal, fee_leader, fee_observer, fee_faculty_advisor, fee_hotel_per_night,
                require_id_number, placard_template_path, badge_template_path
         FROM conference_settings WHERE id = 1",
        [],
        |r| {
            Ok(json!({
                "title_zh": r.get::<_, String>(0)?,
                "title_en": r.get::<_, String>(1)?,
                "overview_zh": r.get::<_, String>(2)?,
                "overview_en": r.get::<_, String>(3)?,
                "guide_zh": r.get::<_, String>(4)?,
                "guide_en": r.get::<_, String>(5)?,
                "system_version": r.get::<_, String>(6)?,
                "maintenance_notice": r.get::<_, String>(7)?,
                "require_id_number": r.get::<_, i64>(30)? == 1,
                "placard_template_path": r.get::<_, String>(31)?,
                "badge_template_path": r.get::<_, String>(32)?,
                "deadlines": {
                    "round1_deadline": r.get::<_, String>(8)?,
                    "round2_deadline": r.get::<_, String>(9)?,
                    "payment_deadline": r.get::<_, String>(10)?,
                    "full_refund_deadline": r.get::<_, String>(11)?,
                    "half_refund_deadline": r.get::<_, String>(12)?,
                    "conference_start": r.get::<_, String>(13)?,
                    "conference_end": r.get::<_, String>(14)?,
                },
                "payment_methods": {
                    "bank_card_no": r.get::<_, String>(15)?,
                    "bank_name": r.get::<_, String>(16)?,
                    "bank_holder": r.get::<_, String>(17)?,
                    "alipay_qr_path": r.get::<_, String>(18)?,
                    "alipay_email": r.get::<_, String>(19)?,
                    "alipay_name": r.get::<_, String>(20)?,
                    "cash_address": r.get::<_, String>(21)?,
                    "cash_recipient": r.get::<_, String>(22)?,
                    "cash_postal_code": r.get::<_, String>(23)?,
                },
                "fees": {
                    "normal": r.get::<_, f64>(24)?,
                    "internal": r.get::<_, f64>(25)?,
                    "leader": r.get::<_, f64>(26)?,
                    "observer": r.get::<_, f64>(27)?,
                    "faculty_advisor": r.get::<_, f64>(28)?,
                    "hotel_per_night": r.get::<_, f64>(29)?,
                }
            }))
        },
    )?;

    let mut stmt = conn.prepare(
        "SELECT id, name, topic1, topic2, delegation_count, exec_type, delegate_mode,
                delegates_per_delegation, round2_type, round1_prompt_path, round2_prompt_path,
                placard_template_path, badge_template_path
         FROM committees ORDER BY id ASC",
    )?;
    let committees: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "topic1": r.get::<_, String>(2)?,
                "topic2": r.get::<_, String>(3)?,
                "delegation_count": r.get::<_, i64>(4)?,
                "exec_type": r.get::<_, String>(5)?,
                "delegate_mode": r.get::<_, String>(6)?,
                "delegates_per_delegation": r.get::<_, i64>(7)?,
                "round2_type": r.get::<_, String>(8)?,
                "round1_prompt_path": r.get::<_, String>(9)?,
                "round2_prompt_path": r.get::<_, String>(10)?,
                "placard_template_path": r.get::<_, String>(11)?,
                "badge_template_path": r.get::<_, String>(12)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    let mut s_stmt = conn.prepare(
        "SELECT id, title_zh, title_en, fee, description_zh, description_en, media_url
         FROM special_services WHERE is_active = 1 ORDER BY id ASC",
    )?;
    let special_services: Vec<Value> = s_stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "title_zh": r.get::<_, String>(1)?,
                "title_en": r.get::<_, String>(2)?,
                "fee": r.get::<_, f64>(3)?,
                "description_zh": r.get::<_, String>(4)?,
                "description_en": r.get::<_, String>(5)?,
                "media_url": r.get::<_, String>(6)?,
            }))
        })?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({
        "conference": settings,
        "committees": committees,
        "special_services": special_services,
    })))
}

#[derive(Deserialize)]
pub struct SchoolQuery {
    pub q: Option<String>,
}

/// Autocomplete school names from existing registered delegates (SRS 3.1)
pub async fn search_schools(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SchoolQuery>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock().unwrap();
    let pattern = format!("%{}%", query.q.unwrap_or_default().trim());
    let mut stmt = conn.prepare(
        "SELECT DISTINCT school FROM delegates WHERE school LIKE ?1 ORDER BY school ASC LIMIT 20",
    )?;
    let schools: Vec<String> = stmt
        .query_map([pattern], |r| r.get(0))?
        .collect::<Result<_, _>>()?;

    Ok(Json(json!({ "schools": schools })))
}
