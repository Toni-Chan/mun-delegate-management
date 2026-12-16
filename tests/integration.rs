use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;
use uuid::Uuid;

use mun_delegate_management::config::AppConfig;
use mun_delegate_management::crypto::{RateLimiter, SensitiveDataCipher};
use mun_delegate_management::db::init_database;
use mun_delegate_management::print_gen::{
    default_badge_zones, default_placard_zones, encode_psd_template, load_template_from_bytes,
    render_default_badge_base, render_default_placard_base,
};
use mun_delegate_management::{build_router, AppState};

struct TestApp {
    router: axum::Router,
    temp_dir: PathBuf,
}

impl TestApp {
    fn new() -> Self {
        let temp_dir = std::env::temp_dir().join(format!("mun-test-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("test.db");
        let upload_dir = temp_dir.join("uploads");
        std::fs::create_dir_all(&upload_dir).unwrap();

        let config = AppConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            database_path: db_path.clone(),
            upload_dir,
            base_url: "http://localhost:8080".to_string(),
            sms_253_api_url: "https://example.invalid".to_string(),
            sms_253_account: String::new(),
            sms_253_password: String::new(),
            seed_demo_data: true,
            id_card_encryption_key: None,
            font_path: None,
        };
        let cipher = SensitiveDataCipher::from_env_or_keyfile(None, &db_path).unwrap();
        let conn = init_database(&db_path, true, &cipher).unwrap();
        let state = Arc::new(AppState {
            db: Mutex::new(conn),
            config,
            cipher,
            rate_limiter: RateLimiter::new(900, 100),
        });
        Self {
            router: build_router(state),
            temp_dir,
        }
    }

    async fn json_req(
        &self,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(tok) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {tok}"));
        }
        let req = if let Some(b) = body {
            builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(b.to_string()))
                .unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let val: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes) }));
        (status, val)
    }

    async fn raw_req(&self, method: Method, uri: &str, token: Option<&str>) -> (StatusCode, Vec<u8>) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(tok) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {tok}"));
        }
        let req = builder.body(Body::empty()).unwrap();
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes().to_vec();
        (status, bytes)
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp_dir);
    }
}

