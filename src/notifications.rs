use chrono::Utc;
use rusqlite::{params, Connection};
use serde_json::json;

use crate::config::AppConfig;

pub fn record_email(
    conn: &Connection,
    recipient: &str,
    subject: &str,
    content: &str,
    created_by: &str,
) {
    let now = Utc::now().to_rfc3339();
    let _ = conn.execute(
        "INSERT INTO notifications (channel, recipient, subject, content, provider_status, created_by, created_at)
         VALUES ('email', ?1, ?2, ?3, 'simulated', ?4, ?5)",
        params![recipient, subject, content, created_by, now],
    );
    tracing::info!("[EMAIL -> {}] {} :: {}", recipient, subject, content);
}

pub fn record_sms(
    conn: &Connection,
    recipient_phone: &str,
    content: &str,
    scheduled_for: Option<&str>,
    created_by: &str,
    provider_status: &str,
) {
    let now = Utc::now().to_rfc3339();
    let _ = conn.execute(
        "INSERT INTO notifications (channel, recipient, subject, content, provider_status, scheduled_for, created_by, created_at)
         VALUES ('sms', ?1, '253 SMS', ?2, ?3, ?4, ?5, ?6)",
        params![
            recipient_phone,
            content,
            provider_status,
            scheduled_for,
            created_by,
            now
        ],
    );
    tracing::info!(
        "[SMS -> {} ({})] {}",
        recipient_phone,
        provider_status,
        content
    );
}

/// Dispatches SMS via 253 SMS HTTP JSON API when configured; otherwise returns "simulated".
pub async fn send_253_sms_if_configured(
    config: &AppConfig,
    phones: &[String],
    message: &str,
) -> String {
    if config.sms_253_account.is_empty()
        || config.sms_253_password.is_empty()
        || phones.is_empty()
    {
        return "simulated".to_string();
    }

    let phone_list = phones.join(",");
    let payload = json!({
        "account": config.sms_253_account,
        "password": config.sms_253_password,
        "msg": message,
        "phone": phone_list,
        "report": "true"
    });

    let client = reqwest::Client::new();
    match client
        .post(&config.sms_253_api_url)
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => "sent".to_string(),
        Ok(resp) => {
            tracing::warn!("253 SMS gateway returned status {}", resp.status());
            "failed".to_string()
        }
        Err(err) => {
            tracing::warn!("253 SMS gateway request error: {}", err);
            "failed".to_string()
        }
    }
}
