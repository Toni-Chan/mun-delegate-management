use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::http::{header, HeaderMap};
use chrono::{Duration, Utc};
use rand::Rng;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{AppError, AppResult};

pub const SESSION_COOKIE_NAME: &str = "mun_session";

// Granular permissions matching SRS Section 5.3 (SE-1) permission table
pub const PERM_VIEW_DELEGATES: &str = "view_delegates";
pub const PERM_EDIT_DELEGATES: &str = "edit_delegates";
pub const PERM_VERIFY_INTERNAL: &str = "verify_internal";
pub const PERM_VERIFY_FA: &str = "verify_fa";
pub const PERM_ASSIGN_COMMITTEE: &str = "assign_committee";
pub const PERM_ASSIGN_SEAT: &str = "assign_seat";
pub const PERM_VIEW_PAYMENTS: &str = "view_payments";
pub const PERM_VERIFY_PAYMENT: &str = "verify_payment";
pub const PERM_PROCESS_REFUND: &str = "process_refund";
pub const PERM_DROP_DELEGATE: &str = "drop_delegate";
pub const PERM_MANAGE_SPECIAL: &str = "manage_special_services";
pub const PERM_EDIT_COMMITTEE: &str = "edit_committee";
pub const PERM_EDIT_CONFERENCE: &str = "edit_conference";
pub const PERM_MANAGE_ACCOUNTS: &str = "manage_accounts";
pub const PERM_FORCE_LOGIN: &str = "force_login";
pub const PERM_UPDATE_SYSTEM: &str = "update_system";

pub const ALL_PERMISSIONS: &[&str] = &[
    PERM_VIEW_DELEGATES,
    PERM_EDIT_DELEGATES,
    PERM_VERIFY_INTERNAL,
    PERM_VERIFY_FA,
    PERM_ASSIGN_COMMITTEE,
    PERM_ASSIGN_SEAT,
    PERM_VIEW_PAYMENTS,
    PERM_VERIFY_PAYMENT,
    PERM_PROCESS_REFUND,
    PERM_DROP_DELEGATE,
    PERM_MANAGE_SPECIAL,
    PERM_EDIT_COMMITTEE,
    PERM_EDIT_CONFERENCE,
    PERM_MANAGE_ACCOUNTS,
    PERM_FORCE_LOGIN,
    PERM_UPDATE_SYSTEM,
];

pub fn default_permissions_for_role(role: &str) -> Vec<String> {
    let perms: &[&str] = match role {
        "dais" => &[
            PERM_VIEW_DELEGATES,
            PERM_EDIT_DELEGATES,
            PERM_EDIT_COMMITTEE,
            PERM_ASSIGN_COMMITTEE,
            PERM_ASSIGN_SEAT,
        ],
        "academic" => &[PERM_VIEW_DELEGATES, PERM_ASSIGN_COMMITTEE],
        "finance" => &[
            PERM_VIEW_DELEGATES,
            PERM_VIEW_PAYMENTS,
            PERM_VERIFY_PAYMENT,
            PERM_PROCESS_REFUND,
            PERM_MANAGE_SPECIAL,
        ],
        "delegate_control" => &[
            PERM_VIEW_DELEGATES,
            PERM_EDIT_DELEGATES,
            PERM_VERIFY_INTERNAL,
            PERM_VERIFY_FA,
            PERM_DROP_DELEGATE,
            PERM_MANAGE_SPECIAL,
        ],
        "super_team" => &[
            PERM_VIEW_DELEGATES,
            PERM_EDIT_DELEGATES,
            PERM_VERIFY_INTERNAL,
            PERM_VERIFY_FA,
            PERM_ASSIGN_COMMITTEE,
            PERM_ASSIGN_SEAT,
            PERM_VIEW_PAYMENTS,
            PERM_VERIFY_PAYMENT,
            PERM_PROCESS_REFUND,
            PERM_DROP_DELEGATE,
            PERM_MANAGE_SPECIAL,
            PERM_EDIT_COMMITTEE,
            PERM_EDIT_CONFERENCE,
            PERM_FORCE_LOGIN,
        ],
        "admin" => ALL_PERMISSIONS,
        _ => &[],
    };
    perms.iter().map(|s| s.to_string()).collect()
}