#[tokio::test]
async fn full_delegate_academic_payment_rbac_workflow() {
    let app = TestApp::new();

    // 1. Public health & conference info
    let (st, health) = app.json_req(Method::GET, "/api/health", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(health["status"], "ok");

    let (st, conf) = app.json_req(Method::GET, "/api/conference", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(conf["committees"].as_array().unwrap().len() >= 4);
    let unsc_id = conf["committees"][0]["id"].as_i64().unwrap();
    let special_id = conf["special_services"][0]["id"].as_i64().unwrap();

    // 2. Register a new delegate + verify duplicate ID card rejection (IN-2)
    let reg_payload = json!({
        "name": "张明",
        "gender": "男",
        "school": "清华大学",
        "participation_mode": "individual",
        "phone": "13900139001",
        "id_type": "china_id",
        "id_card": "110101200401019997",
        "email": "zhang.ming@tsinghua.edu.cn",
        "password": "Password123!",
        "delegate_type": "normal",
        "first_choice_committee_id": unsc_id
    });
    let (st, reg_res) = app
        .json_req(Method::POST, "/api/auth/register", None, Some(reg_payload.clone()))
        .await;
    assert_eq!(st, StatusCode::OK);
    let new_uid = reg_res["user_id"].as_i64().unwrap();
    let verify_code = reg_res["verification_code_demo"].as_str().unwrap();

    // Duplicate ID card must fail with 409 Conflict
    let mut dup_payload = reg_payload.clone();
    dup_payload["email"] = json!("other@tsinghua.edu.cn");
    let (st, _) = app
        .json_req(Method::POST, "/api/auth/register", None, Some(dup_payload))
        .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // Verify email
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/auth/verify-email",
            None,
            Some(json!({ "email": "zhang.ming@tsinghua.edu.cn", "code": verify_code })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // 3. Login as newly registered delegate
    let (st, login_res) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({
                "email": "zhang.ming@tsinghua.edu.cn",
                "password": "Password123!",
                "portal": "delegate"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let del_tok = login_res["token"].as_str().unwrap().to_string();

    // Submit Round 1
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/round1",
            Some(&del_tok),
            Some(json!({ "file_url": "/api/uploads/round1/demo.pdf" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // 4. Login as Finance -> verify ID card is MASKED (SRS 5.4.7 SE-1)
    let (st, fin_login) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "finance@zjumun.org", "password": "Admin123!", "portal": "management" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let fin_tok = fin_login["token"].as_str().unwrap().to_string();

    let (st, fin_dels) = app
        .json_req(Method::GET, "/api/mgmt/delegates", Some(&fin_tok), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    let zhang_for_fin = fin_dels["delegates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["user_id"] == new_uid)
        .unwrap();
    assert!(zhang_for_fin["id_card"].as_str().unwrap().contains('*'));

    // Finance must NOT have permission to drop delegates or edit conference
    let (st, _) = app
        .json_req(
            Method::POST,
            &format!("/api/mgmt/delegates/{new_uid}/drop"),
            Some(&fin_tok),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 5. Login as Admin -> ID card is visible unmasked, allocate committee to UNSC
    let (st, adm_login) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "admin@zjumun.org", "password": "Admin123!", "portal": "management" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let adm_tok = adm_login["token"].as_str().unwrap().to_string();

    let (st, adm_dels) = app
        .json_req(Method::GET, "/api/mgmt/delegates", Some(&adm_tok), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    let zhang_for_adm = adm_dels["delegates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["user_id"] == new_uid)
        .unwrap();
    // Bulk list is always masked by default; Admin reveals on demand with audit trail
    assert!(zhang_for_adm["id_card"].as_str().unwrap().contains('*'));
    assert_eq!(zhang_for_adm["can_reveal_id_card"], true);

    let (st, rev_res) = app
        .json_req(
            Method::POST,
            &format!("/api/mgmt/delegates/{new_uid}/reveal-id-card"),
            Some(&adm_tok),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rev_res["id_card"], "110101200401019997");

    let (st, _) = app
        .json_req(
            Method::POST,
            &format!("/api/mgmt/delegates/{new_uid}/allocate-committee"),
            Some(&adm_tok),
            Some(json!({ "committee_id": unsc_id, "review": "Strong position paper" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // 6. Delegate books Round 2 interview: invalid non-15-min slot must fail, valid 15-min slot succeeds
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/interview",
            Some(&del_tok),
            Some(json!({ "slots": [{ "start_time": "2027-01-10T10:07", "end_time": "2027-01-10T10:30" }] })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/interview",
            Some(&del_tok),
            Some(json!({
                "slots": [
                    { "start_time": "2027-01-10T10:00", "end_time": "2027-01-10T10:30" },
                    { "start_time": "2027-01-10T14:15", "end_time": "2027-01-10T14:45" }
                ]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // 7. UNSC Dais assigns a seat, and trying to assign the SAME seat to another delegate fails (IN-1)
    let (st, dais_login) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "dais.unsc@zjumun.org", "password": "Admin123!", "portal": "management" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let dais_tok = dais_login["token"].as_str().unwrap().to_string();

    let (st, seats_res) = app
        .json_req(
            Method::GET,
            &format!("/api/mgmt/committees/{unsc_id}/seats"),
            Some(&dais_tok),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let first_seat_id = seats_res["seats"][0]["id"].as_i64().unwrap();

    let (st, _) = app
        .json_req(
            Method::POST,
            &format!("/api/mgmt/delegates/{new_uid}/allocate-seat"),
            Some(&dais_tok),
            Some(json!({ "seat_id": first_seat_id, "review": "Excellent interview" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // Find seeded UNSC delegate (chen.yu@fudan.edu.cn) and attempt duplicate seat -> 409 Conflict!
    let chen_uid = adm_dels["delegates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["email"] == "chen.yu@fudan.edu.cn")
        .unwrap()["user_id"]
        .as_i64()
        .unwrap();

    let (st, _) = app
        .json_req(
            Method::POST,
            &format!("/api/mgmt/delegates/{chen_uid}/allocate-seat"),
            Some(&dais_tok),
            Some(json!({ "seat_id": first_seat_id, "review": "Duplicate seat attempt" })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // Assign chen.yu as Observer -> automatically converts delegate_type to observer
    let (st, obs_res) = app
        .json_req(
            Method::POST,
            &format!("/api/mgmt/delegates/{chen_uid}/allocate-seat"),
            Some(&dais_tok),
            Some(json!({ "assign_as_observer": true, "review": "Observer placement" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(obs_res["converted_to_observer"], true);

    // 8. Payment order -> Finance verifies -> Delegate requests refund -> Finance confirms refund
    let (st, ord_res) = app
        .json_req(
            Method::POST,
            "/api/delegate/orders",
            Some(&del_tok),
            Some(json!({
                "pay_conference_fee": true,
                "hotel_nights": 2,
                "special_service_ids": [special_id]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let order_id = ord_res["order_id"].as_i64().unwrap();
    assert!(ord_res["total_amount"].as_f64().unwrap() > 0.0);

    let (st, _) = app
        .json_req(
            Method::POST,
            &format!("/api/mgmt/orders/{order_id}/verify"),
            Some(&fin_tok),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // Delegate dashboard should show enrolled special service & paid items
    let (st, dash) = app
        .json_req(Method::GET, "/api/delegate/dashboard", Some(&del_tok), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(dash["special_enrollments"][0]["status"], "enrolled");
    let conf_item_id = dash["order_items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["item_type"] == "conference_fee")
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    // On-site cash refund for conference_fee must fail (SRS 3.4: cash only for special services)
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/refunds",
            Some(&del_tok),
            Some(json!({ "order_item_ids": [conf_item_id], "method": "cash_onsite" })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Alipay refund succeeds at 100% (before full refund deadline)
    let (st, ref_res) = app
        .json_req(
            Method::POST,
            "/api/delegate/refunds",
            Some(&del_tok),
            Some(json!({
                "order_item_ids": [conf_item_id],
                "method": "alipay",
                "alipay_account": "zhang@alipay.com"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ref_res["refund_ratio"], 1.0);

    // 9. Admin Excel export, Force-Login, Audit Logs, and SQLite Backup
    let (st, xlsx_bytes) = app
        .raw_req(Method::GET, "/api/mgmt/delegates/export", Some(&adm_tok))
        .await;
    assert_eq!(st, StatusCode::OK);
    // XLSX is a ZIP archive starting with 'PK'
    assert_eq!(&xlsx_bytes[0..2], b"PK");

    let (st, fl_res) = app
        .json_req(
            Method::POST,
            "/api/admin/force-login",
            Some(&adm_tok),
            Some(json!({ "email": "zhang.ming@tsinghua.edu.cn" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let imp_tok = fl_res["token"].as_str().unwrap();
    let (st, imp_me) = app.json_req(Method::GET, "/api/auth/me", Some(imp_tok), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(imp_me["email"], "zhang.ming@tsinghua.edu.cn");
    assert!(imp_me["impersonated_by_user_id"].as_i64().is_some());

    let (st, logs_res) = app
        .json_req(Method::GET, "/api/admin/audit-logs", Some(&adm_tok), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(!logs_res["logs"].as_array().unwrap().is_empty());

    let (st, backup_bytes) = app
        .raw_req(Method::GET, "/api/admin/backup", Some(&adm_tok))
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(&backup_bytes[0..15], b"SQLite format 3");
}

#[tokio::test]
async fn team_leader_and_committee_seat_generation_workflow() {
    let app = TestApp::new();

    // 1. Register a brand-new team with 4-digit join code
    let (st, treg) = app
        .json_req(
            Method::POST,
            "/api/auth/team/register",
            None,
            Some(json!({
                "name": "北京大学代表团",
                "public_email": "pku.team@pku.edu.cn",
                "password": "TeamPass123!",
                "join_code": "1898"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(treg["join_code"], "1898");

    // 2. Register a delegate using that 4-digit join code
    let (st, dreg) = app
        .json_req(
            Method::POST,
            "/api/auth/register",
            None,
            Some(json!({
                "name": "李华",
                "gender": "女",
                "school": "北京大学",
                "participation_mode": "team",
                "team_join_code": "1898",
                "phone": "13700137001",
                "id_type": "china_id",
                "id_card": "110108200405051235",
                "email": "li.hua@pku.edu.cn",
                "password": "Password123!",
                "delegate_type": "normal"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let li_uid = dreg["user_id"].as_i64().unwrap();

    // 3. Login as Team -> needs_leader should be true -> assign Li Hua as initial leader
    let (st, tlogin) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({
                "email": "pku.team@pku.edu.cn",
                "password": "TeamPass123!",
                "portal": "team"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(tlogin["needs_leader"], true);
    let ttok = tlogin["token"].as_str().unwrap().to_string();

    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/team/assign-leader",
            Some(&ttok),
            Some(json!({ "delegate_user_id": li_uid })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // 4. Create combined team order & verify team dashboard
    let (st, tord) = app
        .json_req(
            Method::POST,
            "/api/team/orders",
            Some(&ttok),
            Some(json!({
                "items": [{
                    "delegate_user_id": li_uid,
                    "pay_conference_fee": true,
                    "hotel_nights": 1,
                    "special_service_ids": []
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(tord["serial_no"].as_str().unwrap().starts_with("TCH-"));

    // 5. Admin creates an MPC committee with 2 agencies x 3 journalists -> 2 * (1 chief + 3 journalists) = 8 seats
    let (st, adm_login) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "admin@zjumun.org", "password": "Admin123!", "portal": "management" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let adm_tok = adm_login["token"].as_str().unwrap();

    let (st, cres) = app
        .json_req(
            Method::POST,
            "/api/admin/committees",
            Some(adm_tok),
            Some(json!({
                "name": "Test MPC",
                "topic1": "Global Reporting",
                "delegation_count": 2,
                "exec_type": "mpc",
                "delegate_mode": "mpc",
                "delegates_per_delegation": 3,
                "round2_type": "none",
                "delegations": ["BBC", "CNN"]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(cres["seats_created"], 8);
}

#[tokio::test]
async fn admission_fee_cannot_be_paid_twice_but_extra_events_and_post_refund_repay_work() {
    let app = TestApp::new();

    // Fetch conference special services
    let (_, conf) = app.json_req(Method::GET, "/api/conference", None, None).await;
    let sp1_id = conf["special_services"][0]["id"].as_i64().unwrap();
    let sp2_id = conf["special_services"][1]["id"].as_i64().unwrap();

    // Login as seeded delegate (lin.wei@zju.edu.cn — also team leader of ZJU delegation)
    let (st, dlogin) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "lin.wei@zju.edu.cn", "password": "Delegate123!", "portal": "delegate" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let del_tok = dlogin["token"].as_str().unwrap().to_string();
    let lin_uid = dlogin["user_id"].as_i64().unwrap();

    // Initially can_pay_conference_fee == true
    let (_, dash0) = app.json_req(Method::GET, "/api/delegate/dashboard", Some(&del_tok), None).await;
    assert_eq!(dash0["my_fees"]["can_pay_conference_fee"], true);
    assert_eq!(dash0["my_fees"]["conference_fee_status"], "none");

    // 1. First order: pay conference fee + special service #1
    let (st, ord1) = app
        .json_req(
            Method::POST,
            "/api/delegate/orders",
            Some(&del_tok),
            Some(json!({ "pay_conference_fee": true, "hotel_nights": 0, "special_service_ids": [sp1_id] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let order1_id = ord1["order_id"].as_i64().unwrap();

    // Dashboard now reflects pending conference fee (can_pay_conference_fee == false)
    let (_, dash1) = app.json_req(Method::GET, "/api/delegate/dashboard", Some(&del_tok), None).await;
    assert_eq!(dash1["my_fees"]["can_pay_conference_fee"], false);
    assert_eq!(dash1["my_fees"]["conference_fee_status"], "pending");

    // 2. Trying to pay conference fee again (while pending) MUST fail with 409 Conflict
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/orders",
            Some(&del_tok),
            Some(json!({ "pay_conference_fee": true, "hotel_nights": 0, "special_service_ids": [sp2_id] })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // 3. Paying ONLY for extra special service #2 (without conference fee) SUCCEEDS
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/orders",
            Some(&del_tok),
            Some(json!({ "pay_conference_fee": false, "hotel_nights": 0, "special_service_ids": [sp2_id] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // Paying for special service #2 a second time MUST fail with 409 Conflict
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/orders",
            Some(&del_tok),
            Some(json!({ "pay_conference_fee": false, "hotel_nights": 0, "special_service_ids": [sp2_id] })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // 4. Finance verifies order 1 -> conference fee becomes "paid"
    let (_, fin_login) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "finance@zjumun.org", "password": "Admin123!", "portal": "management" })),
        )
        .await;
    let fin_tok = fin_login["token"].as_str().unwrap().to_string();

    let (st, _) = app
        .json_req(Method::POST, &format!("/api/mgmt/orders/{order1_id}/verify"), Some(&fin_tok), None)
        .await;
    assert_eq!(st, StatusCode::OK);

    // Team batch order trying to charge conference_fee again for lin.wei MUST fail with 409 Conflict
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/team/orders",
            Some(&del_tok),
            Some(json!({
                "items": [{
                    "delegate_user_id": lin_uid,
                    "pay_conference_fee": true,
                    "hotel_nights": 1,
                    "special_service_ids": []
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // Team batch order charging ONLY hotel nights for lin.wei SUCCEEDS
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/team/orders",
            Some(&del_tok),
            Some(json!({
                "items": [{
                    "delegate_user_id": lin_uid,
                    "pay_conference_fee": false,
                    "hotel_nights": 1,
                    "special_service_ids": []
                }]
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // 5. After conference fee is refunded and confirmed by Finance, delegate CAN pay it again
    let (_, dash2) = app.json_req(Method::GET, "/api/delegate/dashboard", Some(&del_tok), None).await;
    let conf_item_id = dash2["order_items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["item_type"] == "conference_fee")
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/refunds",
            Some(&del_tok),
            Some(json!({
                "order_item_ids": [conf_item_id],
                "method": "alipay",
                "alipay_account": "lin@alipay.com"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    let (_, pays) = app.json_req(Method::GET, "/api/mgmt/payments", Some(&fin_tok), None).await;
    let refund_id = pays["refunds"][0]["id"].as_i64().unwrap();
    let (st, _) = app
        .json_req(Method::POST, &format!("/api/mgmt/refunds/{refund_id}/verify"), Some(&fin_tok), None)
        .await;
    assert_eq!(st, StatusCode::OK);

    // Now conference fee can be paid again!
    let (_, dash3) = app.json_req(Method::GET, "/api/delegate/dashboard", Some(&del_tok), None).await;
    assert_eq!(dash3["my_fees"]["can_pay_conference_fee"], true);
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/orders",
            Some(&del_tok),
            Some(json!({ "pay_conference_fee": true, "hotel_nights": 0, "special_service_ids": [] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
}

#[tokio::test]
async fn security_rbac_admin_reset_id_modes_and_psd_print_workflows() {
    let app = TestApp::new();

    // Login as Dais, Super Team, Admin, and Internal Delegate
    let (_, dais_l) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "dais.unsc@zjumun.org", "password": "Admin123!", "portal": "management" })),
        )
        .await;
    let dais_tok = dais_l["token"].as_str().unwrap().to_string();

    let (_, super_l) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "super@zjumun.org", "password": "Admin123!", "portal": "management" })),
        )
        .await;
    let super_tok = super_l["token"].as_str().unwrap().to_string();

    let (_, adm_l) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "admin@zjumun.org", "password": "Admin123!", "portal": "management" })),
        )
        .await;
    let adm_tok = adm_l["token"].as_str().unwrap().to_string();
    let adm_uid = adm_l["user_id"].as_i64().unwrap();

    let (_, conf_res) = app.json_req(Method::GET, "/api/conference", None, None).await;
    let unsc_id = conf_res["committees"][0]["id"].as_i64().unwrap();
    let disec_id = conf_res["committees"][1]["id"].as_i64().unwrap();

    // Item 1: Dais CANNOT edit Conference Basic Information (403); Super Team CAN (200)
    let update_conf_payload = json!({
        "title_zh": "浙大模联",
        "title_en": "ZJUMUN",
        "overview_zh": "概述",
        "overview_en": "Overview",
        "guide_zh": "指引",
        "guide_en": "Guide",
        "round1_deadline": "2027-02-01T23:59",
        "round2_deadline": "2027-02-15T23:59",
        "payment_deadline": "2027-02-20T23:59",
        "full_refund_deadline": "2027-02-18T23:59",
        "half_refund_deadline": "2027-02-25T23:59",
        "conference_start": "2027-03-01T09:00",
        "conference_end": "2027-03-03T18:00",
        "bank_card_no": "1234",
        "bank_name": "Bank",
        "bank_holder": "Holder",
        "alipay_qr_path": "",
        "alipay_email": "a@b.com",
        "alipay_name": "Name",
        "cash_address": "Addr",
        "cash_recipient": "Rec",
        "cash_postal_code": "310000",
        "fee_normal": 300.0,
        "fee_internal": 150.0,
        "fee_leader": 300.0,
        "fee_observer": 180.0,
        "fee_faculty_advisor": 100.0,
        "fee_hotel_per_night": 200.0,
        "require_id_number": true
    });
    let (st, _) = app
        .json_req(Method::PUT, "/api/admin/conference", Some(&dais_tok), Some(update_conf_payload.clone()))
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let (st, _) = app
        .json_req(Method::PUT, "/api/admin/conference", Some(&super_tok), Some(update_conf_payload.clone()))
        .await;
    assert_eq!(st, StatusCode::OK);

    // Item 6: Dais can view/edit delegates (without revealing National ID), edit own committee & add/remove seats
    let (_, dais_me) = app.json_req(Method::GET, "/api/auth/me", Some(&dais_tok), None).await;
    let dperms: Vec<&str> = dais_me["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(dperms.contains(&"view_delegates"));
    assert!(dperms.contains(&"edit_delegates"));
    assert!(dperms.contains(&"edit_committee"));
    assert!(!dperms.contains(&"edit_conference"));

    let (st, seat_add) = app
        .json_req(
            Method::POST,
            &format!("/api/admin/committees/{unsc_id}/seats"),
            Some(&dais_tok),
            Some(json!({ "delegation_name": "荷兰", "seat_label": "荷兰 (Netherlands)", "role_type": "delegate" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let added_seat_id = seat_add["seat_id"].as_i64().unwrap();

    // Dais cannot edit another committee (DISEC)
    let (st, _) = app
        .json_req(
            Method::POST,
            &format!("/api/admin/committees/{disec_id}/seats"),
            Some(&dais_tok),
            Some(json!({ "delegation_name": "挪威" })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Dais can remove position in own committee
    let (st, _) = app
        .json_req(
            Method::DELETE,
            &format!("/api/admin/committees/{unsc_id}/seats/{added_seat_id}"),
            Some(&dais_tok),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // Item 4: Logged-in internal delegate uploads identity proof
    let (_, lin_l) = app
        .json_req(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "lin.wei@zju.edu.cn", "password": "Delegate123!", "portal": "delegate" })),
        )
        .await;
    let lin_tok = lin_l["token"].as_str().unwrap().to_string();
    let lin_uid = lin_l["user_id"].as_i64().unwrap();

    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/delegate/identity-proof",
            Some(&lin_tok),
            Some(json!({
                "proof_type": "internal",
                "photo_url": "/api/uploads/student_ids/demo.png",
                "college": "计算机学院",
                "student_no": "3220109999",
                "enrollment_year": "2022"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // Dais cannot reveal National ID (403)
    let (st, _) = app
        .json_req(
            Method::POST,
            &format!("/api/mgmt/delegates/{lin_uid}/reveal-id-card"),
            Some(&dais_tok),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Item 5: Chinese ID checksum auto-verification, Passport acceptance, and require_id_number toggle
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/auth/register",
            None,
            Some(json!({
                "name": "Bad ID",
                "gender": "男",
                "school": "Test U",
                "participation_mode": "individual",
                "phone": "13900001111",
                "id_type": "china_id",
                "id_card": "110101200401019999", // Wrong check digit (should be 7)
                "email": "badid@test.edu",
                "password": "Password123!",
                "delegate_type": "normal"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Passport accepted
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/auth/register",
            None,
            Some(json!({
                "name": "Alice Intl",
                "gender": "女",
                "school": "Oxford University",
                "participation_mode": "individual",
                "phone": "+447700900123",
                "id_type": "passport",
                "id_card": "GB1234567",
                "email": "alice@ox.ac.uk",
                "password": "Password123!",
                "delegate_type": "normal"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    // Toggle require_id_number = false -> registering two delegates without ID succeeds
    let mut no_id_conf = update_conf_payload.clone();
    no_id_conf["require_id_number"] = json!(false);
    let (st, _) = app
        .json_req(Method::PUT, "/api/admin/conference", Some(&adm_tok), Some(no_id_conf))
        .await;
    assert_eq!(st, StatusCode::OK);

    for idx in 1..=2 {
        let (st, _) = app
            .json_req(
                Method::POST,
                "/api/auth/register",
                None,
                Some(json!({
                    "name": format!("Intl Delegate {idx}"),
                    "gender": "男",
                    "school": "Global High",
                    "participation_mode": "individual",
                    "phone": format!("1391111000{idx}"),
                    "email": format!("intl{idx}@global.edu"),
                    "password": "Password123!",
                    "delegate_type": "normal"
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
    }

    // Item 7: Default PSD templates round-trip through PSD parser, plus PDF/PNG placards, badges, and CSVs
    let placard_psd = encode_psd_template(&render_default_placard_base(), &default_placard_zones());
    let parsed_p = load_template_from_bytes("default.psd", &placard_psd, true).unwrap();
    assert!(parsed_p.zones.iter().any(|z| z.key == "COUNTRY"));
    assert!(parsed_p.zones.iter().any(|z| z.key == "COUNTRY_BACK" && z.rotated_180));

    let badge_psd = encode_psd_template(&render_default_badge_base(), &default_badge_zones());
    let parsed_b = load_template_from_bytes("badge.psd", &badge_psd, false).unwrap();
    assert!(parsed_b.zones.iter().any(|z| z.key == "NAME"));
    assert!(parsed_b.zones.iter().any(|z| z.key == "SEAT"));

    let (st, psd_dl) = app
        .raw_req(Method::GET, "/api/print/templates/default/placard", None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(&psd_dl[0..4], b"8BPS");

    let (st, pdf_placards) = app
        .raw_req(
            Method::GET,
            &format!("/api/print/placards?format=pdf&committee_id={unsc_id}"),
            Some(&dais_tok),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(&pdf_placards[0..5], b"%PDF-");

    let (st, zip_badges) = app
        .raw_req(Method::GET, "/api/print/badges?format=png", Some(&adm_tok))
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(&zip_badges[0..2], b"PK");

    let (st, preview_png) = app
        .raw_req(Method::GET, "/api/print/placards?format=preview_png", Some(&adm_tok))
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(&preview_png[0..4], b"\x89PNG");

    let (st, del_csv) = app
        .raw_req(Method::GET, "/api/mgmt/export/delegates.csv", Some(&adm_tok))
        .await;
    assert_eq!(st, StatusCode::OK);
    let del_csv_text = String::from_utf8_lossy(&del_csv);
    assert!(del_csv_text.contains("reg_no,name,gender"));
    // Default CSV never leaks National IDs / Passports
    assert!(!del_csv_text.contains("GB1234567"));
    assert!(!del_csv_text.contains("310110200308190013"));

    // Dais downloading their own committee's delegate CSV gets their committee without any ID leak
    let (st, dais_csv) = app
        .raw_req(Method::GET, "/api/mgmt/export/delegates.csv", Some(&dais_tok))
        .await;
    assert_eq!(st, StatusCode::OK);
    let dais_csv_text = String::from_utf8_lossy(&dais_csv);
    assert!(dais_csv_text.contains("陈宇"));
    assert!(!dais_csv_text.contains("310110200308190013"));
    assert!(!dais_csv_text.contains("id_number"));

    // Dais attempting unmasked hotel export MUST be rejected (403 Forbidden)
    let (st, _) = app
        .raw_req(
            Method::GET,
            "/api/mgmt/delegates/export?include_full_id=true",
            Some(&dais_tok),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = app
        .raw_req(
            Method::GET,
            "/api/mgmt/export/delegates.csv?include_full_id=true",
            Some(&dais_tok),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Admin exporting hotel check-in Excel & CSV with include_full_id=true SUCCEEDS with decrypted IDs
    let (st, hotel_xlsx) = app
        .raw_req(
            Method::GET,
            "/api/mgmt/delegates/export?include_full_id=true",
            Some(&adm_tok),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(&hotel_xlsx[0..2], b"PK");

    let (st, hotel_csv) = app
        .raw_req(
            Method::GET,
            "/api/mgmt/export/delegates.csv?include_full_id=true",
            Some(&adm_tok),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let hotel_csv_text = String::from_utf8_lossy(&hotel_csv);
    assert!(hotel_csv_text.contains("id_type,id_number,hotel_nights"));
    assert!(hotel_csv_text.contains("GB1234567"));
    assert!(hotel_csv_text.contains("310110200308190013"));

    let (st, country_csv) = app
        .raw_req(
            Method::GET,
            &format!("/api/mgmt/export/countries.csv?committee_id={unsc_id}"),
            Some(&dais_tok),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(String::from_utf8_lossy(&country_csv).contains("voting_rights"));

    // Item 2: Admin account CANNOT be deactivated (403)
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/admin/accounts/deactivate",
            Some(&adm_tok),
            Some(json!({ "user_ids": [adm_uid] })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Item 3: Batch deactivate non-admin accounts works while preserving admin
    let (st, batch_res) = app
        .json_req(
            Method::POST,
            "/api/admin/accounts/batch-deactivate",
            Some(&adm_tok),
            Some(json!({ "scope": "all_non_admin" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(batch_res["deactivated"].as_u64().unwrap() >= 5);

    // Item 3: System Reset leaves exemplary info & ONLY the admin account
    let (st, _) = app
        .json_req(
            Method::POST,
            "/api/admin/reset-system",
            Some(&adm_tok),
            Some(json!({ "confirm": "RESET" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    let (st, after_accs) = app
        .json_req(Method::GET, "/api/admin/accounts", Some(&adm_tok), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(after_accs["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(after_accs["accounts"][0]["mgmt_role"], "admin");

    let (st, after_conf) = app.json_req(Method::GET, "/api/conference", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(after_conf["committees"].as_array().unwrap().len(), 0);
    assert!(after_conf["conference"]["title_en"].as_str().unwrap().contains("Exemplary"));
}
