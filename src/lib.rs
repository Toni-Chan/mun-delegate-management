#![recursion_limit = "256"]

pub mod auth;
pub mod config;
pub mod crypto;
pub mod db;
pub mod error;
pub mod excel;
pub mod notifications;
pub mod print_gen;
pub mod routes;

use axum::extract::{DefaultBodyLimit, Request};
use axum::http::{header, HeaderValue};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use axum::Router;
use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::config::AppConfig;
use crate::crypto::{RateLimiter, SensitiveDataCipher};

pub struct AppState {
    pub db: Mutex<Connection>,
    pub config: AppConfig,
    pub cipher: SensitiveDataCipher,
    pub rate_limiter: RateLimiter,
}

async fn security_headers_middleware(req: Request, next: Next) -> Response {
    let is_api = req.uri().path().starts_with("/api/");
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // SAMEORIGIN enables same-origin split-screen grading PDF iframes while blocking third-party clickjacking
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if is_api {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store, private"),
        );
    }
    resp
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let api = Router::new()
        // Public endpoints
        .route("/health", get(routes::public::health))
        .route("/conference", get(routes::public::get_conference_info))
        .route("/schools", get(routes::public::search_schools))
        // Uploads (5MB per file, PE-4)
        .route("/uploads/{category}", post(routes::uploads::upload_file))
        .route(
            "/uploads/{category}/{filename}",
            get(routes::uploads::serve_upload),
        )
        // Auth (3.1 & 3.6)
        .route("/auth/register", post(routes::auth::register_delegate))
        .route("/auth/verify-email", post(routes::auth::verify_delegate_email))
        .route("/auth/team/register", post(routes::auth::register_team))
        .route("/auth/login", post(routes::auth::login))
        .route("/auth/logout", post(routes::auth::logout))
        .route("/auth/me", get(routes::auth::me))
        .route(
            "/auth/password-reset/request",
            post(routes::auth::request_password_reset),
        )
        .route(
            "/auth/password-reset/confirm",
            post(routes::auth::confirm_password_reset),
        )
        .route(
            "/auth/exit-impersonation",
            post(routes::auth::exit_impersonation),
        )
        // Delegate Portal (3.3 & 3.4)
        .route("/delegate/dashboard", get(routes::delegate::get_dashboard))
        .route(
            "/delegate/email-change",
            post(routes::delegate::request_email_change),
        )
        .route(
            "/delegate/identity-proof",
            post(routes::delegate::upload_identity_proof),
        )
        .route("/delegate/round1", post(routes::delegate::submit_round1))
        .route("/delegate/round2", post(routes::delegate::submit_round2))
        .route(
            "/delegate/interview",
            post(routes::delegate::book_interview),
        )
        .route("/delegate/orders", post(routes::delegate::create_order))
        .route("/delegate/refunds", post(routes::delegate::request_refund))
        // Team Leader Portal (3.6)
        .route("/team/dashboard", get(routes::team::get_team_dashboard))
        .route(
            "/team/search-delegates",
            get(routes::team::search_delegates),
        )
        .route(
            "/team/assign-leader",
            post(routes::team::assign_initial_leader),
        )
        .route("/team/info", put(routes::team::update_team_info))
        .route("/team/members/add", post(routes::team::add_members))
        .route("/team/members/remove", post(routes::team::remove_members))
        .route(
            "/team/transfer-leader",
            post(routes::team::transfer_leader),
        )
        .route("/team/orders", post(routes::team::create_team_order))
        .route("/team/refunds", post(routes::team::request_team_refund))
        .route(
            "/team/drop-request",
            post(routes::team::request_drop_members),
        )
        .route(
            "/team/special-drop-request",
            post(routes::team::request_special_drop),
        )
        // Management & Academic Portal (3.2 & 3.3)
        .route("/mgmt/dashboard", get(routes::management::get_dashboard))
        .route("/mgmt/delegates", get(routes::management::list_delegates))
        .route(
            "/mgmt/delegates/export",
            get(routes::management::export_delegates_xlsx),
        )
        .route(
            "/mgmt/export/delegates.csv",
            get(routes::management::export_delegates_csv),
        )
        .route(
            "/mgmt/export/countries.csv",
            get(routes::management::export_countries_csv),
        )
        .route(
            "/mgmt/delegates/{user_id}",
            put(routes::management::update_delegate_details),
        )
        .route(
            "/mgmt/delegates/{user_id}/reveal-id-card",
            post(routes::management::reveal_delegate_id_card),
        )
        .route(
            "/mgmt/delegates/{user_id}/drop",
            post(routes::management::drop_delegate),
        )
        .route(
            "/mgmt/delegates/{user_id}/restore",
            post(routes::management::restore_delegate),
        )
        .route(
            "/mgmt/delegates/{user_id}/review-internal",
            post(routes::management::review_internal_delegate),
        )
        .route(
            "/mgmt/delegates/{user_id}/review-fa",
            post(routes::management::review_faculty_advisor),
        )
        .route(
            "/mgmt/delegates/{user_id}/allocate-committee",
            post(routes::management::allocate_committee),
        )
        .route(
            "/mgmt/delegates/{user_id}/allocate-seat",
            post(routes::management::allocate_seat),
        )
        .route(
            "/mgmt/committees/{committee_id}/seats",
            get(routes::management::list_committee_seats),
        )
        .route(
            "/mgmt/interviews/{slot_id}/confirm",
            post(routes::management::confirm_interview_slot),
        )
        .route(
            "/mgmt/payments",
            get(routes::management::list_payments_and_refunds),
        )
        .route(
            "/mgmt/orders/{order_id}/verify",
            post(routes::management::verify_payment),
        )
        .route(
            "/mgmt/refunds/{refund_id}/verify",
            post(routes::management::verify_refund),
        )
        .route(
            "/mgmt/special-services",
            get(routes::management::list_special_enrollments),
        )
        .route(
            "/mgmt/special-services/export",
            get(routes::management::export_special_xlsx),
        )
        .route(
            "/mgmt/special-services/{enrollment_id}/drop",
            post(routes::management::drop_special_enrollment),
        )
        .route("/mgmt/sms", post(routes::management::push_sms_broadcast))
        .route(
            "/mgmt/notifications",
            get(routes::management::list_notifications),
        )
        // Placards, Badges & Photoshop PSD Templates (Item 7)
        .route(
            "/print/templates/default/{kind}",
            get(routes::print::download_default_psd),
        )
        .route(
            "/print/templates/{kind}",
            post(routes::print::upload_print_template),
        )
        .route("/print/placards", get(routes::print::generate_placards))
        .route("/print/badges", get(routes::print::generate_badges))
        // Admin & Dais Committee Portal (3.7 & Items 1, 2, 3, 6)
        .route(
            "/admin/conference",
            put(routes::admin::update_conference_settings),
        )
        .route("/admin/committees", post(routes::admin::create_committee))
        .route(
            "/admin/committees/{committee_id}",
            put(routes::admin::update_committee).delete(routes::admin::delete_committee),
        )
        .route(
            "/admin/committees/{committee_id}/delegations",
            post(routes::admin::add_committee_delegations),
        )
        .route(
            "/admin/committees/{committee_id}/delegations/import",
            post(routes::admin::import_committee_delegations_excel),
        )
        .route(
            "/admin/committees/{committee_id}/seats",
            post(routes::admin::add_committee_seat),
        )
        .route(
            "/admin/committees/{committee_id}/seats/{seat_id}",
            delete(routes::admin::delete_committee_seat),
        )
        .route(
            "/admin/special-services",
            post(routes::admin::create_special_service),
        )
        .route(
            "/admin/special-services/{id}",
            delete(routes::admin::delete_special_service),
        )
        .route(
            "/admin/accounts",
            get(routes::admin::list_accounts).post(routes::admin::create_accounts_batch),
        )
        .route(
            "/admin/accounts/import",
            post(routes::admin::import_accounts_excel),
        )
        .route(
            "/admin/accounts/deactivate",
            post(routes::admin::deactivate_accounts),
        )
        .route(
            "/admin/accounts/batch-deactivate",
            post(routes::admin::batch_deactivate_by_scope),
        )
        .route(
            "/admin/accounts/{user_id}/permissions",
            put(routes::admin::update_account_permissions),
        )
        .route("/admin/force-login", post(routes::admin::force_login))
        .route("/admin/system", put(routes::admin::update_system_info))
        .route("/admin/reset-system", post(routes::admin::reset_system))
        .route("/admin/audit-logs", get(routes::admin::list_audit_logs))
        .route("/admin/backup", get(routes::admin::download_db_backup));

    let static_service =
        ServeDir::new("static").fallback(ServeFile::new("static/index.html"));

    Router::new()
        .nest("/api", api)
        .fallback_service(static_service)
        .layer(middleware::from_fn(security_headers_middleware))
        .layer(DefaultBodyLimit::max(28 * 1024 * 1024))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