pub fn hash_password(password: &str) -> AppResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::internal(format!("Failed to hash password: {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

pub fn generate_6digit_code() -> String {
    let mut rng = rand::thread_rng();
    format!("{:06}", rng.gen_range(0..1_000_000))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthContext {
    pub session_token: String,
    pub principal_kind: String, // "user" or "team"
    pub principal_id: i64,
    pub email: String,
    pub account_kind: String, // "delegate", "management", "team"
    pub mgmt_role: Option<String>,
    pub assigned_committee_id: Option<i64>,
    pub permissions: Vec<String>,
    pub impersonated_by_user_id: Option<i64>,
}

impl AuthContext {
    pub fn has_perm(&self, perm: &str) -> bool {
        self.account_kind == "management" && self.permissions.iter().any(|p| p == perm)
    }

    pub fn require_perm(&self, perm: &str) -> AppResult<()> {
        if self.has_perm(perm) {
            Ok(())
        } else {
            Err(AppError::forbidden(format!(
                "Missing required permission: {perm}"
            )))
        }
    }

    pub fn can_view_id_card(&self) -> bool {
        // SRS 5.4.7 SE-1: Strictly restricted to delegate_control, super_team, and admin (never dais/finance/academic)
        self.account_kind == "management"
            && matches!(
                self.mgmt_role.as_deref(),
                Some("delegate_control" | "super_team" | "admin")
            )
    }

    pub fn can_edit_conference_basic_info(&self) -> bool {
        self.has_perm(PERM_EDIT_CONFERENCE)
            && matches!(self.mgmt_role.as_deref(), Some("super_team" | "admin"))
    }

    pub fn is_management(&self) -> bool {
        self.account_kind == "management"
    }

    pub fn is_delegate(&self) -> bool {
        self.account_kind == "delegate"
    }

    pub fn is_team_account(&self) -> bool {
        self.account_kind == "team"
    }
}

pub fn mask_id_card(id_card: &str) -> String {
    let chars: Vec<char> = id_card.chars().collect();
    if chars.len() <= 6 {
        return "******".to_string();
    }
    let prefix: String = chars[..3].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}***********{suffix}")
}

pub fn create_session(
    conn: &Connection,
    principal_kind: &str,
    principal_id: i64,
    impersonated_by_user_id: Option<i64>,
) -> AppResult<String> {
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let now = Utc::now();
    let expires = now + Duration::days(7);
    conn.execute(
        "INSERT INTO sessions (token, principal_kind, principal_id, impersonated_by_user_id, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            token,
            principal_kind,
            principal_id,
            impersonated_by_user_id,
            now.to_rfc3339(),
            expires.to_rfc3339()
        ],
    )?;
    Ok(token)
}

pub fn make_session_cookie(token: &str) -> String {
    format!("{SESSION_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age=604800")
}

pub fn make_logout_cookie() -> String {
    format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
}

pub fn extract_token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(auth_val) = headers.get(header::AUTHORIZATION) {
        if let Ok(s) = auth_val.to_str() {
            if let Some(tok) = s.strip_prefix("Bearer ") {
                let t = tok.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
    }
    if let Some(cookie_val) = headers.get(header::COOKIE) {
        if let Ok(s) = cookie_val.to_str() {
            for part in s.split(';') {
                let trimmed = part.trim();
                if let Some((k, v)) = trimmed.split_once('=') {
                    if k.trim() == SESSION_COOKIE_NAME && !v.trim().is_empty() {
                        return Some(v.trim().to_string());
                    }
                }
            }
        }
    }
    None
}

pub fn authenticate(conn: &Connection, headers: &HeaderMap) -> AppResult<AuthContext> {
    let token = extract_token_from_headers(headers)
        .ok_or_else(|| AppError::unauthorized("Authentication required"))?;

    let (principal_kind, principal_id, impersonated_by, expires_at): (
        String,
        i64,
        Option<i64>,
        String,
    ) = conn
        .query_row(
            "SELECT principal_kind, principal_id, impersonated_by_user_id, expires_at
             FROM sessions WHERE token = ?1",
            params![token],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|_| AppError::unauthorized("Invalid or expired session"))?;

    if let Ok(exp) = chrono::DateTime::parse_from_rfc3339(&expires_at) {
        if exp < Utc::now() {
            let _ = conn.execute("DELETE FROM sessions WHERE token = ?1", params![token]);
            return Err(AppError::unauthorized("Session expired"));
        }
    }

    if principal_kind == "team" {
        let email: String = conn
            .query_row(
                "SELECT public_email FROM teams WHERE id = ?1",
                params![principal_id],
                |row| row.get(0),
            )
            .map_err(|_| AppError::unauthorized("Team account no longer exists"))?;

        return Ok(AuthContext {
            session_token: token,
            principal_kind,
            principal_id,
            email,
            account_kind: "team".to_string(),
            mgmt_role: None,
            assigned_committee_id: None,
            permissions: vec![],
            impersonated_by_user_id: impersonated_by,
        });
    }

    let (email, account_kind, is_active, mgmt_role, assigned_committee_id, perms_json): (
        String,
        String,
        i64,
        Option<String>,
        Option<i64>,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT email, account_kind, is_active, mgmt_role, assigned_committee_id, permissions_json
             FROM users WHERE id = ?1",
            params![principal_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .map_err(|_| AppError::unauthorized("User account not found"))?;

    if is_active == 0 {
        return Err(AppError::unauthorized("Account has been disabled"));
    }

    let permissions: Vec<String> = perms_json
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| {
            mgmt_role
                .as_deref()
                .map(default_permissions_for_role)
                .unwrap_or_default()
        });

    Ok(AuthContext {
        session_token: token,
        principal_kind,
        principal_id,
        email,
        account_kind,
        mgmt_role,
        assigned_committee_id,
        permissions,
        impersonated_by_user_id: impersonated_by,
    })
}

pub fn log_audit(
    conn: &Connection,
    actor_kind: &str,
    actor_id: Option<i64>,
    actor_email: &str,
    action: &str,
    target: &str,
    details: &str,
) {
    let now = Utc::now().to_rfc3339();
    let _ = conn.execute(
        "INSERT INTO audit_logs (actor_kind, actor_id, actor_email, action, target, details, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![actor_kind, actor_id, actor_email, action, target, details, now],
    );
}
