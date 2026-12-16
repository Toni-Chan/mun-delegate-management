use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub database_path: PathBuf,
    pub upload_dir: PathBuf,
    pub base_url: String,
    pub sms_253_api_url: String,
    pub sms_253_account: String,
    pub sms_253_password: String,
    pub seed_demo_data: bool,
    pub id_card_encryption_key: Option<String>,
    pub font_path: Option<PathBuf>,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();
        Self {
            host: env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string()),
            port: env::var("PORT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(8080),
            database_path: PathBuf::from(
                env::var("DATABASE_PATH").unwrap_or_else(|_| "data/mun.db".to_string()),
            ),
            upload_dir: PathBuf::from(
                env::var("UPLOAD_DIR").unwrap_or_else(|_| "uploads".to_string()),
            ),
            base_url: env::var("BASE_URL").unwrap_or_else(|_| "http://localhost:8080".to_string()),
            sms_253_api_url: env::var("SMS_253_API_URL")
                .unwrap_or_else(|_| "https://smssh1.253.com/msg/send/json".to_string()),
            sms_253_account: env::var("SMS_253_ACCOUNT").unwrap_or_default(),
            sms_253_password: env::var("SMS_253_PASSWORD").unwrap_or_default(),
            seed_demo_data: env::var("SEED_DEMO_DATA")
                .map(|v| v.to_lowercase() != "false")
                .unwrap_or(true),
            id_card_encryption_key: env::var("ID_CARD_ENCRYPTION_KEY")
                .ok()
                .filter(|s| !s.trim().is_empty()),
            font_path: env::var("FONT_PATH")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from),
        }
    }
}
