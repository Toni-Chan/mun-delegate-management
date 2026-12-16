use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;
use uuid::Uuid;

use mun_delegate_management::config::AppConfig;
use mun_delegate_management::db::init_database;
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
        };
        let conn = init_database(&db_path, true).unwrap();
        let state = Arc::new(AppState {
            db: Mutex::new(conn),
            config,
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
        "id_card": "110101200401019999",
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
    assert_eq!(zhang_for_adm["id_card"], "110101200401019999");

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
                "id_card": "110108200405051234",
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
